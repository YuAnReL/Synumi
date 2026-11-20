"use strict";

const { app, BrowserWindow, Tray, Menu, nativeImage, globalShortcut, ipcMain, screen, shell, net, safeStorage } = require("electron");
const fs = require("node:fs/promises");
const path = require("node:path");
const { pathToFileURL } = require("node:url");
const { randomUUID } = require("node:crypto");
const { CompanionSession } = require("./session");
const { createRefiner, createBackendChecker, defaults, validateConfig, failureMessage } = require("./backend-client");
const { createWindowsComposer } = require("../../platforms/windows/composer");
const { REVIEW_SIZE, placeCard, trustedSender, nativeScope, securePreferences } = require("./window-policy");
const { ChatgptAccount } = require("./chatgpt-account");
const { ModelSettings, API_PROVIDERS } = require("./model-settings");
const { LoginStartup, STARTUP_ARG } = require("./login-startup");

app.setName("Word Refiner");
if (!app.requestSingleInstanceLock()) { app.quit(); }
else {
  let window, tray, trayWindow, session, config, configFile, current = { phase: "welcome" }, registered, quitting = false, saving = false, checking;
  let account, modelSettings;
  const startup = new LoginStartup({ app });
  const refiner = (value) => createRefiner(value, { getAuthorization: (options) => API_PROVIDERS.has(options.provider)
    ? modelSettings.authorization(options) : account.authorization(options) });
  const viewFile = path.join(__dirname, "renderer/index.html");
  const viewUrl = pathToFileURL(viewFile).href;
  const trayFile = path.join(__dirname, "renderer/tray.html");
  const trayUrl = pathToFileURL(trayFile).href;
  const root = path.resolve(__dirname, "../../..");

  function createWindow() {
    const result = new BrowserWindow({ ...REVIEW_SIZE, show: false, frame: false, resizable: false, transparent: true,
      maximizable: false, fullscreenable: false, alwaysOnTop: true, skipTaskbar: false,
      title: "Word Refiner", backgroundColor: "#00000000",
      webPreferences: securePreferences(path.join(__dirname, "preload.js")) });
    result.setMenu(null);
    result.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
    result.webContents.on("will-navigate", (event) => event.preventDefault());
    result.webContents.on("will-attach-webview", (event) => event.preventDefault());
    result.webContents.session.setPermissionRequestHandler((_contents, _permission, callback) => callback(false));
    result.webContents.session.setPermissionCheckHandler(() => false);
    result.webContents.on("render-process-gone", () => { session?.cancel(); checking?.abort(); account?.cancel(); });
    result.on("close", (event) => {
      if (!quitting) { event.preventDefault(); if (session?.active?.phase === "applying") return;
        session?.cancel(); checking?.abort(); account?.cancel(); result.hide(); }
    });
    return result;
  }

  function show(state) {
    if (state.phase !== "settings") { checking?.abort(); account?.cancel(); }
    current = state;
    window.webContents.send("companion:state", state);
    if (state.silent || ["suspended", "keep", "cancel", "applied"].includes(state.phase)) { window.hide(); return; }
    if (["refining", "ready", "failed"].includes(state.phase)) {
      let anchor;
      if (state.bounds && Object.values(state.bounds).every(Number.isFinite)) {
        const rect = Object.fromEntries(Object.entries(state.bounds).map(([key, value]) => [key, Math.round(value)]));
        anchor = process.platform === "win32" ? screen.screenToDipRect(null, rect) : rect;
      }
      const display = anchor ? screen.getDisplayMatching(anchor) : screen.getDisplayNearestPoint(screen.getCursorScreenPoint());
      window.setBounds(placeCard(anchor, display.workArea));
    } else if (state.phase !== "settings" && !session?.active) {
      window.setBounds(placeCard(null, screen.getDisplayNearestPoint(screen.getCursorScreenPoint()).workArea));
    }
    if (state.phase === "settings" || state.phase === "welcome" || state.phase === "setup-error") { window.show(); window.focus(); }
    else if (state.phase !== "applying") window.showInactive();
  }

  function openSettings() {
    if (session?.active?.phase === "applying") return;
    session?.cancel();
    checking?.abort();
    window.setBounds(placeCard(null, screen.getDisplayNearestPoint(screen.getCursorScreenPoint()).workArea,
      { width: 540, height: 580 }));
    show({ phase: "settings", config, startup: startup.status(), message: "" });
  }

  function openHelp() {
    if (!session.active) show({ phase: "welcome", shortcut: registered });
  }

  function openTrayMenu(anchor, nativeMenu) {
    if (trayWindow?.isVisible()) { trayWindow.close(); return; }
    if (trayWindow) return;
    const cursor = screen.getCursorScreenPoint();
    const display = screen.getDisplayNearestPoint(cursor);
    const bounds = anchor?.width && anchor?.height ? anchor : { ...cursor, width: 0, height: 0 };
    const placement = placeCard(bounds, display.workArea, { width: 230, height: 152, gap: 5 });
    const menu = new BrowserWindow({ ...placement,
      show: false, frame: false, transparent: true, alwaysOnTop: true, skipTaskbar: true, resizable: false,
      maximizable: false, fullscreenable: false, backgroundColor: "#00000000", title: "Word Refiner tray",
      webPreferences: securePreferences(path.join(__dirname, "tray-preload.js")) });
    trayWindow = menu;
    menu.setMenu(null);
    menu.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
    menu.webContents.on("will-navigate", (event) => event.preventDefault());
    menu.webContents.on("will-attach-webview", (event) => event.preventDefault());
    menu.webContents.session.setPermissionRequestHandler((_contents, _permission, callback) => callback(false));
    menu.webContents.session.setPermissionCheckHandler(() => false);
    menu.webContents.on("render-process-gone", () => menu.close());
    menu.on("blur", () => menu.close());
    menu.on("closed", () => { if (trayWindow === menu) trayWindow = undefined; });
    void menu.loadFile(trayFile).then(() => {
      if (!menu.isDestroyed()) menu.show();
    }, () => {
      if (!menu.isDestroyed()) { menu.close(); tray.popUpContextMenu(nativeMenu); }
    });
  }

  function register(shortcut) {
    try { return globalShortcut.register(shortcut, () => { if (!saving && !trayWindow?.isFocused()) void session.start(); }); }
    catch { return false; }
  }

  async function saveConfig(value) {
    if (saving) return { ok: false, message: "Settings are already being saved." };
    saving = true;
    try { return await performSaveConfig(value); }
    finally { saving = false; }
  }

  async function performSaveConfig(value) {
    if (session.active) return { ok: false, message: "Finish the current review first." };
    let next;
    try { next = validateConfig(value); }
    catch { return { ok: false, message: "Check the runtime, paths, shortcut, and WSL distribution." }; }
    const changed = next.shortcut !== registered;
    if (changed && !register(next.shortcut)) return { ok: false, message: "This shortcut is unavailable. Choose another combination." };
    const temporary = `${configFile}.${randomUUID()}.tmp`;
    try {
      await fs.writeFile(temporary, JSON.stringify(next, null, 2) + "\n", { flag: "wx", mode: 0o600 });
      await fs.rename(temporary, configFile);
    } catch {
      if (changed) globalShortcut.unregister(next.shortcut);
      return { ok: false, message: "Could not save companion settings." };
    } finally { await fs.unlink(temporary).catch(() => {}); }
    if (changed && registered) globalShortcut.unregister(registered);
    registered = next.shortcut; config = next; session.refine = refiner(config);
    show({ phase: "welcome", shortcut: registered });
    return { ok: true };
  }

  app.whenReady().then(async () => {
    const userData = app.getPath("userData");
    await fs.mkdir(userData, { recursive: true });
    account = new ChatgptAccount({ directory: userData, safeStorage,
      fetch: (...args) => net.fetch(...args), openExternal: (url) => shell.openExternal(url) });
    modelSettings = new ModelSettings({ directory: userData, safeStorage });
    configFile = path.join(userData, "companion.json");
    config = defaults(root, userData);
    let firstRun = false, invalid = false;
    try { config = validateConfig(JSON.parse(await fs.readFile(configFile, "utf8"))); }
    catch (error) { firstRun = error.code === "ENOENT"; invalid = !firstRun; }
    // The model configuration belongs to the backend, not the target assistant.
    const providerFile = path.join(userData, "provider.json");
    try { await fs.writeFile(providerFile, JSON.stringify({ provider: "openai_chatgpt", model: "gpt-6-luna",
      model_reasoning_effort: "none", timeout_seconds: 60 }, null, 2) + "\n",
      { flag: "wx", mode: 0o600 }); }
    catch (error) { if (error.code !== "EEXIST") throw error; }
    window = createWindow();
    // A WSLg window cannot authenticate as a native Windows review window.
    // Run Electron on Windows to review a Windows composer.
    const composer = process.platform === "win32" ? createWindowsComposer({ scope: "focused" }) : {
      async capture() { throw new Error("unsupported_platform"); },
    };
    session = new CompanionSession({ composer, refine: refiner(config), publish: show,
      companion: () => nativeScope(window) });
    function authorize(event) {
      if (!trustedSender(event, window, viewUrl)) throw new Error("untrusted_sender");
    }
    ipcMain.handle("companion:state", (event) => { authorize(event); return current; });
    ipcMain.handle("companion:decision", (event, value) => {
      authorize(event);
      if (!value || typeof value.id !== "string" || typeof value.action !== "string") return false;
      return session.decide(value.id, value.action, value.text);
    });
    ipcMain.handle("companion:edit", (event, value) => {
      authorize(event);
      if (!value || typeof value.id !== "string" || !session.edit(value.id, value.text)) return false;
      if (!session.active.suspended) current = session.active.view;
      return true;
    });
    ipcMain.handle("companion:dismiss", (event) => {
      authorize(event);
      if (session.active?.phase === "applying") return false;
      session.cancel(); account.cancel(); show({ phase: "cancel" }); current = { phase: "welcome", shortcut: registered }; return true;
    });
    ipcMain.handle("companion:settings", (event) => { authorize(event); openSettings(); });
    ipcMain.handle("companion:save", (event, value) => { authorize(event); return saveConfig(value); });
    ipcMain.handle("companion:startup", (event, value) => {
      authorize(event);
      if (current.phase !== "settings" || session.active || saving || !value ||
          Object.keys(value).length !== 1 || typeof value.enabled !== "boolean") {
        return { ok: false, message: "Open Settings and finish the current action first." };
      }
      const result = startup.set(value.enabled);
      current = { ...current, startup: result.startup };
      return result;
    });
    ipcMain.handle("companion:model", async (event, value) => {
      authorize(event);
      if (current.phase !== "settings" || session.active || saving || !value || !["get", "save"].includes(value.action)) {
        return { ok: false, message: "Open Settings and finish the current action first." };
      }
      const writing = value.action === "save";
      if (writing) saving = true;
      try {
        const result = writing ? await modelSettings.save(config, value.value) : await modelSettings.read(config);
        return { ok: true, model: result, message: writing ? "Model provider saved. Your prior configuration was backed up." : "" };
      } catch {
        return { ok: false, message: "Could not load or save model settings. Check Advanced settings, the API URL and model, or reopen Settings if the file changed." };
      } finally { if (writing) saving = false; }
    });
    ipcMain.handle("companion:check", async (event, value) => {
      authorize(event);
      if (current.phase !== "settings" || checking) return { ok: false, message: "Open Settings and finish the current check first." };
      let candidate;
      try { candidate = validateConfig(value); }
      catch { return { ok: false, message: "Check the runtime, paths, shortcut, and WSL distribution." }; }
      const abort = new AbortController(); checking = abort;
      try { return await createBackendChecker(candidate)(abort.signal); }
      catch { return { ok: false, message: "Backend check cancelled." }; }
      finally { if (checking === abort) checking = null; }
    });
    ipcMain.handle("companion:provider", (event) => {
      authorize(event);
      if (config.runtime === "wsl") return { ok: false, message: "Open the model settings file in the selected WSL distribution." };
      return shell.openPath(config.settings).then((error) => ({ ok: !error,
        message: error ? "Could not open the model settings file." : "" }),
      () => ({ ok: false, message: "Could not open the model settings file." }));
    });
    ipcMain.handle("companion:account", async (event, value) => {
      authorize(event);
      if (current.phase !== "settings" || session.active || !value ||
          !["status", "signin", "select", "signout", "use", "usage", "cancel"].includes(value.action)) {
        return { ok: false, message: "Open Settings and finish the current review first." };
      }
      try {
        let status, message = "";
        if (value.action === "cancel") { account.cancel(); return { ok: true }; }
        if (value.action === "status") status = await account.status();
        if (value.action === "signin") {
          status = await account.signIn(typeof value.id === "string" ? value.id : undefined);
          message = status.sharing ? "You’re using your ChatGPT plan. Save your model choice in Model provider. Manage usage in ChatGPT settings."
            : "Signed in, but ChatGPT plan usage was not enabled. Continue with ChatGPT and allow plan usage.";
        }
        if (value.action === "select") status = await account.select(value.id);
        if (value.action === "signout") {
          status = await account.signOut();
          message = status.revoked ? "Signed out. The saved connection can be used again."
            : "Signed out locally. Remote revocation was not confirmed; disconnect Word Refiner in ChatGPT settings.";
        }
        if (value.action === "usage") { await shell.openExternal("https://chatgpt.com/#settings/Usage"); return { ok: true }; }
        if (value.action === "use") {
          if (config.runtime !== "native") return { ok: false,
            message: "For WSL, set provider to openai_chatgpt in the selected model settings file, then save Settings." };
          await account.authorization({ model: "gpt-6-luna" }); // Model discovery only; no inference.
          const previous = await fs.readFile(config.settings);
          const settings = JSON.parse(previous.toString("utf8"));
          if (!settings || typeof settings !== "object" || Array.isArray(settings)) throw new Error();
          const updated = { ...settings, provider: "openai_chatgpt", model: "gpt-6-luna", model_reasoning_effort: "none" };
          delete updated.codex_path;
          const temporary = `${config.settings}.${randomUUID()}.tmp`;
          try {
            await fs.writeFile(`${config.settings}.before-chatgpt.${randomUUID()}.json`, previous, { flag: "wx", mode: 0o600 });
            await fs.writeFile(temporary, JSON.stringify(updated, null, 2) + "\n", { flag: "wx", mode: 0o600 });
            if (!(await fs.readFile(config.settings)).equals(previous)) throw new Error();
            await fs.rename(temporary, config.settings);
          } finally { await fs.unlink(temporary).catch(() => {}); }
          status = await account.status();
          message = "Refinement now uses your ChatGPT plan directly: GPT-6 Luna, reasoning none. Your prior model settings were backed up.";
        }
        return { ok: true, account: status, message };
      } catch (error) {
        return { ok: false, message: ["model_access_denied", "model_rate_limited"].includes(error.message)
          ? failureMessage(error.message)
          : "Could not complete this ChatGPT action. Check your connection, account permissions, and OS credential storage, then try again." };
      }
    });
    await window.loadFile(viewFile);
    tray = new Tray(nativeImage.createFromPath(path.join(__dirname, "assets/tray.png")));
    tray.setToolTip("Word Refiner");
    const trayMenu = Menu.buildFromTemplate([
      { label: "Settings…", click: openSettings },
      { label: "How to refine", click: openHelp },
      { type: "separator" }, { label: "Quit", click: () => app.quit() },
    ]);
    if (process.platform === "win32") {
      tray.on("right-click", (_event, bounds) => openTrayMenu(bounds, trayMenu));
      ipcMain.handle("companion:tray-action", (event, action) => {
        if (!trustedSender(event, trayWindow, trayUrl)) throw new Error("untrusted_sender");
        if (!["settings", "help", "quit", "dismiss"].includes(action)) return false;
        trayWindow.close();
        if (action === "settings") openSettings();
        if (action === "help") openHelp();
        if (action === "quit") app.quit();
        return true;
      });
    } else tray.setContextMenu(trayMenu);
    tray.on("click", () => {
      if (session.active) {
        const job = session.active;
        if (job.snapshot && job.phase !== "applying") void session.check(job).then((ok) => {
          if (ok && session.active === job) { window.show(); window.focus(); }
        });
      } else openSettings();
    });
    if (register(config.shortcut)) registered = config.shortcut;
    if (invalid || !registered) show({ phase: "setup-error", message: invalid
      ? "Companion settings could not be loaded. Review them in Settings."
      : "The refinement shortcut is already in use or unavailable. Choose another in Settings." });
    else if (firstRun) openSettings();
  }).catch(() => { app.exit(1); });

  app.on("second-instance", (_event, commandLine) => { if (window && !commandLine?.includes(STARTUP_ARG)) openSettings(); });
  app.on("window-all-closed", () => {});
  app.on("activate", () => { if (window) openSettings(); });
  app.on("before-quit", (event) => {
    account?.cancel();
    if (session?.active?.phase === "applying") { event.preventDefault(); return; }
    quitting = true; session?.cancel();
    checking?.abort();
  });
  app.on("will-quit", () => { globalShortcut.unregisterAll(); tray?.destroy(); });
}
