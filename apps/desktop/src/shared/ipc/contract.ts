import type { CommandId, RendererCommandId } from "../commands";
import type { FontSessionMode, WorkspaceDocumentState } from "../workspace/lanes";
import type { UpdateNotice } from "../update/types";
import type { RecentDocument } from "../recents";
import type { AgentConnectionsState } from "../agent/connections";
import type { AgentConnection } from "../agent/protocol";
import type { AppConfigState, ThemeSetting } from "../config/config";
import type { DebugOverlays } from "../debug";
import type { MenuBar, TitleBarColors, WindowButtonLayout } from "../menu/types";

export type DocumentCallMap = {
  "document.state": { request: void; response: WorkspaceDocumentState | null };
  "document.save": {
    request: { path: string | null };
    response: WorkspaceDocumentState;
  };
  /** Closes the window's reader of the store, before the workspace deletes its files on close. */
  "document.releaseStore": { request: void; response: null };
};

export type DocumentEventMap = Record<string, never>;

export type RendererErrorReport = {
  productVersion: string | null;
  buildCommit: string | null;
  route: string;
  boundaryName: string;
  message: string;
  stack: string | null;
  componentStack?: string;
};

/**
 * Defines request/response channels that the renderer may invoke on main.
 *
 * @remarks
 * This is the private transport contract underneath the Shift host API. Add
 * channels here only when preload needs a new main-process capability.
 */
export type RendererToMain = {
  "agent.connect": () => AgentConnection;
  "agentConnections.state": () => AgentConnectionsState;
  /** Persists whether local agents may connect and starts or stops the MCP server. */
  "agentConnections.setAllowed": (allowed: boolean) => AgentConnectionsState;
  "commands.run": (id: CommandId) => void;
  /** Returns the Debug menu's overlay toggles. */
  "debug.overlays": () => DebugOverlays;
  "config.state": () => AppConfigState;
  /** Writes the theme setting to `config.toml`; rejects when the file has errors. */
  "config.setTheme": (theme: ThemeSetting) => AppConfigState;
  /** Opens this build's config folder in the system file manager. */
  "config.reveal": () => void;
  "clipboard.readText": () => string;
  "clipboard.availableFormats": () => readonly string[];
  /** Shows a native folder chooser for an export; resolves null when canceled. */
  "exports.chooseFolder": (defaultPath: string | null) => string | null;
  "exports.reveal": (path: string) => void;
  "clipboard.writeText": (text: string) => void;
  /**
   * Asks main to transfer a document request lane to the renderer. The port
   * arrives separately on the `document.port` postMessage channel because ports
   * cannot travel through `invoke` responses.
   */
  "document.connect": () => void;
  /** Returns the backend capability selected for the sender's font session. */
  "session.mode": () => Exclude<FontSessionMode, "memory">;
  /**
   * Asks main to wire a sync lane to the font session process. The port itself
   * arrives separately on the `session.port` postMessage channel because ports
   * cannot travel through `invoke` responses.
   */
  "session.connect": () => void;
  "session.ready": () => void;
  "window.reopenDocument": () => void;
  /** Reports that the sender's first meaningful content is rendered, so main can show it. */
  "window.ready": () => void;
  /** Recolours the native window controls drawn over the sender's title bar (Windows and Linux). */
  "window.setTitleBarColors": (colors: TitleBarColors) => void;
  /** Returns the desktop's window-button layout on Linux, or null where the system draws them. */
  "window.buttonLayout": () => WindowButtonLayout | null;
  /** Returns the Windows and Linux menus for the sender's menu bar; empty on macOS. */
  "menu.bar": () => MenuBar;
  /** Runs a menu bar item for the sender window, as the native menu would. */
  "menu.activate": (itemId: string) => void;
  "errors.reportRenderer": (report: RendererErrorReport) => void;
  /** Returns what the update strip shows now, for a window that has just loaded. */
  "update.notice": () => UpdateNotice;
  "update.startDownload": () => void;
  "update.restartToUpdate": () => void;
  /** Hides the strip until the next update, or until Check for Updates finds this one again. */
  "update.later": () => void;
  "recents.list": () => RecentDocument[];
  /** Opens a recent file from the sender window, replacing it when it is the launcher. */
  "recents.open": (path: string) => void;
  /** Returns the removed entry so the renderer can offer undo. */
  "recents.remove": (path: string) => RecentDocument | null;
  "recents.restore": (document: RecentDocument) => void;
  "recents.reveal": (path: string) => void;
  /** Asks for the new location of a missing file, opens it, and drops the stale entry. */
  "recents.locate": (path: string) => void;
};

/**
 * Defines broadcast channels that main may send to renderer windows.
 *
 * @remarks
 * Add channels here only when main owns the state change and the renderer
 * merely reflects it.
 */
export type MainToRenderer = {
  /** Requests that the active renderer run an editor-owned command. */
  "commands.runRenderer": (id: RendererCommandId) => void;
  /** Interface size changed via the View menu or its accelerators. */
  "ui.zoomChanged": (percent: number) => void;
  /** What the update strip shows changed: an update was found, downloaded further, finished, or put off. */
  "update.noticeChanged": (notice: UpdateNotice) => void;
  /** Agent connections were allowed or disallowed, failed to start, or saw a request. */
  "agentConnections.changed": (state: AgentConnectionsState) => void;
  /** `config.toml` changed in Settings or in another program. */
  "config.changed": (state: AppConfigState) => void;
  /** Recent files changed after an open, Save As, removal, or Clear Menu. */
  "recents.changed": (documents: RecentDocument[]) => void;
  /** A Debug menu overlay was toggled. */
  "debug.overlaysChanged": (overlays: DebugOverlays) => void;
  /** The Windows and Linux menus changed: rebuilt, or command states re-evaluated. */
  "menu.barChanged": (bar: MenuBar) => void;
};
