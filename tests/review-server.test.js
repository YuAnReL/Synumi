"use strict";

const assert = require("node:assert/strict");
const { spawn, execFile } = require("node:child_process");
const fs = require("node:fs/promises");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const { promisify } = require("node:util");
const { test } = require("node:test");
const { startReviewServer } = require("../backend/api/review-server");

const execute = promisify(execFile);
const projectRoot = path.resolve(__dirname, "..");
const script = path.join(projectRoot, "frontend/adapters/codex/word_refiner.py");
const python = process.env.WORD_REFINER_TEST_PYTHON || "python3";
function deferred() {
  let resolve;
  const promise = new Promise((done) => { resolve = done; });
  return { promise, resolve };
}

async function fixture(t, display) {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), "word-refiner-review-"));
  const settings = path.join(root, "settings.json");
  await fs.writeFile(settings, JSON.stringify({ interaction_mode: "submit" }));
  const broker = await startReviewServer({ workspaceRoot: root, showReview: display });
  t.after(async () => {
    await broker.close();
    await fs.rm(root, { recursive: true, force: true });
  });
  return { root, broker, settings, database: path.join(root, "data/messages.sqlite3") };
}

function runHook(t, f, turn = "first", timeout = 3, extra = []) {
  const payload = {
    hook_event_name: "UserPromptSubmit", session_id: "test-session", turn_id: turn,
    cwd: f.root, prompt: "  Can you checks this? 中文 😀\n```py\nprint('hi')\n```\n",
  };
  const child = spawn(python, [script, "capture", "--review", "--db", f.database, "--settings", f.settings, "--review-timeout", String(timeout), ...extra],
    { env: { ...process.env, WORD_REFINER_TEST_MODEL_KEY: "synthetic-key" } });
  t.after(() => { if (child.exitCode === null) child.kill(); });
  let stdout = "";
  let stderr = "";
  child.stdout.setEncoding("utf8").on("data", (text) => { stdout += text; });
  child.stderr.setEncoding("utf8").on("data", (text) => { stderr += text; });
  const completed = new Promise((resolve, reject) => {
    child.on("error", reject);
    child.on("close", (code) => resolve({ code, stdout, stderr }));
  });
  child.stdin.end(JSON.stringify(payload));
  return { child, payload, completed };
}

async function messages(f) {
  const { stdout } = await execute(python, [script, "messages", "--db", f.database]);
  return stdout.trim().split("\n").map(JSON.parse);
}

function post(broker, payload, token = broker.token) {
  return new Promise((resolve, reject) => {
    const request = http.request({ host: "127.0.0.1", port: broker.port, path: "/review", method: "POST", headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" } }, (response) => {
      let body = "";
      response.setEncoding("utf8").on("data", (chunk) => { body += chunk; });
      response.on("end", () => resolve({ status: response.statusCode, body }));
    });
    request.on("error", reject);
    request.end(JSON.stringify(payload));
  });
}

for (const action of ["send", "cancel", "dismiss"]) {
  test(`real Python hook waits for an explicit review decision, then handles ${action}`, { timeout: 10000 }, async (t) => {
    const opened = deferred();
    const selected = deferred();
    const f = await fixture(t, async (payload) => {
      opened.resolve(payload);
      await selected.promise;
      return action === "dismiss" ? undefined : action;
    });
    const hook = runHook(t, f);
    const request = await opened.promise;
    assert.equal(request.prompt, hook.payload.prompt);
    assert.equal(hook.child.exitCode, null, "Hook must still be waiting for the user");
    const [pending] = await messages(f);
    assert.equal(pending.review_decision, "pending");
    selected.resolve();
    const result = await hook.completed;
    assert.equal(result.code, 0, result.stderr);
    assert.equal(result.stderr, "");
    if (action === "send") assert.equal(result.stdout, "");
    else assert.equal(JSON.parse(result.stdout).decision, "block");
    const [stored] = await messages(f);
    assert.equal(stored.prompt, hook.payload.prompt);
    assert.equal(stored.review_decision, action === "send" ? "approved" : "cancelled");
    assert.ok(stored.reviewed_at);
  });
}

test("approval for one message does not release the next message", { timeout: 10000 }, async (t) => {
  const secondOpened = deferred();
  const secondChoice = deferred();
  const requests = [];
  const f = await fixture(t, async (payload) => {
    requests.push(payload.request_id);
    if (requests.length === 1) return "send";
    secondOpened.resolve();
    return secondChoice.promise;
  });
  assert.equal((await runHook(t, f).completed).stdout, "");
  const second = runHook(t, f, "second");
  await secondOpened.promise;
  assert.equal(second.child.exitCode, null);
  assert.notEqual(requests[0], requests[1]);
  secondChoice.resolve("cancel");
  assert.equal(JSON.parse((await second.completed).stdout).decision, "block");
  assert.deepEqual((await messages(f)).map((row) => row.review_decision), ["approved", "cancelled"]);
});

test("expired review blocks even if Send is chosen later", { timeout: 10000 }, async (t) => {
  const opened = deferred();
  const choice = deferred();
  const f = await fixture(t, () => { opened.resolve(); return choice.promise; });
  const hook = runHook(t, f, "expires", 1);
  await opened.promise;
  const result = await hook.completed;
  assert.equal(JSON.parse(result.stdout).decision, "block");
  choice.resolve("send");
  assert.equal((await messages(f))[0].review_decision, "cancelled");
});

test("expired review aborts its callback and the next message needs a fresh decision", { timeout: 10000 }, async (t) => {
  const opened = deferred();
  let firstSignal, shown = 0;
  const f = await fixture(t, (_payload, signal) => {
    shown++;
    if (shown > 1) return "send";
    firstSignal = signal; opened.resolve();
    return new Promise(() => {});
  });
  const expired = runHook(t, f, "expires-callback", 1);
  await opened.promise;
  assert.equal(JSON.parse((await expired.completed).stdout).decision, "block");
  assert.equal(firstSignal.aborted, true);
  const next = await runHook(t, f, "next-after-expiry").completed;
  assert.equal(next.stdout, "");
  assert.equal(shown, 2);
  assert.deepEqual((await messages(f)).map((row) => row.review_decision), ["cancelled", "approved"]);
});

test("closing the service aborts its review callback and cancels its draft", { timeout: 10000 }, async (t) => {
  const opened = deferred();
  const f = await fixture(t, (_payload, signal) => { opened.resolve(signal); return new Promise(() => {}); });
  const hook = runHook(t, f, "shutdown-callback");
  const signal = await opened.promise;
  await f.broker.close();
  assert.equal(signal.aborted, true);
  assert.equal(JSON.parse((await hook.completed).stdout).decision, "block");
});

test("disconnecting a review request aborts its callback and releases the queue", { timeout: 10000 }, async (t) => {
  const opened = deferred();
  const closed = deferred();
  let first = true;
  const f = await fixture(t, (_payload, signal) => {
    if (!first) return "send";
    first = false;
    signal.addEventListener("abort", () => closed.resolve(), { once: true });
    opened.resolve(signal);
    return new Promise(() => {});
  });
  const payload = { request_id: "disconnected", session_id: "session", turn_id: "turn", cwd: f.root, prompt: "text", timeout_seconds: 3 };
  const request = http.request({ host: "127.0.0.1", port: f.broker.port, path: "/review", method: "POST", headers: { Authorization: `Bearer ${f.broker.token}`, "Content-Type": "application/json" } });
  request.on("error", () => {});
  t.after(() => request.destroy());
  request.end(JSON.stringify(payload));
  const signal = await opened.promise;
  request.destroy();
  await closed.promise;
  assert.equal(signal.aborted, true);
  assert.equal(JSON.parse((await post(f.broker, { ...payload, request_id: "next-request" })).body).decision, "send");
});

test("blank refinements cannot be approved by the review service", async (t) => {
  const f = await fixture(t, () => "replace");
  const payload = { request_id: "empty-refinement", session_id: "session", turn_id: "turn", cwd: f.root, prompt: "Original message.", timeout_seconds: 3, delivery_mode: "direct", refinement: { status: "success", refined_text: " " } };
  assert.equal(JSON.parse((await post(f.broker, payload)).body).decision, "cancel");
});

test("review callback failure blocks instead of approving", { timeout: 10000 }, async (t) => {
  const f = await fixture(t, () => { throw new Error("review unavailable"); });
  const result = await runHook(t, f).completed;
  assert.equal(JSON.parse(result.stdout).decision, "block");
});

test("unauthenticated and different-workspace requests cannot show a review", { timeout: 10000 }, async (t) => {
  let shown = 0;
  const f = await fixture(t, () => { shown++; return "send"; });
  const payload = { request_id: "request", session_id: "session", turn_id: "turn", cwd: f.root, prompt: "text", timeout_seconds: 3 };
  assert.equal((await post(f.broker, payload, "wrong-token")).status, 401);
  assert.equal((await post(f.broker, { ...payload, cwd: path.dirname(f.root) })).status, 400);
  assert.equal((await post(f.broker, { ...payload, timeout_seconds: 301 })).status, 400);
  assert.equal(shown, 0);
});

test("shutdown blocks a pending message and removes its endpoint", { timeout: 10000 }, async (t) => {
  const opened = deferred();
  const f = await fixture(t, () => { opened.resolve(); return new Promise(() => {}); });
  const hook = runHook(t, f);
  await opened.promise;
  await f.broker.close();
  const result = await hook.completed;
  assert.equal(JSON.parse(result.stdout).decision, "block");
  await assert.rejects(fs.access(f.broker.endpointFile), { code: "ENOENT" });
});

async function fakeModel(t, f, fails = false) {
  const server = http.createServer(async (request, response) => {
    let body = "";
    for await (const chunk of request.setEncoding("utf8")) body += chunk;
    response.setHeader("Content-Type", "application/json");
    if (fails) {
      response.writeHead(500).end(JSON.stringify({ error: "private model error" }));
      return;
    }
    const { draft } = JSON.parse(JSON.parse(body).messages[1].content);
    response.end(JSON.stringify({ choices: [{ finish_reason: "stop", message: { role: "assistant",
      content: JSON.stringify({ refined_text: draft.replace("checks", "check") }) } }] }));
  });
  await new Promise((resolve, reject) => server.once("error", reject).listen(0, "127.0.0.1", resolve));
  t.after(() => new Promise((resolve) => server.close(resolve)));
  const settings = path.join(f.root, "model-settings.json");
  await fs.writeFile(settings, JSON.stringify({ provider: "openai_compatible", model: "synthetic-model",
    base_url: `http://127.0.0.1:${server.address().port}/v1`, api_key_env: "WORD_REFINER_TEST_MODEL_KEY", timeout_seconds: 5 }));
  return ["--refine", "--settings", settings];
}

test("an explicit copy decision records the suggestion and blocks the original hook submission", { timeout: 10000 }, async (t) => {
  let selectedText;
  const f = await fixture(t, (payload) => {
    assert.equal(payload.refinement.status, "success");
    selectedText = payload.refinement.refined_text;
    return "copy";
  });
  const hook = runHook(t, f, "copy", 5, await fakeModel(t, f));
  const result = await hook.completed;
  assert.equal(JSON.parse(result.stdout).decision, "block");
  assert.equal(selectedText, hook.payload.prompt.replace("checks", "check"));
  const [stored] = await messages(f);
  assert.equal(stored.prompt, hook.payload.prompt);
  assert.equal(stored.refined_prompt, selectedText);
  assert.equal(stored.review_decision, "copied");
  assert.equal(stored.refinement_status, "success");
});

test("refinement error allows only an explicit original-send or cancel choice", { timeout: 10000 }, async (t) => {
  const f = await fixture(t, (payload) => {
    assert.equal(payload.refinement.status, "error");
    assert.equal(JSON.stringify(payload).includes("private model error"), false);
    return "cancel";
  });
  const result = await runHook(t, f, "model-error", 5, await fakeModel(t, f, true)).completed;
  assert.equal(JSON.parse(result.stdout).decision, "block");
  const [stored] = await messages(f);
  assert.equal(stored.refinement_status, "error");
  assert.equal(stored.refined_prompt, null);
  assert.equal(stored.review_decision, "cancelled");
});

test("Send original releases the submitted text without substituting the suggestion", { timeout: 10000 }, async (t) => {
  const f = await fixture(t, () => "send");
  const hook = runHook(t, f, "original", 5, await fakeModel(t, f));
  const result = await hook.completed;
  assert.equal(result.code, 0);
  assert.equal(result.stdout, "");
  const [stored] = await messages(f);
  assert.equal(stored.prompt, hook.payload.prompt);
  assert.equal(stored.refinement_status, "success");
  assert.equal(stored.refined_prompt, stored.prompt.replace("checks", "check"));
  assert.equal(stored.review_decision, "approved");
});

test("a direct explicit decision returns only matching replacement approval", { timeout: 10000 }, async (t) => {
  const f = await fixture(t, (payload) => {
    assert.equal(payload.delivery_mode, "direct");
    assert.equal(payload.refinement.refined_text, "Can you help me?");
    return "replace";
  });
  const payload = { session_id: "thread", turn_id: "review", cwd: f.root, prompt: "Can you helps me?" };
  const refinement = { status: "success", original_text: payload.prompt, refined_text: "Can you help me?" };
  const program = "import json, sys; from pathlib import Path; sys.path.insert(0, sys.argv[1]); from frontend.adapters.codex import word_refiner; print(word_refiner.request_review(json.loads(sys.argv[2]), Path(sys.argv[3]), 3, json.loads(sys.argv[4]), delivery_mode='direct'))";
  const { stdout } = await execute(python, ["-c", program, projectRoot, JSON.stringify(payload), f.broker.endpointFile, JSON.stringify(refinement)]);
  assert.equal(stdout.trim(), "replace");
});
