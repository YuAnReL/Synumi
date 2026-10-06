"use strict";

const assert = require("node:assert/strict");
const { spawn, execFile } = require("node:child_process");
const fs = require("node:fs/promises");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const { promisify } = require("node:util");
const { test } = require("node:test");
const { startReviewServer } = require("../review-server");
const { showReview } = require("../review-dialog");

const execute = promisify(execFile);
const script = path.resolve(__dirname, "../../hooks/word_refiner.py");
const python = process.env.WORD_REFINER_TEST_PYTHON || "python3";

function deferred() {
  let resolve;
  const promise = new Promise((done) => { resolve = done; });
  return { promise, resolve };
}

async function fixture(t, display) {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), "word-refiner-review-"));
  const broker = await startReviewServer({ workspaceRoot: root, showReview: display });
  t.after(async () => {
    await broker.close();
    await fs.rm(root, { recursive: true, force: true });
  });
  return { root, broker, database: path.join(root, "data/messages.sqlite3") };
}

function runHook(t, f, turn = "first", timeout = 3, extra = []) {
  const payload = {
    hook_event_name: "UserPromptSubmit", session_id: "test-session", turn_id: turn,
    cwd: f.root, prompt: "  Can you checks this? 中文 😀\n```py\nprint('hi')\n```\n",
  };
  const child = spawn(python, [script, "capture", "--review", "--db", f.database, "--review-timeout", String(timeout), ...extra]);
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
  test(`real Python hook waits for the dialog, then handles ${action}`, { timeout: 10000 }, async (t) => {
    const opened = deferred();
    const selected = deferred();
    const f = await fixture(t, (payload) => showReview({
      showInformationMessage(message, options, send, cancel) {
        assert.equal(options.modal, true);
        assert.equal(options.detail, payload.prompt);
        assert.equal(send.title, "Send to Codex");
        assert.equal(cancel.isCloseAffordance, true);
        opened.resolve(payload);
        return selected.promise.then(() => action === "send" ? send : action === "cancel" ? cancel : undefined);
      },
    }, payload));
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

test("dialog failure blocks instead of approving", { timeout: 10000 }, async (t) => {
  const f = await fixture(t, () => { throw new Error("dialog unavailable"); });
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

async function fakeModel(f, fails = false) {
  const executable = path.join(f.root, "fake-codex");
  await fs.writeFile(executable, `#!/usr/bin/env python3\nimport json, sys\nfrom pathlib import Path\n${fails ? "raise SystemExit('private model error')" : "draft = json.load(sys.stdin)['draft']\nPath(sys.argv[sys.argv.index('--output-last-message') + 1]).write_text(json.dumps({'refined_text': draft.replace('checks', 'check')}))"}\n`, { mode: 0o700 });
  const settings = path.join(f.root, "model-settings.json");
  await fs.writeFile(settings, JSON.stringify({ codex_path: executable, timeout_seconds: 5 }));
  return ["--refine", "--settings", settings];
}

test("copying a real hook's refinement writes the clipboard and blocks the original", { timeout: 10000 }, async (t) => {
  let clipboardText;
  const f = await fixture(t, (payload) => showReview({
    async showInformationMessage(message, options, send, copy, cancel) {
      assert.equal(send.title, "Send original");
      assert.equal(copy.title, "Copy refined text");
      assert.equal(cancel.isCloseAffordance, true);
      assert.ok(options.detail.includes("Can you check this?"));
      return copy;
    },
  }, payload, { async writeText(text) { clipboardText = text; } }));
  const hook = runHook(t, f, "copy", 5, await fakeModel(f));
  const result = await hook.completed;
  assert.equal(JSON.parse(result.stdout).decision, "block");
  assert.equal(clipboardText, hook.payload.prompt.replace("checks", "check"));
  const [stored] = await messages(f);
  assert.equal(stored.prompt, hook.payload.prompt);
  assert.equal(stored.refined_prompt, clipboardText);
  assert.equal(stored.review_decision, "copied");
  assert.equal(stored.refinement_status, "success");
});

test("refinement error allows only an explicit original-send or cancel choice", { timeout: 10000 }, async (t) => {
  const f = await fixture(t, (payload) => showReview({
    async showInformationMessage(message, options, send, cancel) {
      assert.equal(send.title, "Send original");
      assert.equal(cancel.title, "Don't send");
      assert.ok(options.detail.includes("Refinement unavailable"));
      assert.ok(!options.detail.includes("private model error"));
      return cancel;
    },
  }, payload, { writeText() { assert.fail("A failed refinement must not be copied"); } }));
  const result = await runHook(t, f, "model-error", 5, await fakeModel(f, true)).completed;
  assert.equal(JSON.parse(result.stdout).decision, "block");
  const [stored] = await messages(f);
  assert.equal(stored.refinement_status, "error");
  assert.equal(stored.refined_prompt, null);
  assert.equal(stored.review_decision, "cancelled");
});

test("clipboard failure cancels instead of releasing the original", { timeout: 10000 }, async (t) => {
  const f = await fixture(t, (payload) => showReview({
    async showInformationMessage(message, options, send, copy) { return copy; },
  }, payload, { async writeText() { throw new Error("Clipboard unavailable"); } }));
  const result = await runHook(t, f, "clipboard-error", 5, await fakeModel(f)).completed;
  assert.equal(JSON.parse(result.stdout).decision, "block");
  assert.equal((await messages(f))[0].review_decision, "cancelled");
});

test("Send original releases the submitted text without copying or substituting the suggestion", { timeout: 10000 }, async (t) => {
  const f = await fixture(t, (payload) => showReview({
    async showInformationMessage(message, options, send) { return send; },
  }, payload, { writeText() { assert.fail("Send original must not write the clipboard"); } }));
  const hook = runHook(t, f, "original", 5, await fakeModel(f));
  const result = await hook.completed;
  assert.equal(result.code, 0);
  assert.equal(result.stdout, "");
  const [stored] = await messages(f);
  assert.equal(stored.prompt, hook.payload.prompt);
  assert.notEqual(stored.refined_prompt, stored.prompt);
  assert.equal(stored.review_decision, "approved");
});

test("direct Send refined returns replacement approval without touching the clipboard", { timeout: 10000 }, async (t) => {
  const f = await fixture(t, (payload) => showReview({
    async showInformationMessage(message, options, send, revised, cancel) {
      assert.equal(revised.title, "Send refined");
      assert.ok(options.detail.includes("submits the revised text directly"));
      return revised;
    },
  }, payload, { writeText() { assert.fail("Direct send must not use the clipboard"); } }));
  const payload = { session_id: "thread", turn_id: "review", cwd: f.root, prompt: "Can you helps me?" };
  const refinement = { status: "success", original_text: payload.prompt, refined_text: "Can you help me?" };
  const program = "import json, sys; from pathlib import Path; sys.path.insert(0, sys.argv[1]); from hooks import word_refiner; print(word_refiner.request_review(json.loads(sys.argv[2]), Path(sys.argv[3]), 3, json.loads(sys.argv[4]), delivery_mode='direct'))";
  const { stdout } = await execute(python, ["-c", program, path.dirname(path.dirname(script)), JSON.stringify(payload), f.broker.endpointFile, JSON.stringify(refinement)]);
  assert.equal(stdout.trim(), "replace");
});
