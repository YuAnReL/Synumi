"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const { createRefiner, createBackendChecker, workerCommand, validateConfig } = require("../backend-client");
const { placeCard, trustedSender, securePreferences, nativeScope } = require("../window-policy");
const { createWindowsComposer } = require("../../../platforms/windows/composer");

const config = { shortcut: "Control+Alt+R", runtime: "wsl", python: "python3", root: "/tmp/backend",
  settings: "/tmp/settings.json", distribution: "Ubuntu" };

function fakeBackend(refinement, calls = []) {
  return async (...args) => {
    calls.push(args);
    if (args[1].includes("-c")) return { python_version: [3, 12, 1] };
    if (args[1].includes("--check")) return { status: "ready", provider: "openai_compatible",
      model: "synthetic-model", base_url: "https://example.invalid/v1", credential_id: "" };
    return { refinement };
  };
}

const useEnvironmentKey = async () => undefined;

test("native and WSL transports keep prompts out of commands and reject mismatched model output", async () => {
  validateConfig(config, "win32");
  assert.deepEqual(workerCommand(config, "win32"), { executable: "wsl.exe", args: ["--distribution", "Ubuntu",
    "--cd", "/tmp/backend", "--exec", "python3", "-m", "backend.api.refine_draft", "--settings", "/tmp/settings.json"] });
  const calls = [];
  const refine = createRefiner(config, { platform: "win32", getAuthorization: useEnvironmentKey, run: fakeBackend({ status: "success",
    original_text: "private sample", refined_text: "Edited sample" }, calls) });
  assert.deepEqual(await refine("private sample"), { status: "success", refined_text: "Edited sample" });
  const call = calls.at(-1);
  assert.equal(calls.length, 3);
  assert.equal(calls.slice(0, 2).some((value) => JSON.stringify(value[2]).includes("private sample")), false);
  assert.equal(call[1].some((value) => value.includes("private sample")), false);
  assert.deepEqual(call[2], { text: "private sample" });
  await assert.rejects(createRefiner(config, { platform: "win32", getAuthorization: useEnvironmentKey, run: fakeBackend({
    status: "success", original_text: "another draft", refined_text: "sample" }) })("private sample"), /invalid_refinement/);
  assert.throws(() => validateConfig({ ...config, root: "relative" }, "win32"));
  assert.throws(() => validateConfig(config, "darwin"));
  assert.throws(() => validateConfig({ ...config, arbitraryCommand: "sample" }, "win32"));
});

test("missing Python, Store aliases, and unsupported versions fail before sending any draft", async () => {
  for (const runtime of ["native", "wsl"]) {
    let calls = 0;
    const result = await createRefiner({ ...config, runtime }, { platform: "win32", run: async (_exe, args, input) => {
      calls++; assert.deepEqual(input, {}); assert.equal(args.includes("backend.api.refine_draft"), false);
      throw new Error("private process log or Store alias output");
    } })("Private draft");
    assert.deepEqual(result, { status: "error", reason: runtime === "wsl" ? "wsl_python_unavailable" : "python_unavailable" });
    assert.equal(calls, 1);
  }
  const result = await createBackendChecker(config, { platform: "win32", run: async () => ({ python_version: [3, 9, 9] }) })();
  assert.equal(result.reason, "python_unsupported");
});

test("backend checks use no prompt and keep unknown diagnostics out of safe setup and model failures", async () => {
  for (const reason of ["model_settings_missing", "private diagnostic"]) {
    const calls = [];
    const check = createBackendChecker(config, { platform: "win32", run: async (...args) => {
      calls.push(args); return args[1].includes("-c") ? { python_version: [3, 12, 0] }
        : { status: "error", reason, diagnostic: "secret model output" };
    } });
    const result = await check();
    assert.equal(result.reason, reason.startsWith("private") ? "backend_unavailable" : reason);
    assert.equal(JSON.stringify(result).includes("secret"), false);
    assert.equal(JSON.stringify(result).includes("private"), false);
    assert.ok(calls.every((call) => Object.keys(call[2]).length === 0));
    assert.equal(calls.at(-1)[1].includes("--check"), true);
  }
  const failed = await createRefiner(config, { platform: "win32", getAuthorization: useEnvironmentKey, run: fakeBackend({ status: "error",
    original_text: "draft", reason: "private diagnostic", error: "secret model output" }) })("draft");
  assert.deepEqual(failed, { status: "error", reason: "model_request_failed" });
});

test("retired providers and legacy worker replies stop before authentication or draft transport", async () => {
  for (const reply of [{ status: "ready" }, { status: "ready", provider: "codex" },
    { status: "error", reason: "model_provider_removed" }]) {
    const calls = [];
    const refine = createRefiner(config, { platform: "win32", getAuthorization: async () => assert.fail("No authorization"),
      run: async (_exe, args, input) => {
        calls.push(input);
        return args.includes("-c") ? { python_version: [3, 12, 0] } : reply;
      } });
    assert.deepEqual(await refine("Private draft"), { status: "error", reason: "model_provider_removed" });
    assert.deepEqual(calls, [{}, {}]);
  }
});

test("cancelling a backend preflight cannot progress to a draft request", async () => {
  const abort = new AbortController(); let calls = 0;
  const check = createRefiner(config, { platform: "win32", run: async () => {
    calls++; abort.abort(); throw new Error("process failed");
  } });
  await assert.rejects(check("private draft", abort.signal), /cancelled/);
  assert.equal(calls, 1);
});

test("ChatGPT plan tokens travel only in the private editing worker input, and auth failure sends no draft", async () => {
  const calls = [];
  const run = async (...args) => {
    calls.push(args);
    if (args[1].includes("-c")) return { python_version: [3, 12, 0] };
    if (args[1].includes("--check")) return { status: "ready", provider: "openai_chatgpt", model: "gpt-6-luna" };
    return { refinement: { status: "success", original_text: "draft", refined_text: "Draft" } };
  };
  const refine = createRefiner(config, { platform: "win32", run, getAuthorization: async (options) => {
    assert.equal(options.model, "gpt-6-luna"); return { access_token: "synthetic-private-token" };
  } });
  assert.deepEqual(await refine("draft"), { status: "success", refined_text: "Draft" });
  assert.deepEqual(calls.at(-1)[2], { text: "draft", authorization: { access_token: "synthetic-private-token" } });
  assert.equal(JSON.stringify(calls.map((call) => call[1])).includes("synthetic-private-token"), false);
  assert.equal(JSON.stringify(calls.slice(0, 2)).includes("synthetic-private-token"), false);
  calls.length = 0;
  assert.deepEqual(await createRefiner(config, { platform: "win32", run })("draft"),
    { status: "error", reason: "model_auth_required" });
  assert.equal(calls.length, 2);
  calls.length = 0;
  const abort = new AbortController();
  const cancelled = createRefiner(config, { platform: "win32", run, getAuthorization: async () => {
    abort.abort(); return { access_token: "synthetic-private-token" };
  } });
  await assert.rejects(cancelled("draft", abort.signal), /cancelled/);
  assert.equal(calls.length, 2);
});

test("IPC trusts only this window's local main frame, and preload does not expose Node", () => {
  const frame = { url: "file:///app/index.html" }, contents = { mainFrame: frame };
  const window = { isDestroyed: () => false, webContents: contents };
  assert.equal(trustedSender({ sender: contents, senderFrame: frame }, window, frame.url), true);
  assert.equal(trustedSender({ sender: {}, senderFrame: frame }, window, frame.url), false);
  assert.equal(trustedSender({ sender: contents, senderFrame: { url: frame.url } }, window, frame.url), false);
  assert.equal(trustedSender({ sender: contents, senderFrame: frame }, window, "https://example.com"), false);
  assert.equal(securePreferences("preload.js").nodeIntegration, false);
  assert.equal(securePreferences("preload.js").sandbox, true);
  assert.equal(securePreferences("preload.js").contextIsolation, true);
});

test("card anchors above input and stays inside a scaled display work area, including negative coordinates", () => {
  assert.deepEqual(placeCard({ x: 900, y: 700, width: 500, height: 100 }, { x: 0, y: 0, width: 1600, height: 1000 }),
    { x: 920, y: 358, width: 480, height: 330 });
  const area = { x: -1280, y: -100, width: 1280, height: 720 };
  const bounds = placeCard({ x: -1250, y: -80, width: 400, height: 80 }, area);
  assert.ok(bounds.x >= area.x && bounds.y >= area.y);
  assert.ok(bounds.x + bounds.width <= area.x + area.width && bounds.y + bounds.height <= area.y + area.height);
  assert.equal(bounds.y, 12);
  assert.equal(placeCard(null, { x: 0, y: 0, width: 320, height: 240 }).width, 320);
});

test("only the main process supplies the native companion window identity, through private stdin", async () => {
  const handle = Buffer.alloc(8); handle.writeBigUInt64LE(987654321n);
  const scope = nativeScope({ isDestroyed: () => false, getNativeWindowHandle: () => handle }, "win32", 789);
  assert.deepEqual(scope, { process_id: 789, window_handle: "987654321" });
  let input;
  const composer = createWindowsComposer({ platform: "win32", run: async (_exe, _args, value) => {
    input = value; return { status: "ok", applied: true, submitted: false };
  } });
  await composer.apply({ text: "sample" }, "refined", undefined, scope);
  assert.deepEqual(input.companion, scope);
  assert.equal(input.operation, "apply");
  assert.equal(nativeScope(null, "linux"), undefined);
});

test("connector propagates only safe, known mismatch reasons", async () => {
  for (const reason of ["context_changed", "foreground_changed", "private diagnostic containing draft text"]) {
    const composer = createWindowsComposer({ platform: "win32", run: async () => ({ status: "error", error: "stale_draft", reason }) });
    await assert.rejects(composer.verify({}), (error) => error.message === "stale_draft" &&
      error.reason === (reason.startsWith("private") ? undefined : reason));
  }
});

test("connector preserves safe capture reasons and hides native process errors", async () => {
  for (const reason of ["vscode_not_foreground", "input_not_focused", "composer_not_found", "unsupported_context",
    "unsupported_composer", "accessibility_unavailable", "empty_draft", "draft_too_large", "bounds_unavailable",
    "protected_input", "read_only_input", "unsupported_input", "incomplete_input", "context_too_large", "own_window"]) {
    const composer = createWindowsComposer({ platform: "win32", run: async () => ({ status: "error", reason }) });
    await assert.rejects(composer.capture(), (error) => error.message === "composer_unavailable" && error.reason === reason);
  }
  for (const message of ["process_timeout", "process_unavailable", "invalid_process_output"]) {
    const composer = createWindowsComposer({ platform: "win32", run: async () => { throw new Error(message); } });
    await assert.rejects(composer.capture(), (error) => error.message === "composer_unavailable" &&
      error.reason === (message === "process_timeout" ? "accessibility_timeout" : "accessibility_unavailable"));
    await assert.rejects(composer.apply({}, "synthetic revision"), (error) => error.message === "application_unknown");
  }
});

test("focused input scope is opt-in and its foreground observer carries process identity without draft content", async () => {
  const calls = [];
  const composer = createWindowsComposer({ platform: "win32", scope: "focused", run: async (_exe, args, value) => {
    calls.push({ args, value }); return { status: "ok", foreground: "target" };
  } });
  const companion = { process_id: 2, window_handle: "456" };
  await composer.capture(undefined, undefined, companion);
  assert.ok(calls[0].args.at(-1).endsWith("focused-input.ps1"));
  assert.deepEqual(calls[0].value.companion, companion);
  await composer.waitForForeground({ profile: "focused_input", process_id: 1, window_handle: "123",
    process_started: "789", text: "private draft", input_path: ["private path"], context_hash: "private context" }, "target", undefined, companion);
  assert.deepEqual(calls[1].value.snapshot, { profile: "focused_input", process_id: 1, window_handle: "123", process_started: "789" });
  assert.equal(JSON.stringify(calls).includes("private"), false);
  const legacy = createWindowsComposer({ platform: "win32", run: async (_exe, args) => {
    assert.ok(args.at(-1).endsWith("composer.ps1")); return { status: "ok" };
  } });
  await legacy.capture();
  assert.throws(() => createWindowsComposer({ scope: "unknown" }), /invalid_input_scope/);
});

test("foreground waits carry only bound window identity and accept only known visibility states", async () => {
  const snapshot = { text: "private draft", input_id: "input", context_hash: "private context", process_id: 1, window_handle: "123" };
  const scope = { process_id: 2, window_handle: "456" };
  let input;
  for (const foreground of ["target", "companion", "away", "private native diagnostic"]) {
    const composer = createWindowsComposer({ platform: "win32", run: async (_exe, _args, value) => {
      input = value; return { status: "ok", foreground };
    } });
    if (foreground.startsWith("private")) await assert.rejects(composer.waitForForeground(snapshot, "target", undefined, scope), /composer_unavailable/);
    else assert.equal(await composer.waitForForeground(snapshot, "target", undefined, scope), foreground);
    assert.deepEqual(input, { operation: "wait_foreground", previous: "target", companion: scope,
      snapshot: { process_id: 1, window_handle: "123" } });
    assert.equal(JSON.stringify(input).includes("private"), false);
  }
});
