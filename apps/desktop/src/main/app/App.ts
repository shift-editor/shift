import {
  app,
  BrowserWindow,
  clipboard,
  dialog,
  ipcMain,
  MessageChannelMain,
  screen,
  shell,
  type MessageBoxOptions,
  type Rectangle,
  type WebContents,
} from "electron";
import { randomUUID } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { comparing, descending } from "@shift/types";
import { Window } from "../windows/Window";
import { getRendererSource } from "../utils";
import * as ipc from "../../shared/ipc/main";
import { AppIcon } from "./AppIcon";
import { AboutWindow } from "../about/AboutWindow";
import { CommandRegistry, type CommandContext } from "../commands/Command";
import { FeedbackWindow } from "../feedback/FeedbackWindow";
import { registerCommands } from "../commands/Commands";
import { ApplicationMenu } from "../menu/ApplicationMenu";
import { readButtonLayout } from "../windows/windowButtonLayout";
import { DIALOG_TITLE_BAR_HEIGHT } from "../windows/dialogWindowChrome";
import { createShiftLogger, type ShiftLogger } from "../logging";
import { AppLifecycle } from "./AppLifecycle";
import { WindowManager } from "../windows/WindowManager";
import { WorkspaceManager } from "../workspace/WorkspaceManager";
import type { FontSessionHost } from "../workspace/FontSessionHost";
import type { NativeDialogs } from "../dialogs/NativeDialogs";
import { electronNativeDialogs } from "../dialogs/electronNativeDialogs";
import { shiftProductName } from "../release";
import { AppUpdater } from "../update/AppUpdater";
import { isConvertiblePreviewPath } from "../../shared/workspace/previewConversion";
import { FONT_FOLDER_EXTENSIONS, OPEN_FONT_EXTENSIONS } from "../../shared/openFontExtensions";
import { ShiftMcpServer } from "@shift/mcp";
import type {
  EditorInspection,
  EditorView,
  FontRevision,
  ShiftCapture,
  ShiftCaptureInput,
  ShiftObservation,
  ShiftSession,
} from "@shift/runtime";
import type { RecentDocumentVisit } from "../../shared/recents";
import type { CommandId } from "../../shared/commands";
import { RecentDocuments } from "../recents/RecentDocuments";
import { SandboxRuntimeProcess } from "../sandbox/SandboxRuntimeProcess";
import { AgentConnections } from "../agent/AgentConnections";
import { AgentCommands } from "../agent/AgentCommands";
import { publishE2EHooks } from "../agent/e2eHooks";
import { AppConfig } from "../config/AppConfig";
import { configDirectory } from "../config/configDirectory";
import { isContentFormat } from "./clipboardFormats";
import { NO_DEBUG_OVERLAYS, type DebugOverlayId, type DebugOverlays } from "../../shared/debug";
import {
  CommandLineTool,
  type CommandLineToolState,
  executableName,
  elevateWithOsascript,
  elevateWithPkexec,
  resolveCommandInLoginShell,
  windowsUserPath,
} from "../cli/CommandLineTool";

const SLUG_ATLAS_PROFILING_ENABLED =
  process.env.SHIFT_PROFILE_SLUG_ATLAS !== undefined &&
  process.env.SHIFT_PROFILE_SLUG_ATLAS !== "0";
/** Loads a reopened document on Home and has the renderer return it to its last glyph. */
const RESUME_ROUTE = "/home?resume";
const LAUNCHER_MIN_WIDTH = 880;
/** The launcher's title-bar row has no tools, so it is shorter than the editor's. */
const LAUNCHER_TITLE_BAR_HEIGHT = 40;
const LAUNCHER_WIDTH = 960;
const LAUNCHER_HEIGHT = 720;
/** Largest share of the screen the launcher takes on displays smaller than its size. */
const LAUNCHER_MAX_SCREEN_SHARE = 0.9;
const LAUNCHER_SHOW_FALLBACK_MS = 2000;

/**
 * Owns Electron app startup and the first main-process service graph.
 *
 * @remarks
 * `App` wires the shell-level pieces together: command registration, IPC
 * registration, working-window creation, and renderer loading. Domain behavior
 * should live behind the services it creates rather than accumulating here.
 */
export class App {
  readonly #log: ShiftLogger;
  readonly #lifecycle: AppLifecycle;
  readonly #nativeDialogs: NativeDialogs;
  readonly #aboutWindow: AboutWindow;
  readonly #feedbackWindow: FeedbackWindow;
  readonly #updater: AppUpdater;

  #commands = new CommandRegistry();
  /** The view commands agents may run, for the window each names. */
  #agentCommands = new AgentCommands(this.#commands, (windowId) => {
    const window = this.#windowForAgentRequest(windowId);
    return {
      context: () => this.#commandContext(window),
      run: (command, ifFontRevision) => window.agent.runCommand(command, ifFontRevision),
    };
  });
  #agentConnections: AgentConnections | null = null;
  #config: AppConfig | null = null;
  #commandLineTool: CommandLineTool | null = null;
  #sandbox: SandboxRuntimeProcess | null = null;
  #windows = new WindowManager();
  #workspaces: WorkspaceManager;
  #documentsRoot: string | null = null;
  #recents: RecentDocuments | null = null;
  /** The recents entry each document session was last recorded under. */
  #documentVisits = new WeakMap<FontSessionHost, RecentDocumentVisit>();
  /** Launchers a font open is replacing; they stop receiving recents so no half-ready card flashes. */
  #replacedLaunchers = new WeakSet<Window>();
  #pendingOpenPaths: string[] = [];
  /** The menu bar last sent to renderers, serialized, so unchanged refreshes are skipped. */
  #publishedMenuBar: string | null = null;
  /** Debug menu overlay toggles; never persisted, so every launch starts with them off. */
  #debugOverlays: DebugOverlays = NO_DEBUG_OVERLAYS;
  #previewConversions = new Map<string, Promise<void>>();
  #documentCrashDecisions = new Map<string, Promise<void>>();

  #appIcon = new AppIcon();
  #applicationMenu = new ApplicationMenu(
    (id, browserWindow) => {
      const window = browserWindow ? this.#windows.windowForBrowserWindow(browserWindow) : null;
      if (browserWindow && !window) return;

      // Menu/accelerator commands run detached, so a failure (e.g. a save that
      // throws) has nowhere to propagate — catch and surface it here.
      void this.#commands
        .run(id, this.#commandContext(window))
        .catch((error) => {
          this.#log.error("menu command failed", id, error);
        })
        .finally(() => {
          this.#applicationMenu.updateCommandStates();
        });
    },
    (id, browserWindow) => {
      const window = browserWindow ? this.#windows.windowForBrowserWindow(browserWindow) : null;
      if (browserWindow && !window) return false;

      return this.#commands.isEnabled(id, this.#commandContext(window));
    },
    () => ({
      documents: this.#recents?.list() ?? [],
      open: (sourcePath) => this.#openRecentFromMenu(sourcePath),
      clear: () => this.#recents?.clear(),
    }),
    () => this.#publishMenuBar(),
    {
      overlays: () => this.#debugOverlays,
      toggle: (id) => this.#toggleDebugOverlay(id),
    },
  );

  /**
   * Creates the Electron application service graph.
   *
   * @param nativeDialogs - outer native-choice boundary shared by file and document workflows.
   * @param log - application logger that receives shell lifecycle diagnostics.
   */
  constructor(
    nativeDialogs: NativeDialogs = electronNativeDialogs,
    log: ShiftLogger = createShiftLogger("app"),
  ) {
    this.#log = log;
    this.#nativeDialogs = nativeDialogs;
    this.#aboutWindow = new AboutWindow(
      path.join(__dirname, "preload.js"),
      createShiftLogger("app.about"),
    );
    this.#feedbackWindow = new FeedbackWindow(
      path.join(__dirname, "preload.js"),
      createShiftLogger("app.feedback"),
    );
    this.#workspaces = new WorkspaceManager({
      documentsRoot: () => this.#requireDocumentsRoot(),
      applicationName: () => this.applicationName,
      nativeDialogs: this.#nativeDialogs,
      onSessionCrashed: (session) => this.#handleDocumentCrash(session, null),
      onDocumentVisited: (visit, session) => {
        const previous = this.#documentVisits.get(session);
        if (previous && previous.path !== visit.path) this.#recents?.setOpen(previous, false);
        this.#documentVisits.set(session, visit);
        this.#recents?.record(visit);
        this.#recents?.setOpen(visit, true);
        if (this.#recents?.needsSpecimen(visit)) void this.#buildSpecimen(visit, session);
      },
      onDocumentSaved: (visit, session) => void this.#buildSpecimen(visit, session),
    });
    this.#lifecycle = new AppLifecycle({
      documentForWindow: (window) => {
        const session = this.#workspaces.getForBrowserWindow(window.window);
        if (!session?.document || session.windows.size > 1) return null;

        return session.document;
      },
      documents: () =>
        this.#workspaces.list().flatMap((session) => (session.document ? [session.document] : [])),
      log: this.#log,
    });
    this.#updater = new AppUpdater({
      lifecycle: this.#lifecycle,
      activeWindow: () => this.#windows.activeWindow(),
      broadcast: (notice) => {
        for (const window of this.#windows.allWindows()) {
          if (window.window.isDestroyed()) continue;
          ipc.send(window.window.webContents, "update.noticeChanged", notice);
        }
      },
      log: createShiftLogger("app.update"),
    });
  }

  get applicationName(): string {
    return app.name;
  }

  /**
   * Starts Electron and installs the main-process service graph.
   *
   * @remarks
   * Commands and IPC handlers are registered before the window exists so
   * renderer calls can arrive as soon as preload exposes `window.shiftHost`.
   * Command handlers resolve the active window from a fresh context at run time.
   */
  start(): void {
    const applicationName = app.isPackaged ? shiftProductName : `${shiftProductName} Dev`;
    app.setName(applicationName);

    if (!app.commandLine.hasSwitch("user-data-dir")) {
      app.setPath("userData", path.join(app.getPath("appData"), applicationName));
    }
    // Created after `setName`: the build's name decides which command it installs.
    this.#commandLineTool = createCommandLineTool();

    if (!app.requestSingleInstanceLock()) {
      app.quit();
      return;
    }
    // After the lock: a second launch hands its arguments over and quits without watching.
    this.#startConfig();

    app.on("open-file", (event, sourcePath) => {
      event.preventDefault();
      this.#handleOpenPath(sourcePath);
    });
    app.on("second-instance", (_event, commandLine) => {
      let handledOpenPath = false;
      for (const argument of commandLine) {
        if (!OPEN_FONT_EXTENSIONS.includes(path.extname(argument).slice(1).toLowerCase())) continue;

        handledOpenPath = true;
        this.#handleOpenPath(argument);
      }

      if (!handledOpenPath) this.#windows.activeWindow()?.focus();
    });
    for (const argument of process.argv) this.#handleOpenPath(argument);

    this.#log.info("starting");

    this.#registerCommands();
    this.#registerIpcHandlers();
    this.#lifecycle.start();

    app.on("window-all-closed", () => {
      if (process.platform !== "darwin") app.quit();
    });

    void app.whenReady().then(async () => {
      this.#log.info("running when ready callback");

      this.#documentsRoot = path.join(app.getPath("userData"), "working-documents");
      this.#recents = new RecentDocuments(
        path.join(app.getPath("userData"), "recent-documents.json"),
      );
      this.#recents.onChanged(() => this.#publishRecents());
      await this.#startSandbox();
      await this.#startAgentConnections();
      publishE2EHooks({
        agentFor: (windowId) => this.#windowForAgentRequest(windowId).agent,
        runCommand: (windowId, id) => this.#runWindowCommand(this.#requireWindow(windowId), id),
      });
      void this.#requireCommandLineTool()
        .refresh()
        .catch((error) => {
          this.#log.error("failed to refresh shift-cli", error);
        });
      void this.#requireCommandLineTool()
        .refreshSkill()
        .catch((error) => {
          this.#log.error("failed to refresh the agent skill", error);
        });

      // Taken before recovery, which marks the documents it restores open again.
      const openAtLastExit = this.#recents.takeOpen();
      const restoredSessions = await this.#workspaces.restoreRecoveries();
      for (const session of restoredSessions) this.#showResumedWorkspace(session);
      await this.#reopenDocuments(openAtLastExit);

      this.#appIcon.install();
      this.#applicationMenu.install();
      app.on("browser-window-focus", () => {
        this.#applicationMenu.updateCommandStates();
      });

      switch (process.env.SHIFT_E2E_FONT_PATH) {
        case undefined:
        case "":
          break;
        default:
          try {
            const session = await this.#workspaces.openPath(process.env.SHIFT_E2E_FONT_PATH);
            // A document Shift reopened on launch already has its window.
            if (session.windows.size === 0) {
              const window = this.#createWindow(false);
              this.#workspaces.attachWindow(session.workspaceId, window);
              this.#loadWorkspace(window);
            }
          } catch (error) {
            this.#log.error("failed to open E2E workspace", error);
          }
          break;
      }

      await this.#openExternalPath();
      if (this.#windows.allWindows().length === 0) this.#openLauncher();

      app.on("activate", () => {
        if (this.#windows.allWindows().length === 0) this.#openLauncher();
      });

      this.#updater.start();
      this.#log.info("finished when ready callback");
    });
    app.on("will-quit", () => {
      this.#log.info("will quit: disposing app services");
      void this.#agentConnections?.shutdown();
      this.#config?.close();
      this.#stopSandbox();
      // Only an ordinary quit forgets open documents; an update restart reopens them.
      if (this.#lifecycle.quitReason === "quit") this.#recents?.clearOpen();
      for (const session of this.#workspaces.list()) {
        this.#workspaces.unregister(session.workspaceId);
      }
    });
  }

  #createWindow(
    autoShow = true,
    bounds?: Rectangle,
    maximised = false,
    minWidth?: number,
    titleBarHeight?: number,
    systemTrafficLights = false,
  ): Window {
    const window = new Window({
      preloadPath: path.join(__dirname, "preload.js"),
      autoShow,
      maximised,
      minWidth,
      titleBarHeight,
      systemTrafficLights,
      width: bounds?.width,
      height: bounds?.height,
      browserWindowOptions: bounds === undefined ? undefined : { x: bounds.x, y: bounds.y },
    });
    this.#windows.add(window);
    window.window.webContents.on("render-process-gone", (_event, details) => {
      if (details.reason === "clean-exit") return;

      const session = this.#workspaces.getForBrowserWindow(window.window);
      if (!session?.document) return;

      this.#handleDocumentCrash(session, window);
    });

    this.#lifecycle.registerWindow(window, {
      onClosed: () => {
        this.#log.info("working window closed");
        const session = this.#workspaces.getForBrowserWindow(window.window);
        this.#workspaces.detachWindow(window);
        window.agent.dispose();
        if (session?.windows.size === 0) this.#endSession(session);
        this.#windows.remove(window);
        this.#applicationMenu.updateCommandStates();
      },
    });

    return window;
  }

  /**
   * Creates the launcher hidden and shows it once its recent files have rendered.
   *
   * @remarks
   * The renderer signals `window.ready`; the timer shows the window anyway if
   * that signal never arrives, so a renderer failure cannot leave it invisible.
   */
  #openLauncher(): Window {
    const window = this.#createWindow(
      false,
      launcherBounds(),
      false,
      LAUNCHER_MIN_WIDTH,
      LAUNCHER_TITLE_BAR_HEIGHT,
      true,
    );
    this.#loadLauncher(window);
    setTimeout(() => this.#presentIfHidden(window), LAUNCHER_SHOW_FALLBACK_MS);
    return window;
  }

  #presentIfHidden(window: Window): void {
    const browserWindow = window.window;
    if (browserWindow.isDestroyed() || browserWindow.isVisible()) return;

    window.present();
  }

  #loadLauncher(window: Window): void {
    this.#loadRenderer(window, "/launcher");
  }

  #handleDocumentCrash(session: FontSessionHost, failedWindow: Window | null): void {
    if (this.#lifecycle.terminating) return;

    const existing = this.#documentCrashDecisions.get(session.workspaceId);
    if (existing) return;

    const handling = this.#documentCrashFlow(session.workspaceId, failedWindow);
    this.#documentCrashDecisions.set(session.workspaceId, handling);
    void handling
      .catch((error) => {
        this.#log.error("document crash flow failed", error);
      })
      .finally(() => {
        if (this.#documentCrashDecisions.get(session.workspaceId) === handling) {
          this.#documentCrashDecisions.delete(session.workspaceId);
        }
      });
  }

  async #documentCrashFlow(sessionId: string, failedWindow: Window | null): Promise<void> {
    let failure: "crashed" | "restoreFailed" = "crashed";

    while (!this.#lifecycle.terminating) {
      const session = this.#workspaces.get(sessionId);
      const owner = failedWindow ?? session?.activeWindow() ?? null;
      const choice = await this.#nativeDialogs.confirmDocumentReopen(
        owner,
        this.applicationName,
        failure,
      );
      if (this.#lifecycle.terminating) return;

      if (choice === "close") {
        for (const window of this.#crashedWindows(session, failedWindow)) {
          if (!window.window.isDestroyed()) window.window.destroy();
        }
        return;
      }

      try {
        await this.#reopenDocumentWindow(owner, this.#crashedWindows(session, failedWindow));
        return;
      } catch (error) {
        this.#log.error("failed to reopen crashed document", error);
        failure = "restoreFailed";
      }
    }
  }

  async #reopenDocumentWindow(
    owner: Window | null,
    staleWindows?: readonly Window[],
  ): Promise<void> {
    if (!owner) throw new Error("document reopen requires a document window");

    staleWindows ??= [owner];
    const session = this.#workspaces.getForBrowserWindow(owner.window);
    if (!session?.document) throw new Error("document reopen requires an authored workspace");

    const reopened = await this.#workspaces.reopenSession(session.workspaceId);
    const bounds = owner.window.isDestroyed() ? undefined : owner.window.getBounds();
    const window = this.#createWindow(false, bounds);
    this.#workspaces.attachWindow(reopened.workspaceId, window);
    this.#loadWorkspace(window, RESUME_ROUTE);

    for (const staleWindow of staleWindows) {
      if (!staleWindow.window.isDestroyed()) staleWindow.window.destroy();
    }
  }

  #crashedWindows(session: FontSessionHost | null, failedWindow: Window | null): readonly Window[] {
    if (failedWindow) return [failedWindow];
    return session?.allWindows() ?? [];
  }

  #loadWorkspace(window: Window, route: string = "/home"): void {
    this.#loadRenderer(window, route);
  }

  /** Shows a workspace reopened after an interruption, asking the renderer to resume its view. */
  #showResumedWorkspace(session: FontSessionHost): void {
    const window = this.#createWindow(false, undefined, true);
    this.#workspaces.attachWindow(session.workspaceId, window);
    this.#loadWorkspace(window, RESUME_ROUTE);
  }

  /** Ends a session whose last window closed; while quitting, its document stays marked open. */
  #endSession(session: FontSessionHost): void {
    this.#workspaces.unregister(session.workspaceId);
    if (this.#lifecycle.quitReason !== null || this.#lifecycle.terminating) return;

    const visit = this.#documentVisits.get(session);
    if (visit) this.#recents?.setOpen(visit, false);
  }

  /** Reopens documents that were open when Shift last stopped without a normal quit. */
  async #reopenDocuments(visits: readonly RecentDocumentVisit[]): Promise<void> {
    for (const visit of visits) {
      try {
        const session = await this.#workspaces.openPath(visit.path);
        // Recovery may already have restored this document.
        if (session.windows.size === 0) this.#showResumedWorkspace(session);
      } catch (error) {
        this.#log.warn("failed to reopen document", { path: visit.path, error });
      }
    }
  }

  #loadRenderer(window: Window, hash: string): void {
    const source = getRendererSource();
    if (source.type === "url") {
      // in dev load the renderer from vite at MAIN_WINDOW_VITE_DEV_SERVER_URL
      const url = new URL(source.source);
      if (SLUG_ATLAS_PROFILING_ENABLED) url.searchParams.set("shiftProfileSlugAtlas", "1");
      url.hash = hash;
      this.#log.info("loading dev server url", { url: url.toString() });
      window.window.loadURL(url.toString());
      return;
    }

    // otherwise this is the build, load the built file directly
    this.#log.info("loading build file at", { path: source.source });
    window.window.loadFile(source.source, {
      hash,
      query: SLUG_ATLAS_PROFILING_ENABLED ? { shiftProfileSlugAtlas: "1" } : undefined,
    });
  }

  #registerCommands(): void {
    registerCommands(this.#commands);
  }

  #registerIpcHandlers(): void {
    ipc.handle(ipcMain, "config.state", () => this.#requireConfig().state);
    ipc.handle(ipcMain, "config.setTheme", (_event, theme) =>
      this.#requireConfig().setTheme(theme),
    );
    ipc.handle(ipcMain, "config.reveal", async () => {
      const { directory } = this.#requireConfig().state;
      fs.mkdirSync(directory, { recursive: true });
      const failure = await shell.openPath(directory);
      if (failure) throw new Error(failure);
    });
    ipc.handle(ipcMain, "agentConnections.state", () => this.#requireAgentConnections().state);
    ipc.handle(ipcMain, "agentConnections.setAllowed", async (_event, allowed) => {
      const connections = this.#requireAgentConnections();
      await connections.setAllowed(allowed === true);
      return connections.state;
    });
    ipc.handle(ipcMain, "agent.connect", (event) => {
      const window = this.#requireWindowForWebContents(event.sender);
      const { port1, port2 } = new MessageChannelMain();
      window.agent.connect(port1);
      event.sender.postMessage("agent.port", null, [port2]);
      return { e2eActions: process.env.NODE_ENV === "test" };
    });
    ipc.handle(ipcMain, "commands.run", async (event, id) => {
      await this.#runWindowCommand(this.#requireWindowForWebContents(event.sender), id);
    });
    ipc.handle(ipcMain, "exports.chooseFolder", async (event, defaultPath) => {
      const window = this.#requireWindowForWebContents(event.sender);
      return this.#nativeDialogs.chooseExportFolder(window, defaultPath);
    });
    ipc.handle(ipcMain, "exports.reveal", (_event, exportedPath) => {
      shell.showItemInFolder(exportedPath);
    });
    ipc.handle(ipcMain, "clipboard.readText", () => {
      return clipboard.readText();
    });
    ipc.handle(ipcMain, "clipboard.availableFormats", async () => {
      const items = await clipboard.read();
      return items.flatMap((item) => item.types).filter(isContentFormat);
    });
    ipc.handle(ipcMain, "clipboard.writeText", (_event, text) => {
      clipboard.writeText(text);
    });
    ipc.handle(ipcMain, "update.notice", () => this.#updater.notice);
    ipc.handle(ipcMain, "update.startDownload", async () => {
      await this.#updater.startDownload();
    });
    ipc.handle(ipcMain, "update.restartToUpdate", async () => {
      await this.#updater.restartToUpdate();
    });
    ipc.handle(ipcMain, "update.later", () => {
      this.#updater.later();
    });
    ipc.handle(ipcMain, "debug.overlays", () => this.#debugOverlays);
    ipc.handle(ipcMain, "recents.list", () => {
      return this.#recents?.list() ?? [];
    });
    ipc.handle(ipcMain, "menu.bar", () => this.#applicationMenu.menuBar());
    ipc.handle(ipcMain, "menu.activate", (event, itemId) => {
      const window = this.#requireWindowForWebContents(event.sender);
      this.#applicationMenu.activate(itemId, window.window);
    });
    ipc.handle(ipcMain, "window.buttonLayout", () =>
      process.platform === "linux" ? readButtonLayout() : null,
    );
    ipc.handle(ipcMain, "window.setTitleBarColors", (event, colors) => {
      const browserWindow = BrowserWindow.fromWebContents(event.sender);
      const window = browserWindow ? this.#windows.windowForBrowserWindow(browserWindow) : null;
      if (window) {
        window.setTitleBarColors(colors);
        return;
      }

      // About and Feedback windows are plain BrowserWindows.
      if (process.platform !== "win32" || !browserWindow) return;
      browserWindow.setTitleBarOverlay({
        color: colors.background,
        symbolColor: colors.symbol,
        height: DIALOG_TITLE_BAR_HEIGHT,
      });
    });
    ipc.handle(ipcMain, "recents.open", async (event, sourcePath) => {
      const window = this.#requireWindowForWebContents(event.sender);
      await this.#openPathFromWindow(window, sourcePath);
    });
    ipc.handle(ipcMain, "recents.remove", (_event, sourcePath) => {
      return this.#recents?.remove(sourcePath) ?? null;
    });
    ipc.handle(ipcMain, "recents.restore", (_event, document) => {
      this.#recents?.restore(document);
    });
    ipc.handle(ipcMain, "recents.reveal", (_event, sourcePath) => {
      shell.showItemInFolder(sourcePath);
    });
    ipc.handle(ipcMain, "recents.locate", async (event, missingPath) => {
      const window = this.#requireWindowForWebContents(event.sender);
      const locatedPath = isFontFolderPath(missingPath)
        ? await this.#nativeDialogs.openFontFolder(window)
        : await this.#nativeDialogs.openFont(window);
      if (!locatedPath) return;

      const opened = await this.#openPathFromWindow(window, locatedPath);
      if (opened && path.resolve(locatedPath) !== missingPath) this.#recents?.remove(missingPath);
    });
    ipc.handle(ipcMain, "document.connect", (event) => {
      this.#log.info("document connect requested");
      const session = this.#fontSessionForSender(event.sender, "document.connect");
      if (!session.documentClient) throw new Error("document.connect requires an authored font");
      const { port1, port2 } = new MessageChannelMain();

      session.documentClient.connect(port1);
      event.sender.postMessage("document.port", null, [port2]);
      this.#log.info("document port sent to renderer");
    });
    ipc.handle(ipcMain, "session.mode", (event) => {
      return this.#fontSessionForSender(event.sender, "session.mode").mode;
    });
    ipc.handle(ipcMain, "session.connect", async (event) => {
      this.#log.info("font session connect requested");
      const session = this.#fontSessionForSender(event.sender, "session.connect");
      const { port1, port2 } = new MessageChannelMain();

      try {
        await session.workspaceProcess.whenReady();
        await session.workspaceProcess.connectSyncLane(port1);
      } catch (error) {
        this.#log.error("font session connect failed", error);
        port1.close();
        port2.close();
        throw error;
      }

      event.sender.postMessage("session.port", null, [port2]);
      this.#log.info("font session port sent to renderer");
    });
    ipc.handle(ipcMain, "window.ready", (event) => {
      this.#presentIfHidden(this.#requireWindowForWebContents(event.sender));
    });
    ipc.handle(ipcMain, "window.reopenDocument", async (event) => {
      const window = this.#requireWindowForWebContents(event.sender);
      await this.#reopenDocumentWindow(window);
    });
    ipc.handle(ipcMain, "errors.reportRenderer", (_event, report) => {
      this.#log.warn("renderer error reported", report);
    });
    ipc.handle(ipcMain, "session.ready", (event) => {
      if (SLUG_ATLAS_PROFILING_ENABLED) {
        this.#log.info("[slug-atlas-profile]", {
          boundary: "main",
          phase: "workspace-ready-requested",
        });
      }
      const session = this.#fontSessionForSender(event.sender, "session.ready");
      const window = this.#requireWindowForWebContents(event.sender);
      const browserWindow = window.window;
      this.#log.info("font session ready", {
        mode: session.mode,
        windowId: browserWindow.id,
      });
      session.document?.refreshWindowTitles();
      this.#applicationMenu.updateCommandStates();
      if (browserWindow.isVisible() || browserWindow.isMinimized()) return;

      window.present();
    });
  }

  #requireCommandLineTool(): CommandLineTool {
    if (!this.#commandLineTool) throw new Error("Command-line tool was not initialized");
    return this.#commandLineTool;
  }

  /** Installs this build's command-line tool, confirming before replacing a different file. */
  async #installCommandLineTool(window: Window | null): Promise<void> {
    const parent = window && !window.window.isDestroyed() ? window.window : null;
    const show = (options: MessageBoxOptions) =>
      parent ? dialog.showMessageBox(parent, options) : dialog.showMessageBox(options);
    const tool = this.#requireCommandLineTool();
    const command = tool.command;

    const before = await tool.state();
    if (before.status === "conflict") {
      const { response } = await show({
        type: "question",
        buttons: ["Replace", "Cancel"],
        defaultId: 0,
        cancelId: 1,
        message: `Replace the existing ${command}?`,
        detail: `A different ${command} is installed at ${before.commandPath}. Replace it with the one bundled with ${app.name}?`,
      });
      if (response !== 0) return;
    }

    let installed: CommandLineToolState;
    try {
      installed = await tool.install();
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      if (/User canceled|cancelled|-128|dismissed|Request dismissed/i.test(message)) return;
      this.#log.error("failed to install shift-cli", error);
      await show({
        type: "error",
        message: "Could not install the command line tool",
        detail: message,
      });
      return;
    }

    const { checkboxChecked: installSkill } = await show({
      type: "info",
      message: "The command line tool is installed",
      detail: [
        `${command} is available at ${installed.commandPath}.`,
        installed.note ?? `Run ${command} --help in a terminal to get started.`,
      ].join("\n\n"),
      checkboxLabel: `Also install the agent skill, so Claude Code, Codex, and other agents know how to use ${command}`,
      checkboxChecked: true,
    });
    if (!installSkill) return;

    try {
      await tool.installSkill();
    } catch (error) {
      this.#log.error("failed to install the agent skill", error);
      await show({
        type: "error",
        message: "Could not install the agent skill",
        detail: error instanceof Error ? error.message : String(error),
      });
    }
  }

  #commandContext(requested: Window | null): CommandContext {
    const window = requested ?? this.#windows.activeWindow();
    const session = window ? this.#workspaces.getForBrowserWindow(window.window) : null;
    const document = session?.document ?? null;

    return {
      commandLineTool: {
        available: () => this.#commandLineTool?.available ?? false,
        install: () => this.#installCommandLineTool(window),
      },
      update: {
        checkForUpdates: async () => {
          await this.#updater.checkForUpdates("manual");
        },
      },
      document: {
        create: async () => {
          await this.#createWorkspaceFromWindow(window);
        },
        open: async () => {
          await this.#openWorkspaceFromWindow(window, (opener) =>
            this.#nativeDialogs.openFont(opener),
          );
        },
        openFolder: async () => {
          await this.#openWorkspaceFromWindow(window, (opener) =>
            this.#nativeDialogs.openFontFolder(opener),
          );
        },
        canSave: () =>
          document !== null ||
          (session?.mode === "preview" &&
            session.sourcePath !== null &&
            isConvertiblePreviewPath(session.sourcePath)),
        hasWorkspace: () => document !== null,
        save: async () => {
          if (document) {
            await document.save();
          } else if (window && session?.mode === "preview") {
            await this.#savePreviewAsDocument(window, session);
          }
        },
        saveAs: async () => {
          if (document) {
            await document.saveAs();
          } else if (window && session?.mode === "preview") {
            await this.#savePreviewAsDocument(window, session);
          }
        },
      },
      windows: {
        active: () => window,
        showAbout: () => {
          this.#aboutWindow.show();
        },
        showFeedback: () => {
          this.#feedbackWindow.show();
        },
        showHome: () => {
          const home = this.#windows
            .allWindows()
            .find((candidate) => this.#workspaces.getForBrowserWindow(candidate.window) === null);
          if (home) {
            home.focus();
            return;
          }

          this.#openLauncher();
        },
      },
      renderer: {
        available: () => session !== null,
        run: (id) => {
          if (!window || !session) return;

          window.runRendererCommand(id);
        },
      },
    };
  }

  async #savePreviewAsDocument(window: Window, preview: FontSessionHost): Promise<void> {
    const existing = this.#previewConversions.get(preview.sessionId);
    if (existing) return existing;

    const converting = (async () => {
      try {
        const sourcePath = preview.sourcePath;
        if (!sourcePath || !isConvertiblePreviewPath(sourcePath)) return;

        const parsedSourcePath = path.parse(sourcePath);
        const suggestedPath = path.join(parsedSourcePath.dir, `${parsedSourcePath.name}.shift`);
        const documentPath = await this.#nativeDialogs.saveShiftDocument(window, suggestedPath);
        if (!documentPath) return;

        const authored = await this.#workspaces.createDocumentFromPreview(sourcePath, documentPath);
        if (this.#workspaces.getForBrowserWindow(window.window) !== preview) {
          this.#endSession(authored);
          return;
        }

        this.#workspaces.detachWindow(window);
        try {
          this.#workspaces.attachWindow(authored.workspaceId, window);
        } catch (error) {
          this.#workspaces.attachWindow(preview.workspaceId, window);
          this.#endSession(authored);
          throw error;
        }

        if (preview.windows.size === 0) this.#endSession(preview);
        this.#applicationMenu.updateCommandStates();
        window.window.webContents.reload();
      } catch (error) {
        this.#log.warn("preview save failed", error);
        await this.#nativeDialogs.showSaveFailure(window, this.applicationName);
      }
    })();

    this.#previewConversions.set(preview.sessionId, converting);
    try {
      await converting;
    } finally {
      if (this.#previewConversions.get(preview.sessionId) === converting) {
        this.#previewConversions.delete(preview.sessionId);
      }
    }
  }

  #handleOpenPath(sourcePath: string): void {
    if (!OPEN_FONT_EXTENSIONS.includes(path.extname(sourcePath).slice(1).toLowerCase())) return;

    const openPath = path.resolve(sourcePath);
    if (this.#pendingOpenPaths.includes(openPath)) return;

    const shouldStartOpening = this.#pendingOpenPaths.length === 0;
    this.#pendingOpenPaths.push(openPath);
    if (!this.#documentsRoot || !shouldStartOpening) return;

    void this.#openExternalPath().catch((error) => {
      this.#log.error("failed to process external document paths", error);
    });
  }

  async #openExternalPath(): Promise<void> {
    while (this.#pendingOpenPaths.length > 0) {
      const sourcePath = this.#pendingOpenPaths[0];

      try {
        const session = await this.#workspaces.openPath(sourcePath);
        const opener =
          this.#windows.activeWindow() ??
          this.#windows
            .allWindows()
            .find((window) => this.#workspaces.getForBrowserWindow(window.window) === null);
        if (opener) {
          if (this.#focusExistingWorkspaceWindow(opener, session)) continue;

          this.#openWorkspaceWindow(opener, session);
          continue;
        }

        const window = this.#createWindow(false, undefined, true);
        this.#workspaces.attachWindow(session.workspaceId, window);
        this.#loadWorkspace(window);
      } catch (error) {
        this.#log.error("failed to open external document", sourcePath, error);
      } finally {
        this.#pendingOpenPaths.shift();
      }
    }
  }

  async #createWorkspaceFromWindow(opener: Window | null): Promise<void> {
    try {
      const session = await this.#workspaces.createUntitled();
      this.#openWorkspaceWindow(opener, session);
    } catch (error) {
      this.#log.warn("new document failed", error);
      await this.#nativeDialogs.showCreateFailure(opener, this.applicationName);
    }
  }

  /**
   * Asks the user for a font and opens it on behalf of a window.
   *
   * @param choosePath - native picker for the kind of font being opened.
   */
  async #openWorkspaceFromWindow(
    opener: Window | null,
    choosePath: (opener: Window | null) => Promise<string | null>,
  ): Promise<void> {
    let openPath: string | null;
    try {
      openPath = await choosePath(opener);
    } catch (error) {
      this.#log.warn("open dialog failed", error);
      await this.#nativeDialogs.showOpenFailure(opener, this.applicationName);
      return;
    }
    if (!openPath) return;

    await this.#openPathFromWindow(opener, openPath);
  }

  /**
   * Opens a font path on behalf of a window, showing a native failure when it cannot open.
   *
   * @returns whether a workspace window now shows the file.
   */
  async #openPathFromWindow(opener: Window | null, sourcePath: string): Promise<boolean> {
    const openerIsLauncher = opener
      ? this.#workspaces.getForBrowserWindow(opener.window) === null
      : false;
    if (openerIsLauncher && opener) this.#replacedLaunchers.add(opener);

    try {
      const session = await this.#workspaces.openPath(sourcePath);
      if (opener && this.#focusExistingWorkspaceWindow(opener, session)) return true;

      this.#openWorkspaceWindow(opener, session);
      return true;
    } catch (error) {
      this.#log.warn("open document failed", error);
      if (openerIsLauncher && opener) this.#restoreLauncherRecents(opener);
      await this.#nativeDialogs.showOpenFailure(opener, this.applicationName);
      return false;
    }
  }

  #restoreLauncherRecents(launcher: Window): void {
    this.#replacedLaunchers.delete(launcher);
    if (launcher.window.isDestroyed()) return;

    ipc.send(launcher.window.webContents, "recents.changed", this.#recents?.list() ?? []);
  }

  #openRecentFromMenu(sourcePath: string): void {
    const opener = this.#windows.activeWindow();
    if (!opener) {
      this.#handleOpenPath(sourcePath);
      return;
    }

    // Menu clicks cannot await; #openPathFromWindow reports its own failures.
    void this.#openPathFromWindow(opener, sourcePath);
  }

  /**
   * Builds a recent file's thumbnail specimen in its session's utility process.
   *
   * @remarks
   * Runs detached from the open or save that triggered it; failures such as
   * the session closing mid-build leave the previous thumbnail in place.
   */
  async #buildSpecimen(visit: RecentDocumentVisit, session: FontSessionHost): Promise<void> {
    try {
      const specimen = await session.workspaceProcess.specimen(visit.path);
      this.#recents?.setSpecimen(visit, specimen);
    } catch (error) {
      this.#log.warn("building recent file specimen failed", visit.path, error);
      this.#recents?.setSpecimenFailure(
        visit,
        error instanceof Error ? error.message : String(error),
      );
    }
  }

  #publishMenuBar(): void {
    const bar = this.#applicationMenu.menuBar();
    // Command states refresh after every command, including each edit; only an
    // actual change should re-render the drawn menus in every window.
    const serialized = JSON.stringify(bar);
    if (serialized === this.#publishedMenuBar) return;
    this.#publishedMenuBar = serialized;

    for (const window of this.#windows.allWindows()) {
      if (window.window.isDestroyed()) continue;
      ipc.send(window.window.webContents, "menu.barChanged", bar);
    }
  }

  #toggleDebugOverlay(id: DebugOverlayId): void {
    this.#debugOverlays = { ...this.#debugOverlays, [id]: !this.#debugOverlays[id] };
    this.#applicationMenu.refresh();

    for (const window of this.#windows.allWindows()) {
      if (window.window.isDestroyed()) continue;
      ipc.send(window.window.webContents, "debug.overlaysChanged", this.#debugOverlays);
    }
  }

  #publishRecents(): void {
    this.#applicationMenu.refresh();

    const documents = this.#recents?.list() ?? [];
    for (const window of this.#windows.allWindows()) {
      if (window.window.isDestroyed() || this.#replacedLaunchers.has(window)) continue;
      ipc.send(window.window.webContents, "recents.changed", documents);
    }
  }

  #focusExistingWorkspaceWindow(opener: Window | null, session: FontSessionHost): boolean {
    const existingWindow = session.activeWindow();
    if (!existingWindow) return false;

    existingWindow.focus();
    if (opener && this.#workspaces.getForBrowserWindow(opener.window) === null) {
      this.#closeReplacedLauncher(opener);
    }
    return true;
  }

  #openWorkspaceWindow(opener: Window | null, session: FontSessionHost): void {
    const closeOpener = opener
      ? this.#workspaces.getForBrowserWindow(opener.window) === null
      : false;

    const bounds = opener
      ? screen.getDisplayMatching(opener.window.getBounds()).workArea
      : screen.getPrimaryDisplay().workArea;
    const workspaceWindow = this.#createWindow(false, bounds);

    this.#workspaces.attachWindow(session.workspaceId, workspaceWindow);
    this.#loadWorkspace(workspaceWindow);

    if (closeOpener && opener) this.#closeReplacedLauncher(opener);
  }

  #closeReplacedLauncher(launcher: Window): void {
    // A second open of the same font, such as a double-click, reaches here after the first closed it.
    if (launcher.window.isDestroyed() || this.#replacedLaunchers.has(launcher)) return;
    this.#replacedLaunchers.add(launcher);
    launcher.close();
  }

  /** Starts the app-owned execution process independently of MCP availability. */
  async #startSandbox(): Promise<void> {
    const sandbox = new SandboxRuntimeProcess({
      capture: (input) => this.#capture(input),
      sessions: {
        list: () => Promise.resolve(this.#agentSessions()),
      },
      commands: {
        list: async ({ windowId }) => this.#agentCommands.list(windowId),
        run: (input) => this.#agentCommands.run(input),
      },
      editor: {
        inspect: ({ windowId, ifFontRevision }) => this.#inspectEditor(windowId, ifFontRevision),
        setTool: ({ windowId, ...input }) =>
          this.#controlEditor(windowId, (agent) => agent.controlEditor("editor.setTool", input)),
        showPage: ({ windowId, ...input }) =>
          this.#controlEditor(windowId, (agent) => agent.controlEditor("editor.showPage", input)),
        openGlyph: ({ windowId, ...input }) =>
          this.#controlEditor(windowId, (agent) => agent.controlEditor("editor.openGlyph", input)),
        setView: ({ windowId, ...input }) =>
          this.#controlEditor(windowId, (agent) => agent.controlEditor("editor.setView", input)),
        select: ({ windowId, ...input }) =>
          this.#controlEditor(windowId, (agent) => agent.controlEditor("editor.select", input)),
      },
      font: {
        get: ({ windowId, ifFontRevision }) =>
          this.#windowForAgentRequest(windowId).agent.getFont(ifFontRevision),
      },
      locations: {
        resolve: ({ windowId, location, ifFontRevision }) =>
          this.#windowForAgentRequest(windowId).agent.resolveLocation(location, ifFontRevision),
      },
      glyphs: {
        list: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.listGlyphs(input),
        get: ({ windowId, ifFontRevision, ...selector }) =>
          this.#windowForAgentRequest(windowId).agent.getGlyph(selector, ifFontRevision),
        resolve: ({ windowId, glyphIds, location, ifFontRevision }) =>
          this.#windowForAgentRequest(windowId).agent.resolveGlyphs(
            glyphIds,
            location,
            ifFontRevision,
          ),
      },
      sources: {
        get: ({ windowId, ifFontRevision, ...selector }) =>
          this.#windowForAgentRequest(windowId).agent.getSource(selector, ifFontRevision),
      },
      instances: {
        get: ({ windowId, ifFontRevision, ...selector }) =>
          this.#windowForAgentRequest(windowId).agent.getInstance(selector, ifFontRevision),
      },
      layers: {
        get: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.getLayer(input),
        resolve: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.resolveLayer(input),
        render: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.renderLayer(input),
      },
      kerning: {
        groups: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.kerningGroups(input),
        pairs: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.kerningPairs(input),
        resolve: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.resolveKerning(input),
        at: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.kerningAt(input),
      },
      text: {
        runs: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.text("text.runs", input),
        get: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.text("text.get", input),
        create: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.text("text.create", input),
        setText: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.text("text.setText", input),
        setCaret: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.text("text.setCaret", input),
        setOptions: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.text("text.setOptions", input),
        delete: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.text("text.delete", input),
      },
      pages: {
        create: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.edit("pages.create", input),
        rename: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.edit("pages.rename", input),
        delete: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.edit("pages.delete", input),
      },
      history: {
        undo: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.edit("history.undo", input),
        redo: ({ windowId, ...input }) =>
          this.#windowForAgentRequest(windowId).agent.edit("history.redo", input),
      },
    });
    this.#sandbox = sandbox;
    try {
      await sandbox.start();
    } catch (error) {
      sandbox.stop();
      this.#log.error("failed to start sandbox", error);
    }
  }

  async #startAgentConnections(): Promise<void> {
    const sandbox = this.#sandbox;
    if (!sandbox) throw new Error("Sandbox runtime was not initialized");

    const { port, serverName, command } = buildIdentity(app.getName());
    const testing = process.env.NODE_ENV === "test";
    const connections = new AgentConnections({
      settingsPath: path.join(app.getPath("userData"), "agent-connections.json"),
      serverName,
      port: testing ? 0 : port,
      createServer: (onActivity) =>
        new ShiftMcpServer({
          execute: (code) => sandbox.execute(code),
          capture: (input) => this.#capture(input),
          port: testing ? 0 : port,
          serverInfo: { name: serverName, version: app.getVersion() },
          commandLineTool: command,
          logger: createShiftLogger("app.mcp"),
          onActivity,
        }),
      log: createShiftLogger("app.agentConnections"),
    });
    connections.onChanged((state) => {
      for (const window of this.#windows.allWindows()) {
        if (window.window.isDestroyed()) continue;
        ipc.send(window.window.webContents, "agentConnections.changed", state);
      }
    });
    this.#agentConnections = connections;
    await connections.resume();
  }

  /**
   * Reads this build's `config.toml` and sends every change to every window.
   *
   * @remarks
   * Runs before Electron is ready, so a window's first request finds it.
   */
  #startConfig(): void {
    const config = new AppConfig({
      directory: configDirectory({
        platform: process.platform,
        buildName: buildIdentity(app.getName()).serverName,
        homeDirectory: app.getPath("home"),
        userDataDirectory: app.getPath("userData"),
        explicitUserDataDirectory: app.commandLine.hasSwitch("user-data-dir"),
        xdgConfigHome: process.env.XDG_CONFIG_HOME,
      }),
      // Unpackaged, main runs from apps/desktop/.vite/build, both under
      // electron-forge and when E2E launches main.js directly.
      bundledThemesDirectory: app.isPackaged
        ? path.join(process.resourcesPath, "themes")
        : path.join(__dirname, "..", "..", "themes"),
      log: createShiftLogger("app.config"),
    });
    config.onChanged((state) => {
      for (const window of this.#windows.allWindows()) {
        if (window.window.isDestroyed()) continue;
        ipc.send(window.window.webContents, "config.changed", state);
      }
    });
    void config.watch();
    this.#config = config;
  }

  #requireConfig(): AppConfig {
    if (!this.#config) throw new Error("Config is not ready yet");
    return this.#config;
  }

  #requireAgentConnections(): AgentConnections {
    if (!this.#agentConnections) throw new Error("Agent connections are not ready yet");
    return this.#agentConnections;
  }

  #stopSandbox(): void {
    this.#sandbox?.stop();
    this.#sandbox = null;
  }

  #agentSessions(): ShiftSession[] {
    const focusedWindowId = BrowserWindow.getFocusedWindow()?.id ?? null;
    const sessions: ShiftSession[] = [];

    for (const window of this.#windows.allWindows()) {
      const session = this.#workspaces.getForBrowserWindow(window.window);
      if (!session) continue;

      sessions.push({
        windowId: window.window.id,
        sessionId: session.sessionId,
        mode: session.mode,
        focused: window.window.id === focusedWindowId,
        editorConnected: window.agent.connected,
      });
    }

    return sessions;
  }

  #inspectEditor(
    windowId: number,
    ifFontRevision?: FontRevision,
  ): Promise<ShiftObservation<EditorInspection>> {
    return this.#controlEditor(windowId, (agent) => agent.inspectEditor(ifFontRevision));
  }

  /**
   * Makes one editor call in window `windowId`'s renderer and pairs the view
   * it answers with the window and font session it came from.
   */
  async #controlEditor(
    windowId: number,
    call: (agent: Window["agent"]) => Promise<ShiftObservation<EditorView>>,
  ): Promise<ShiftObservation<EditorInspection>> {
    const window = this.#windowForAgentRequest(windowId);
    const session = this.#workspaces.getForBrowserWindow(window.window);
    if (!session) throw new Error(`Shift window ${windowId} has no font session`);

    const { fontRevision, value: editor } = await call(window.agent);
    return {
      fontRevision,
      value: {
        ...editor,
        windowId,
        sessionId: session.sessionId,
        mode: session.mode,
      },
    };
  }

  async #capture({
    windowId,
    target,
    scale = 1,
    ifFontRevision,
  }: ShiftCaptureInput): Promise<ShiftObservation<ShiftCapture>> {
    const owner = this.#windowForAgentRequest(windowId);
    const fontRevision = await owner.agent.fontRevision(ifFontRevision);
    const browserWindow = owner.window;
    const webContents = browserWindow.webContents;
    let rectangle: Rectangle | undefined;
    const content = browserWindow.getContentBounds();
    let logicalSize = { width: content.width, height: content.height };

    if (target === "editor") {
      const bounds = await owner.agent.editorCaptureBounds();
      const zoom = webContents.getZoomFactor();
      const x = Math.max(0, Math.floor(bounds.x * zoom));
      const y = Math.max(0, Math.floor(bounds.y * zoom));
      const width = Math.min(content.width - x, Math.ceil(bounds.width * zoom));
      const height = Math.min(content.height - y, Math.ceil(bounds.height * zoom));
      if (width <= 0 || height <= 0) throw new Error("The Shift editor capture area is empty");
      rectangle = { x, y, width, height };
      logicalSize = { width, height };
    }

    const captured = await webContents.capturePage(rectangle);
    if (captured.isEmpty()) throw new Error(`Shift window ${windowId} produced an empty capture`);
    const outputSize = {
      width: Math.max(1, Math.round(logicalSize.width * scale)),
      height: Math.max(1, Math.round(logicalSize.height * scale)),
    };
    const capturedSize = captured.getSize();
    const image =
      capturedSize.width === outputSize.width && capturedSize.height === outputSize.height
        ? captured
        : captured.resize({ ...outputSize, quality: "best" });
    const size = image.getSize();

    await owner.agent.fontRevision(fontRevision);
    return {
      fontRevision,
      value: {
        captureId: randomUUID(),
        windowId,
        target,
        mimeType: "image/png",
        data: image.toPNG().toString("base64"),
        width: size.width,
        height: size.height,
        scale,
        capturedAt: new Date().toISOString(),
      },
    };
  }

  /** Runs `id` for `window`, as a command the window's renderer requests, then refreshes the menu. */
  async #runWindowCommand(window: Window, id: CommandId): Promise<void> {
    try {
      await this.#commands.run(id, this.#commandContext(window));
    } finally {
      this.#applicationMenu.updateCommandStates();
    }
  }

  #requireWindow(windowId: number): Window {
    const window = this.#windows.windowForId(windowId);
    if (!window) throw new Error(`Shift window ${windowId} is not open`);
    return window;
  }

  #windowForAgentRequest(windowId: number): Window {
    const window = this.#requireWindow(windowId);
    if (!this.#workspaces.getForBrowserWindow(window.window)) {
      throw new Error(`Shift window ${windowId} has no font session`);
    }
    return window;
  }

  #fontSessionForSender(sender: WebContents, operation: string): FontSessionHost {
    const window = this.#requireWindowForWebContents(sender);
    const session = this.#workspaces.getForBrowserWindow(window.window);
    if (!session) {
      throw new Error(`${operation} requires a workspace-bound window`);
    }

    return session;
  }

  #requireDocumentsRoot(): string {
    if (!this.#documentsRoot) throw new Error("documents root is not ready");
    return this.#documentsRoot;
  }

  #requireWindowForWebContents(webContents: WebContents): Window {
    const browserWindow = BrowserWindow.fromWebContents(webContents);
    const window = browserWindow ? this.#windows.windowForBrowserWindow(browserWindow) : null;
    if (!window) {
      throw new Error("workspace request came from an unknown window");
    }

    return window;
  }
}

/** Centres the 4:3 launcher on the primary display, capped to 90% of smaller screens. */
/** Whether a font path is a format stored as a folder, which needs the folder picker. */
function isFontFolderPath(sourcePath: string): boolean {
  return FONT_FOLDER_EXTENSIONS.includes(path.extname(sourcePath).slice(1).toLowerCase());
}

function launcherBounds(): Rectangle {
  const workArea = screen.getPrimaryDisplay().workArea;
  const width = Math.min(LAUNCHER_WIDTH, Math.round(workArea.width * LAUNCHER_MAX_SCREEN_SHARE));
  const height = Math.min(LAUNCHER_HEIGHT, Math.round(workArea.height * LAUNCHER_MAX_SCREEN_SHARE));
  return {
    x: workArea.x + Math.round((workArea.width - width) / 2),
    y: workArea.y + Math.round((workArea.height - height) / 2),
    width,
    height,
  };
}

/**
 * The names that keep each Shift build apart on one machine: its fixed MCP
 * port, MCP server name, and installed command-line tool.
 */
function buildIdentity(appName: string): { port: number; serverName: string; command: string } {
  switch (appName) {
    case "Shift":
      return { port: 17461, serverName: "shift", command: "shift-cli" };
    case "Shift Nightly":
      return { port: 17462, serverName: "shift-nightly", command: "shift-cli-nightly" };
    case "Shift Dev":
      return { port: 17463, serverName: "shift-dev", command: "shift-cli-dev" };
    case "Shift Nightly Dev":
      return { port: 17464, serverName: "shift-nightly-dev", command: "shift-cli-nightly-dev" };
    default:
      throw new Error(`Unknown Shift distribution: ${appName}`);
  }
}

/** The `shift-cli` shipped with this build and how this platform puts it on PATH. */
function createCommandLineTool(): CommandLineTool {
  const log = createShiftLogger("app.commandLineTool");
  const { command } = buildIdentity(app.getName());
  const resolveCommand = () => resolveCommandInLoginShell(command);
  // Packaging names the bundled binary after the build's command, so Windows,
  // which puts the bundled directory itself on PATH, keeps builds apart too.
  const bundledPath = app.isPackaged
    ? path.join(process.resourcesPath, "bin", executableName(command))
    : developmentCommandLineTool();

  if (process.platform === "win32") {
    // A development binary is named `shift-cli`, not the build's command, so
    // putting its directory on PATH would take the release command's name.
    return new CommandLineTool({
      bundledPath: app.isPackaged ? bundledPath : null,
      command,
      install: { kind: "userPath" },
      userPath: windowsUserPath,
      log,
    });
  }
  if (process.platform === "linux" && process.env.APPIMAGE) {
    return new CommandLineTool({
      bundledPath,
      command,
      install: { kind: "copy", directory: path.join(os.homedir(), ".local", "bin") },
      resolveCommand,
      log,
    });
  }
  return new CommandLineTool({
    bundledPath,
    command,
    install: { kind: "link", directory: "/usr/local/bin" },
    elevate: process.platform === "darwin" ? elevateWithOsascript : elevateWithPkexec,
    resolveCommand,
    log,
  });
}

/** In development, the most recently built `shift-cli` in the Cargo target directory. */
function developmentCommandLineTool(): string | null {
  const targetRoot =
    process.env.CARGO_TARGET_DIR ?? path.resolve(app.getAppPath(), "..", "..", "target");
  const candidates = ["release", "debug"]
    .map((profile) => path.join(targetRoot, profile, executableName("shift-cli")))
    .filter((candidate) => fs.existsSync(candidate))
    .sort(comparing((candidate) => fs.statSync(candidate).mtimeMs, descending));
  return candidates[0] ?? null;
}
