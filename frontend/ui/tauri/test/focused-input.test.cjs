"use strict";

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const path = require("node:path");
const { test } = require("node:test");

test("snapshots from a retired input connector cannot verify or write a draft", {
  skip: process.platform !== "win32",
}, () => {
  const powershell = path.join(process.env.SystemRoot, "System32/WindowsPowerShell/v1.0/powershell.exe");
  const connector = path.join(__dirname, "../../../platforms/windows/focused-input.ps1");
  for (const operation of ["verify", "apply"]) {
    const result = spawnSync(powershell, ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", connector], {
      input: JSON.stringify({
        operation,
        snapshot: { context_version: 2, window_handle: "0", process_id: 0, document_id: "synthetic" },
        text: "Synthetic replacement.",
      }),
      encoding: "utf8",
      windowsHide: true,
      timeout: 10000,
    });
    assert.ifError(result.error);
    assert.equal(result.status, 1, result.stderr);
    assert.deepEqual(JSON.parse(result.stdout), {
      status: "error", error: "stale_draft", reason: "destination_changed", submitted: false,
    });
  }
});
