// See the Electron documentation for details on how to use preload scripts:
// https://www.electronjs.org/docs/latest/tutorial/process-model#preload-scripts

const { contextBridge, ipcRenderer } = require("electron");
import type { IpcRendererEvent } from "electron";
import type { ShiftHost } from "../shared/host/ShiftHost";
import { invoke, listen } from "../shared/ipc/renderer";
import { layerReaderHost } from "./layerReaders";

const shiftHost: ShiftHost = {
  platform: process.platform,
  agent: {
    connect: invoke(ipcRenderer, "agent.connect"),
  },
  agentConnections: {
    state: invoke(ipcRenderer, "agentConnections.state"),
    setAllowed: invoke(ipcRenderer, "agentConnections.setAllowed"),
    onChanged: listen(ipcRenderer, "agentConnections.changed"),
  },
  config: {
    state: invoke(ipcRenderer, "config.state"),
    setTheme: invoke(ipcRenderer, "config.setTheme"),
    reveal: invoke(ipcRenderer, "config.reveal"),
    onChanged: listen(ipcRenderer, "config.changed"),
  },
  commands: {
    run: invoke(ipcRenderer, "commands.run"),
    onRunRendererCommand: listen(ipcRenderer, "commands.runRenderer"),
  },
  document: {
    connect: invoke(ipcRenderer, "document.connect"),
  },
  session: {
    mode: invoke(ipcRenderer, "session.mode"),
    connect: invoke(ipcRenderer, "session.connect"),
    ready: invoke(ipcRenderer, "session.ready"),
  },
  window: {
    reopenDocument: invoke(ipcRenderer, "window.reopenDocument"),
    ready: invoke(ipcRenderer, "window.ready"),
    setTitleBarColors: invoke(ipcRenderer, "window.setTitleBarColors"),
    buttonLayout: invoke(ipcRenderer, "window.buttonLayout"),
  },
  menu: {
    bar: invoke(ipcRenderer, "menu.bar"),
    activate: invoke(ipcRenderer, "menu.activate"),
    onBarChanged: listen(ipcRenderer, "menu.barChanged"),
  },
  errors: {
    reportRenderer: invoke(ipcRenderer, "errors.reportRenderer"),
  },
  update: {
    notice: invoke(ipcRenderer, "update.notice"),
    startDownload: invoke(ipcRenderer, "update.startDownload"),
    restartToUpdate: invoke(ipcRenderer, "update.restartToUpdate"),
    later: invoke(ipcRenderer, "update.later"),
    onNoticeChanged: listen(ipcRenderer, "update.noticeChanged"),
  },
  debug: {
    overlays: invoke(ipcRenderer, "debug.overlays"),
    onOverlaysChanged: listen(ipcRenderer, "debug.overlaysChanged"),
  },
  ui: {
    onZoomChanged: listen(ipcRenderer, "ui.zoomChanged"),
  },
  recents: {
    list: invoke(ipcRenderer, "recents.list"),
    open: invoke(ipcRenderer, "recents.open"),
    remove: invoke(ipcRenderer, "recents.remove"),
    restore: invoke(ipcRenderer, "recents.restore"),
    reveal: invoke(ipcRenderer, "recents.reveal"),
    locate: invoke(ipcRenderer, "recents.locate"),
    onChanged: listen(ipcRenderer, "recents.changed"),
  },
  exports: {
    chooseFolder: invoke(ipcRenderer, "exports.chooseFolder"),
    reveal: invoke(ipcRenderer, "exports.reveal"),
  },
  clipboard: {
    writeText: invoke(ipcRenderer, "clipboard.writeText"),
    readText: invoke(ipcRenderer, "clipboard.readText"),
    availableFormats: invoke(ipcRenderer, "clipboard.availableFormats"),
  },
  layers: layerReaderHost(),
};

contextBridge.exposeInMainWorld("shiftHost", shiftHost);

// MessagePorts cannot cross the context bridge; relay them into the page.
ipcRenderer.on("agent.port", (event: IpcRendererEvent) => {
  window.postMessage({ type: "agent.port" }, "*", event.ports);
});

ipcRenderer.on("session.port", (event: IpcRendererEvent) => {
  window.postMessage({ type: "session.port" }, "*", event.ports);
});

ipcRenderer.on("document.port", (event: IpcRendererEvent) => {
  window.postMessage({ type: "document.port" }, "*", event.ports);
});
