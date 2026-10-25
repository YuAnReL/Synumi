"use strict";

const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("companion", Object.freeze({
  state: () => ipcRenderer.invoke("companion:state"),
  decide: (id, action, text) => ipcRenderer.invoke("companion:decision", { id, action, ...(text === undefined ? {} : { text }) }),
  edit: (id, text) => ipcRenderer.invoke("companion:edit", { id, text }),
  dismiss: () => ipcRenderer.invoke("companion:dismiss"),
  settings: () => ipcRenderer.invoke("companion:settings"),
  save: (value) => ipcRenderer.invoke("companion:save", value),
  startup: (enabled) => ipcRenderer.invoke("companion:startup", { enabled }),
  model: (action, value) => ipcRenderer.invoke("companion:model", { action, value }),
  check: (value) => ipcRenderer.invoke("companion:check", value),
  provider: () => ipcRenderer.invoke("companion:provider"),
  account: (action, id) => ipcRenderer.invoke("companion:account", { action, id }),
  onState: (callback) => {
    const listener = (_event, value) => callback(value);
    ipcRenderer.on("companion:state", listener);
    return () => ipcRenderer.removeListener("companion:state", listener);
  },
}));
