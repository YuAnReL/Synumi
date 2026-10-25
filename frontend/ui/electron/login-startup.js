"use strict";

const path = require("node:path");
const STARTUP_ARG = "--startup";
const NAME = "Word Refiner";

class LoginStartup {
  constructor({ app, platform = process.platform, executable = process.execPath }) {
    Object.assign(this, { app, platform, executable });
  }

  status() {
    if (this.platform !== "win32" || !this.app.isPackaged) return { available: false, enabled: false,
      message: this.platform !== "win32" ? "Automatic startup is available in the Windows app."
        : "Automatic startup is available in the packaged app." };
    try {
      const settings = this.app.getLoginItemSettings({ path: this.executable, args: [STARTUP_ARG] });
      const item = settings.launchItems.find((item) => item.name === NAME && item.scope === "user" &&
        path.win32.normalize(item.path).toLowerCase() === path.win32.normalize(this.executable).toLowerCase() &&
        item.args.length === 1 && item.args[0] === STARTUP_ARG);
      const enabled = settings.openAtLogin && item?.enabled === true;
      return { available: true, enabled: Boolean(enabled), registered: Boolean(item),
        message: item && !enabled ? "Disabled in Windows Startup apps. Turn this on to enable it again." : "" };
    } catch {
      return { available: false, enabled: false, message: "Could not read Windows startup settings. Reopen Settings to try again." };
    }
  }

  set(enabled) {
    const before = this.status();
    if (typeof enabled !== "boolean" || !before.available) return { ok: false, startup: before,
      message: before.message || "Choose whether to start at sign-in." };
    try {
      this.app.setLoginItemSettings({ openAtLogin: enabled, enabled, name: NAME,
        path: this.executable, args: [STARTUP_ARG] });
    } catch {
      return { ok: false, startup: this.status(), message: "Could not change Windows startup settings. Try again." };
    }
    const startup = this.status();
    if (!startup.available || startup.enabled !== enabled || !enabled && startup.registered) {
      return { ok: false, startup, message: "Windows did not confirm the change. Check Startup apps in Windows Settings." };
    }
    return { ok: true, startup, message: enabled ? "Word Refiner will start in the tray when you sign in."
      : "Automatic startup is off." };
  }
}

module.exports = { LoginStartup, STARTUP_ARG };
