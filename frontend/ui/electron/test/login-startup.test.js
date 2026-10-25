"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const { LoginStartup, STARTUP_ARG } = require("../login-startup");

function fixture() {
  const executable = "C:\\Synthetic App\\Word Refiner.exe", writes = [];
  const system = { items: [], failRead: false, failWrite: false, ignoreWrite: false };
  const app = { isPackaged: true,
    getLoginItemSettings(options) {
      assert.deepEqual(options, { path: executable, args: [STARTUP_ARG] });
      if (system.failRead) throw new Error("private registry details");
      return { openAtLogin: system.items.length > 0, executableWillLaunchAtLogin: system.items.some((item) => item.enabled),
        launchItems: system.items };
    },
    setLoginItemSettings(value) {
      writes.push(value);
      if (system.failWrite) throw new Error("private registry details");
      if (system.ignoreWrite) return;
      system.items = value.openAtLogin ? [{ name: value.name, path: value.path, args: value.args, scope: "user", enabled: value.enabled }] : [];
    },
  };
  return { app, system, writes, executable, startup: new LoginStartup({ app, executable, platform: "win32" }) };
}

test("startup is read without mutations and explicit changes affect only this packaged Windows executable", () => {
  const { startup, system, writes, executable, app } = fixture();
  assert.equal(startup.status().enabled, false);
  assert.equal(writes.length, 0, "Opening Settings must not enable startup.");
  const enabled = startup.set(true);
  assert.equal(enabled.ok, true); assert.equal(enabled.startup.enabled, true);
  assert.deepEqual(writes[0], { openAtLogin: true, enabled: true, name: "Word Refiner", path: executable, args: [STARTUP_ARG] });
  assert.equal(new LoginStartup({ app, executable, platform: "win32" }).status().enabled, true);
  system.items[0].enabled = false; // Task Manager changed the system state outside this app.
  assert.equal(startup.status().enabled, false);
  assert.match(startup.status().message, /Disabled in Windows/);
  assert.equal(startup.set(true).startup.enabled, true);
  assert.equal(startup.set(false).ok, true);
  assert.equal(startup.status().registered, false);
  assert.equal(writes.at(-1).openAtLogin, false);
});

test("another registration for the same executable cannot make the owned startup option appear enabled", () => {
  const { startup, system, executable, writes } = fixture();
  const own = { name: "Word Refiner", path: executable, args: [STARTUP_ARG], scope: "user", enabled: true };
  for (const item of [{ ...own, name: "Another app" }, { ...own, scope: "machine" },
    { ...own, args: ["--other"] }, { ...own, path: "C:\\Other\\Word Refiner.exe" }]) {
    system.items = [item];
    assert.equal(startup.status().enabled, false);
    assert.equal(startup.status().registered, false);
  }
  system.items = [{ ...own, path: executable.toUpperCase() }];
  assert.equal(startup.status().enabled, true);
  assert.equal(writes.length, 0);
});

test("development, other platforms, and malformed choices cannot create a startup entry", () => {
  const { app, startup, executable, writes } = fixture();
  assert.equal(startup.set("true").ok, false);
  for (const platform of ["linux", "darwin"]) {
    const unsupported = new LoginStartup({ app, platform, executable });
    assert.equal(unsupported.status().available, false);
    assert.equal(unsupported.set(true).ok, false);
  }
  app.isPackaged = false;
  assert.equal(startup.status().available, false);
  assert.equal(startup.set(true).ok, false);
  assert.equal(writes.length, 0);
});

test("OS errors and unconfirmed writes are reported without false success or private diagnostics", () => {
  const { startup, system, writes } = fixture();
  system.failRead = true;
  assert.equal(startup.status().available, false);
  assert.equal(startup.set(true).ok, false);
  assert.equal(writes.length, 0);
  system.failRead = false; system.failWrite = true;
  const failure = startup.set(true);
  assert.equal(failure.ok, false); assert.equal(failure.startup.enabled, false);
  assert.equal(JSON.stringify(failure).includes("private registry"), false);
  system.failWrite = false; system.ignoreWrite = true;
  assert.equal(startup.set(true).ok, false);
  system.ignoreWrite = false;
  startup.set(true);
  system.items[0].enabled = false; system.ignoreWrite = true;
  assert.equal(startup.set(false).ok, false, "Disabling must remove the owned entry, even when Windows already blocked it.");
});
