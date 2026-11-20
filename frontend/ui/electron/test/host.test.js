"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const vm = require("node:vm");
const { createRequire } = require("node:module");
const { EventEmitter } = require("node:events");
const { pathToFileURL } = require("node:url");

test("standalone host opens setup, authenticates IPC, wires the shortcut, and saves without losing its old binding", async (t) => {
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), "word-refiner-host-"));
  t.after(() => fs.rm(directory, { recursive: true, force: true }));
  const routes = new Map(), shortcuts = new Map(), windows = [];
  let tray, exit, checkedConfig, session, quitCount = 0, captures = 0;
  class Window extends EventEmitter {
    constructor(options) {
      super(); this.options = options; windows.push(this);
      this.webContents = new EventEmitter(); this.webContents.mainFrame = { url: "" };
      Object.assign(this.webContents, { setWindowOpenHandler() {}, send(_channel, value) { this.lastState = value; },
        session: { setPermissionRequestHandler() {}, setPermissionCheckHandler() {} } });
    }
    isDestroyed() { return false; }
    isVisible() { return Boolean(this.visible); }
    isFocused() { return Boolean(this.focused); }
    getNativeWindowHandle() { return Buffer.from([1, 0, 0, 0, 0, 0, 0, 0]); }
    setMenu() {} setBounds(value) { this.bounds = value; }
    show() { this.visible = true; this.focused = true; }
    showInactive() { this.visible = true; }
    hide() { this.visible = false; this.focused = false; }
    focus() { this.focused = true; }
    close() { this.hide(); this.emit("closed"); }
    async loadFile(file) { this.webContents.mainFrame.url = pathToFileURL(file).href; }
  }
  const app = new EventEmitter();
  Object.assign(app, { setName() {}, requestSingleInstanceLock: () => true, whenReady: () => Promise.resolve(),
    getPath: () => directory, exit: (code) => { exit = code; }, quit() { quitCount++; } });
  const electron = { app, BrowserWindow: Window, ipcMain: { handle: (name, fn) => routes.set(name, fn) },
    Tray: class extends EventEmitter { constructor() { super(); tray = this; } setToolTip() {} setContextMenu() {} destroy() {} },
    Menu: { buildFromTemplate: (items) => items }, nativeImage: { createFromPath: () => ({}) },
    globalShortcut: { register: (key, callback) => { if (shortcuts.has(key) || key === "taken") return false;
      shortcuts.set(key, callback); return true; }, unregister: (key) => shortcuts.delete(key), unregisterAll: () => shortcuts.clear() },
    screen: { getCursorScreenPoint: () => ({ x: 0, y: 0 }),
      getDisplayNearestPoint: () => ({ workArea: { x: 0, y: 0, width: 1280, height: 720 } }) },
    shell: { openPath: async () => "" } };
  const filename = path.resolve(__dirname, "../main.js"), localRequire = createRequire(filename);
  vm.runInNewContext(await fs.readFile(filename, "utf8"), {
    require: (name) => name === "electron" ? electron : name === "./backend-client" ? {
      ...localRequire(name), createBackendChecker: (value) => async () => {
        checkedConfig = value; return { ok: false, reason: "python_unavailable", message: "Synthetic Python failure" };
      },
    } : name === "../../platforms/windows/composer" ? {
      createWindowsComposer: () => ({ async capture() { captures++; throw new Error("unsupported_platform"); } }),
    } : name === "./session" ? { CompanionSession: class extends localRequire(name).CompanionSession {
      constructor(options) { super(options); session = this; }
    } } : localRequire(name), __dirname: path.dirname(filename),
    process: { platform: "win32", pid: process.pid }, AbortController,
  }, { filename });
  for (let i = 0; i < 100 && !tray && exit === undefined; i++) await new Promise((resolve) => setTimeout(resolve, 5));
  assert.equal(exit, undefined); assert.ok(tray);
  const window = windows[0], event = { sender: window.webContents, senderFrame: window.webContents.mainFrame };
  const initial = routes.get("companion:state")(event);
  assert.equal(initial.phase, "settings");
  assert.equal(initial.startup.available, false);
  assert.equal(window.bounds.height, 580);
  assert.equal(window.options.webPreferences.sandbox, true);
  assert.throws(() => routes.get("companion:state")({ sender: window.webContents, senderFrame: { url: event.senderFrame.url } }), /untrusted_sender/);
  await assert.rejects(routes.get("companion:account")({ sender: {}, senderFrame: event.senderFrame }, { action: "signin" }), /untrusted_sender/);
  await assert.rejects(routes.get("companion:model")({ sender: {}, senderFrame: event.senderFrame }, { action: "save", value: {} }), /untrusted_sender/);
  assert.throws(() => routes.get("companion:startup")({ sender: {}, senderFrame: event.senderFrame }, { enabled: true }), /untrusted_sender/);
  assert.equal(routes.get("companion:startup")(event, { enabled: "true" }).ok, false);
  assert.equal(routes.get("companion:startup")(event, { enabled: true, path: "arbitrary.exe" }).ok, false);
  assert.equal(routes.get("companion:startup")(event, { enabled: true }).ok, false, "Development runs cannot register a Windows login item.");
  assert.equal((await routes.get("companion:account")(event, { action: "status" })).account.connected, false);
  assert.equal(JSON.parse(await fs.readFile(path.join(directory, "provider.json"), "utf8")).provider, "openai_chatgpt");
  const save = routes.get("companion:save"), original = initial.config;
  const check = routes.get("companion:check");
  await assert.rejects(check({ sender: {}, senderFrame: event.senderFrame }, original), /untrusted_sender/);
  assert.equal((await check(event, { ...original, root: "relative" })).ok, false);
  assert.equal((await check(event, original)).reason, "python_unavailable");
  assert.deepEqual(checkedConfig, original);
  await assert.rejects(fs.access(path.join(directory, "companion.json")), { code: "ENOENT" });
  assert.equal((await save(event, { ...original, shortcut: "taken" })).ok, false);
  assert.ok(shortcuts.has(original.shortcut));
  const next = { ...original, shortcut: "Control+Shift+Alt+R" };
  const first = save(event, next), second = save(event, next);
  assert.equal((await second).ok, false); assert.equal((await first).ok, true);
  assert.equal(shortcuts.has(original.shortcut), false); assert.ok(shortcuts.has(next.shortcut));
  assert.deepEqual(JSON.parse(await fs.readFile(path.join(directory, "companion.json"), "utf8")), next);
  assert.equal(window.bounds.height, 88);
  assert.equal(routes.get("companion:startup")(event, { enabled: true }).ok, false, "Startup changes require the settings view.");
  window.visible = false;
  app.emit("second-instance", {}, ["Word Refiner.exe", "--startup"]);
  assert.equal(window.visible, false, "A duplicate login launch must stay quiet.");
  app.emit("second-instance", {}, ["Word Refiner.exe"]);
  assert.equal(window.visible, true, "A manual launch still opens Settings.");
  routes.get("companion:settings")(event);
  assert.equal(window.bounds.height, 580);
  shortcuts.get(next.shortcut)();
  await new Promise(setImmediate);
  assert.equal(window.webContents.lastState.phase, "unsupported_platform");
  assert.equal(window.webContents.lastState.original, undefined);
  assert.equal(window.bounds.width, 624);
  assert.equal(window.bounds.height, 88);
  window.focused = false;
  for (const phase of ["refining", "ready", "failed"]) {
    session.publish({ id: "synthetic-review", phase });
    assert.equal(window.visible, true);
    assert.equal(window.focused, false, "Review updates must not take focus from another window.");
  }
  session.publish({ id: "synthetic-review", phase: "suspended" });
  assert.equal(window.visible, false);
  session.publish({ id: "synthetic-review", phase: "ready" });
  assert.equal(window.visible, true); assert.equal(window.focused, false);
  session.publish({ id: "synthetic-review", phase: "expired", silent: true });
  assert.equal(window.visible, false); assert.equal(window.focused, false);
  assert.throws(() => routes.get("companion:edit")({ sender: {}, senderFrame: event.senderFrame },
    { id: "synthetic-edit", text: "Untrusted edit" }), /untrusted_sender/);
  session.active = { id: "synthetic-edit", phase: "ready", snapshot: { text: "Original" },
    view: { id: "synthetic-edit", phase: "ready", refined: "Suggestion" } };
  assert.equal(routes.get("companion:edit")(event, { id: "another-review", text: "Wrong draft" }), false);
  assert.equal(routes.get("companion:edit")(event, { id: "synthetic-edit", text: "Manual wording" }), true);
  assert.equal(routes.get("companion:state")(event).refined, "Manual wording");
  session.suspend(session.active);
  assert.equal(routes.get("companion:edit")(event, { id: "synthetic-edit", text: "Last queued keystroke" }), true);
  assert.equal(routes.get("companion:state")(event).phase, "suspended");
  assert.equal(routes.get("companion:state")(event).refined, undefined);
  session.active = null;
  const trayAction = routes.get("companion:tray-action");
  const openTray = async () => {
    tray.emit("right-click", {}, { x: 1175, y: 700, width: 24, height: 20 });
    await new Promise(setImmediate);
    const menu = windows.at(-1);
    assert.notEqual(menu, window);
    assert.equal(menu.visible, true);
    assert.equal(menu.options.height, 152);
    return { menu, sender: { sender: menu.webContents, senderFrame: menu.webContents.mainFrame } };
  };
  let popup = await openTray();
  const capturesBeforeTray = captures;
  shortcuts.get(next.shortcut)();
  assert.equal(captures, capturesBeforeTray, "The tray menu cannot become a refinement target.");
  assert.throws(() => trayAction(event, "quit"), /untrusted_sender/);
  assert.equal(trayAction(popup.sender, "unknown"), false);
  assert.equal(trayAction(popup.sender, "help"), true);
  assert.equal(window.webContents.lastState.phase, "welcome");
  assert.equal(window.webContents.lastState.shortcut, next.shortcut);
  assert.equal(popup.menu.visible, false);
  popup = await openTray();
  popup.menu.emit("blur");
  assert.equal(popup.menu.visible, false);
  popup = await openTray();
  assert.equal(trayAction(popup.sender, "settings"), true);
  assert.equal(window.webContents.lastState.phase, "settings");
  popup = await openTray();
  assert.equal(trayAction(popup.sender, "quit"), true);
  assert.equal(quitCount, 1);
});
