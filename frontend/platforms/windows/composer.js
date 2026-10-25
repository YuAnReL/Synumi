"use strict";

const path = require("node:path");
const { execFile } = require("node:child_process");
const { promisify } = require("node:util");
const { runJsonProcess } = require("../../shared/json-process");
const execute = promisify(execFile);

function createWindowsComposer({ run = runJsonProcess, platform = process.platform, env = process.env, toWindowsPath, scope = "codex" } = {}) {
  if (!["codex", "focused"].includes(scope)) throw new Error("invalid_input_scope");
  async function request(input, signal) {
    const wsl = platform === "linux" && Boolean(env.WSL_INTEROP || env.WSL_DISTRO_NAME);
    if (platform !== "win32" && !wsl) throw new Error("unsupported_platform");
    const source = path.join(__dirname, scope === "focused" ? "focused-input.ps1" : "composer.ps1");
    const filename = wsl ? await (toWindowsPath || (async (value) => {
      const result = await execute("wslpath", ["-w", value], { timeout: 3000, maxBuffer: 4096 });
      return result.stdout.trim();
    }))(source) : source;
    let response;
    try {
      response = await run("powershell.exe", ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", filename], input,
        { signal, timeout: 15000 });
    } catch (cause) {
      if (!["process_timeout", "process_unavailable", "invalid_process_output"].includes(cause.message)) throw cause;
      const error = new Error(input.operation === "apply" ? "application_unknown" : "composer_unavailable");
      error.reason = cause.message === "process_timeout" ? "accessibility_timeout" : "accessibility_unavailable";
      throw error;
    }
    if (response.status !== "ok") {
      const error = new Error(["stale_draft", "application_unknown"].includes(response.error)
        ? response.error : "composer_unavailable");
      if (["window_changed", "foreground_changed", "companion_changed", "destination_changed", "text_changed",
        "context_changed", "accessibility_unavailable", "focus_denied", "composer_not_found", "unsupported_context",
        "unsupported_composer", "input_not_focused", "vscode_not_foreground", "empty_draft", "draft_too_large",
        "bounds_unavailable", "write_failed", "readback_failed", "protected_input", "read_only_input",
        "unsupported_input", "incomplete_input", "context_too_large", "own_window"].includes(response.reason)) error.reason = response.reason;
      throw error;
    }
    return response;
  }
  return {
    capture: (windowFilter, signal, companion) => request({ operation: "capture", window_filter: windowFilter,
      ...(scope === "focused" && companion ? { companion } : {}) }, signal),
    waitForForeground: async (snapshot, previous, signal, companion) => {
      // Foreground observation needs window identity only, never draft text.
      const response = await request({ operation: "wait_foreground", previous, companion,
        snapshot: { process_id: snapshot.process_id, window_handle: snapshot.window_handle,
          ...(snapshot.profile === "focused_input" ? { profile: snapshot.profile, process_started: snapshot.process_started } : {}) } }, signal);
      if (!["target", "companion", "away"].includes(response.foreground)) throw new Error("composer_unavailable");
      return response.foreground;
    },
    verify: (snapshot, signal, companion) => request({ operation: "verify", snapshot, companion }, signal),
    apply: (snapshot, text, signal, companion) => request({ operation: "apply", snapshot, text, companion }, signal),
  };
}

module.exports = { createWindowsComposer };
