import type { CommandId, RendererCommandId } from "../commands";
import type { UpdateNotice } from "../update/types";
import type { RendererErrorReport } from "../ipc/contract";
import type { FontSessionMode, FontStoreLocation } from "../workspace/lanes";
import type { RecentDocument } from "../recents";
import type { AgentConnection } from "../agent/protocol";
import type { AgentConnectionsState } from "../agent/connections";
import type { AppConfigState, ThemeSetting } from "../config/config";
import type { DebugOverlays } from "../debug";
import type { MenuBar, TitleBarColors, WindowButtonLayout } from "../menu/types";

/**
 * Renderer-facing API for Electron app-shell behavior.
 *
 * @remarks
 * This is the product API exposed by preload as `window.shiftHost`. Renderer
 * code should depend on this shape instead of Electron's `ipcRenderer` or raw
 * IPC channel names.
 */
export interface ShiftHost {
  /** Operating system that owns the current application window. */
  platform: NodeJS.Platform;
  /** Connects this renderer to main-owned live agent requests. */
  agent: {
    connect: () => Promise<AgentConnection>;
  };
  /** Runs app commands owned by the main process. */
  commands: {
    /**
     * Requests that main run a registered command.
     *
     * @param id - Command identity from the shared command list.
     * @throws {Error} when the preload bridge is unavailable or main rejects the command.
     */
    run: (id: CommandId) => Promise<void>;
    /**
     * Subscribes to commands that main asks the active renderer to execute.
     *
     * @param callback - receives the renderer-owned command identity.
     * @returns an unsubscribe function.
     */
    onRunRendererCommand: (callback: (id: RendererCommandId) => void) => () => void;
  };
  /** Connects the renderer to main-owned document requests. */
  document: {
    /**
     * Asks main to transfer a document request lane for the sender's workspace.
     *
     * @remarks
     * The renderer half arrives via the `document.port` postMessage relay;
     * install that listener before calling. Main rejects the request when the
     * sender window is not bound to a workspace.
     */
    connect: () => Promise<void>;
  };
  /** Connects the renderer to its selected font-session backend. */
  session: {
    mode: () => Promise<Exclude<FontSessionMode, "memory">>;
    /**
     * Asks main to transfer a fresh sync-lane port to the session process.
     *
     * @remarks
     * The renderer half arrives via the `session.port` postMessage relay.
     */
    connect: () => Promise<void>;
    ready: () => Promise<void>;
  };
  /** Controls and observes the main-owned application update flow. */
  update: {
    /** Returns what the update strip shows now. */
    notice: () => Promise<UpdateNotice>;
    /** Starts downloading the available update; the strip shows its progress. */
    startDownload: () => Promise<void>;
    /** Restarts the application after document confirmation and installs the ready update. */
    restartToUpdate: () => Promise<void>;
    /** Hides the strip in every window, keeping the update and any download. */
    later: () => Promise<void>;
    /**
     * Subscribes to changes in what the update strip shows.
     *
     * @param callback - receives the new notice.
     * @returns an unsubscribe function.
     */
    onNoticeChanged: (callback: (notice: UpdateNotice) => void) => () => void;
  };
  /** Native window operations owned by the main process. */
  window: {
    /** Reconstructs this document renderer without clearing recovery state. */
    reopenDocument: () => Promise<void>;
    /**
     * Tells main this window has rendered its content and can be shown.
     *
     * @remarks
     * Windows that main creates hidden, such as the launcher, appear on this
     * signal instead of on first paint; repeated calls are ignored.
     */
    ready: () => Promise<void>;
    /**
     * Recolours the native window controls drawn over this window's title bar.
     *
     * @remarks
     * Windows and Linux only; macOS ignores it. Call whenever the theme resolves.
     */
    setTitleBarColors: (colors: TitleBarColors) => Promise<void>;
    /**
     * Returns where the window buttons Shift draws on Linux belong.
     *
     * @returns null on macOS and Windows, where Shift does not draw them.
     */
    buttonLayout: () => Promise<WindowButtonLayout | null>;
  };
  /** The Windows and Linux application menus, drawn by the renderer in the toolbar row. */
  menu: {
    /** Returns the current menus; empty on macOS, which keeps its native menu bar. */
    bar: () => Promise<MenuBar>;
    /**
     * Runs a menu item for this window, as the native menu would.
     *
     * @param itemId - `id` of a `command` item from {@link bar}.
     */
    activate: (itemId: string) => Promise<void>;
    /**
     * Subscribes to menu changes: Open Recent updates and enabled-state changes.
     *
     * @returns an unsubscribe function.
     */
    onBarChanged: (callback: (bar: MenuBar) => void) => () => void;
  };
  /** Privacy-safe renderer diagnostics reported to the main log. */
  errors: {
    reportRenderer: (report: RendererErrorReport) => Promise<void>;
  };
  /** App-shell UI events owned by the main process. */
  /** Development-build overlays toggled from the Debug menu. */
  debug: {
    /** Returns the current overlay toggles; all off in a packaged build. */
    overlays: () => Promise<DebugOverlays>;
    /**
     * Subscribes to overlay toggles from the Debug menu.
     *
     * @returns an unsubscribe function.
     */
    onOverlaysChanged: (callback: (overlays: DebugOverlays) => void) => () => void;
  };
  ui: {
    /**
     * Subscribes to interface-size changes driven by the View menu.
     *
     * @returns an unsubscribe function.
     */
    onZoomChanged: (callback: (percent: number) => void) => () => void;
  };
  /** Whether local agents may connect over MCP, and what they are doing. */
  agentConnections: {
    state: () => Promise<AgentConnectionsState>;
    /** Allows or disallows agent connections; resolves with the resulting state. */
    setAllowed: (allowed: boolean) => Promise<AgentConnectionsState>;
    /**
     * Subscribes to agent connection changes.
     *
     * @returns an unsubscribe function.
     */
    onChanged: (callback: (state: AgentConnectionsState) => void) => () => void;
  };
  /** This build's `config.toml`, the source of truth for app settings such as the theme. */
  config: {
    state: () => Promise<AppConfigState>;
    /**
     * Writes the theme setting to `config.toml`, creating it if needed.
     *
     * @remarks
     * Rejects without changing the file when it has errors.
     */
    setTheme: (theme: ThemeSetting) => Promise<AppConfigState>;
    /** Opens the config folder in the system file manager. */
    reveal: () => Promise<void>;
    /**
     * Subscribes to config changes from Settings or other programs.
     *
     * @returns an unsubscribe function.
     */
    onChanged: (callback: (state: AppConfigState) => void) => () => void;
  };
  /** Main-owned list of files Shift has opened. */
  recents: {
    /** Returns recent files, newest first, with a fresh missing-file check. */
    list: () => Promise<RecentDocument[]>;
    /**
     * Opens a recent file from this window.
     *
     * @remarks
     * Main shows a native failure message when the file cannot be opened.
     */
    open: (path: string) => Promise<void>;
    /**
     * Removes one file from recents.
     *
     * @returns the removed entry for {@link restore}, or null when it was already gone.
     */
    remove: (path: string) => Promise<RecentDocument | null>;
    /** Puts a removed entry back in its original time order. */
    restore: (document: RecentDocument) => Promise<void>;
    /** Shows the file in Finder or the platform file manager. */
    reveal: (path: string) => Promise<void>;
    /** Asks for the new location of a missing file and opens it. */
    locate: (path: string) => Promise<void>;
    /**
     * Subscribes to recent-file changes.
     *
     * @returns an unsubscribe function.
     */
    onChanged: (callback: (documents: RecentDocument[]) => void) => () => void;
  };
  /** Native choices the Export section needs from the app shell. */
  exports: {
    /**
     * Shows a folder chooser for an export's destination.
     *
     * @param defaultPath - folder the chooser opens at, or null for the system default.
     * @returns the chosen folder, or null when canceled.
     */
    chooseFolder: (defaultPath: string | null) => Promise<string | null>;
    /** Shows an exported file or folder in Finder or the platform file manager. */
    reveal: (path: string) => Promise<void>;
  };
  /** System clipboard access owned by the app shell. */
  clipboard: {
    writeText: (text: string) => Promise<void>;
    readText: () => Promise<string>;
    /** The MIME types the clipboard offers, such as `text/plain` and `text/html`; none when it is empty. */
    availableFormats: () => Promise<readonly string[]>;
  };
  /**
   * Synchronous, read-only access to the open workspace's stored layers, so
   * the window's editing engine can load what an edit reads within the edit,
   * and to the glyphs of a UFO, designspace or Glyphs file the window
   * previews.
   *
   * @remarks
   * A store's calls block on SQLite and return committed state, including
   * unsaved edits in a document's recovery overlay. A source file's calls
   * convert the glyphs they read from the file, and never write. Writes stay
   * in the utility process.
   */
  layers: LayerReaderHost;
}

/** Handle-based read-only layer access; handles are opaque numbers. */
export interface LayerReaderHost {
  /**
   * Opens a reader for the store at `location`.
   *
   * @throws {Error} when the store cannot be opened read-only.
   */
  open: (location: FontStoreLocation) => number;
  /**
   * Opens a reader for the UFO, designspace, `.glyphs` or `.glyphspackage`
   * file at `path`, read glyph by glyph: it imports nothing, and converts a
   * glyph's outlines only when a request reads its layers. Its glyph ids are
   * the ones the utility's preview of the same file uses.
   *
   * @throws {Error} when `path` is not an authored font format or cannot be read.
   */
  openSource: (path: string) => number;
  /**
   * The font a source reader opened, with every layer a placeholder that
   * keeps its advance, as named-field MessagePack: what an engine session
   * opens with, as from a workspace's `encodedDirectory`.
   *
   * @throws {Error} for an unknown reader, one that reads a store, or one closed.
   */
  sourceDirectory: (reader: number) => Uint8Array;
  /**
   * Answers one request of shift-engine's `StoreReader` protocol, as the
   * engine encoded it, from the reader's store or file; the window passes it on
   * unchanged. A store failure comes back in the reply, as the method's error.
   *
   * @param blobs - The request's blobs, the last of them the names it uses.
   * @returns The reply's numbers and blobs, the last of them the names it uses.
   * @throws {Error} for an unknown reader.
   */
  request: (
    reader: number,
    method: number,
    numbers: Float64Array,
    blobs: readonly Uint8Array[],
  ) => { numbers: Float64Array; blobs: Uint8Array[] };
  /** Releases a reader; unknown handles are ignored. */
  close: (reader: number) => void;
}
