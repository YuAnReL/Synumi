"use strict";

const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("trayMenu", Object.freeze({
  choose: (action) => ipcRenderer.invoke("companion:tray-action", action),
}));
