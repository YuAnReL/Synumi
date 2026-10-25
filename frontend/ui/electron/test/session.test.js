"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const { CompanionSession } = require("../session");

function fixture(options = {}) {
  const events = [], calls = [];
  const snapshot = { text: "Can you helps me?", input_id: "input", window_handle: "123", process_id: 1 };
  const composer = {
    async capture() { calls.push("capture"); return { snapshot }; },
    async verify(_snapshot, _signal, scope) { calls.push("verify"); assert.deepEqual(scope, { window_handle: "456", process_id: 2 }); },
    async apply(input, text) { calls.push("apply"); assert.equal(input, snapshot); assert.equal(text, "Can you help me?");
      return { applied: true, submitted: false }; },
    ...options.composer,
  };
  const session = new CompanionSession({ composer, refine: async () => ({ status: "success", refined_text: "Can you help me?" }),
    companion: () => ({ window_handle: "456", process_id: 2 }), interval: 10000,
    publish: (event) => { calls.push(`publish:${event.phase}`); events.push(event); }, ...options, composer });
  return { session, events, calls, snapshot };
}

async function until(predicate) {
  for (let i = 0; i < 200; i++) {
    if (predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
  throw new Error("Session did not reach the expected state.");
}

function focusFixture(options = {}) {
  let foreground = "target", staleReason, verificationCalls = 0;
  const waiters = new Set();
  const result = fixture({ ...options, composer: {
    async waitForForeground(_snapshot, previous, signal) {
      return new Promise((resolve) => {
        const finish = () => { waiters.delete(finish); signal.removeEventListener("abort", finish); resolve(foreground); };
        signal.addEventListener("abort", finish, { once: true });
        if (signal.aborted || foreground !== previous) finish(); else waiters.add(finish);
      });
    },
    async verify() {
      verificationCalls++;
      const reason = foreground === "away" ? "foreground_changed" : staleReason;
      if (reason) { const error = new Error("stale_draft"); error.reason = reason; throw error; }
    }, ...options.composer,
  } });
  return { ...result,
    verificationCalls: () => verificationCalls,
    move: (value) => { foreground = value; for (const wake of [...waiters]) wake(); },
    change: (reason) => { staleReason = reason; },
  };
}

test("captures before showing UI, applies one explicit choice, never sends, and scrubs terminal text", async () => {
  const { session, events, calls } = fixture();
  await session.start();
  assert.deepEqual(calls.slice(0, 2), ["capture", "publish:refining"]);
  assert.equal(calls.includes("apply"), false);
  const id = events.at(-1).id;
  assert.equal(await session.decide("another-review", "apply"), false);
  assert.equal(await session.decide(id, "send"), false);
  assert.equal(await session.decide(id, "apply"), true);
  assert.equal(await session.decide(id, "apply"), false);
  assert.equal(calls.filter((call) => call === "apply").length, 1);
  assert.equal(events.at(-1).phase, "applied");
  assert.equal("original" in events.at(-1), false);
  assert.equal(session.active, null);
});

test("capture failures explain known causes without exposing diagnostics or calling the model", async () => {
  for (const [reason, expected] of [
    ["vscode_not_foreground", /VS Code as the active window/],
    ["input_not_focused", /confirm keyboard focus/],
    ["foreground_changed", /active window changed/],
    ["composer_not_found", /uniquely identify/],
    ["unsupported_context", /conversation layout/],
    ["unsupported_composer", /editing access/],
    ["accessibility_unavailable", /accessibility could not read/],
    ["accessibility_timeout", /took too long/],
    ["empty_draft", /empty input/],
    ["draft_too_large", /128 KiB/],
    ["bounds_unavailable", /locate the input/],
    ["protected_input", /Password and protected fields/],
    ["read_only_input", /read-only/],
    ["unsupported_input", /supported text editing access/],
    ["incomplete_input", /complete input text/],
    ["context_too_large", /too complex to verify/],
    ["own_window", /another application/],
    ["secret native diagnostic", /Could not access/],
    ["toString", /Could not access/],
  ]) {
    let modelCalls = 0;
    const { session, events, calls } = fixture({
      composer: { async capture() { const error = new Error("composer_unavailable"); error.reason = reason; throw error; } },
      refine: async () => { modelCalls++; },
    });
    assert.equal(await session.start(), false);
    assert.equal(session.active, null);
    assert.equal(events.length, 1);
    assert.equal(events[0].phase, "composer_unavailable");
    assert.match(events[0].message, expected);
    assert.equal(JSON.stringify(events).includes("secret native diagnostic"), false);
    assert.equal("original" in events[0], false);
    assert.equal("refined" in events[0], false);
    assert.equal(modelCalls, 0);
    assert.equal(calls.includes("apply"), false);
  }
});

test("empty and oversized captures are rejected before opening a review or calling the model", async () => {
  for (const [text, expected] of [["  ", /empty input/], ["x".repeat(131073), /128 KiB/]]) {
    let modelCalls = 0;
    const { session, events } = fixture({ composer: { async capture() { return { snapshot: { text } }; } },
      refine: async () => { modelCalls++; } });
    assert.equal(await session.start(), false);
    assert.match(events[0].message, expected);
    assert.equal(events.length, 1);
    assert.equal(modelCalls, 0);
    assert.equal(session.active, null);
  }
});

test("keep, cancel, stale destination, and expiry never mutate the composer", async () => {
  for (const action of ["keep", "cancel"]) {
    const { session, events, calls } = fixture(); await session.start();
    assert.equal(await session.decide(events.at(-1).id, action), true); assert.equal(calls.includes("apply"), false);
  }
  const stale = fixture({ composer: { async verify() { throw new Error("stale_draft"); } } });
  await stale.session.start(); await stale.session.decide(stale.events.at(-1).id, "apply");
  assert.equal(stale.events.at(-1).phase, "stale_draft"); assert.equal(stale.calls.includes("apply"), false);
  const expired = fixture({ timeout: 10 }); await expired.session.start();
  await new Promise((resolve) => setTimeout(resolve, 30));
  assert.equal(expired.events.at(-1).phase, "expired"); assert.equal(expired.calls.includes("apply"), false);
});

test("polling invalidates a changed draft while the model is running and aborts it", async () => {
  let modelSignal;
  const { session, events, calls } = fixture({ interval: 5,
    refine: (_text, signal) => { modelSignal = signal; return new Promise((resolve) => signal.addEventListener("abort", () => resolve({ status: "error" }))); },
    composer: { async verify() { throw new Error("stale_draft"); } } });
  await session.start();
  assert.equal(modelSignal.aborted, true); assert.equal(events.at(-1).phase, "stale_draft");
  assert.equal(calls.includes("apply"), false);
});

test("failure and unchanged suggestions both require explicit decisions", async () => {
  const failed = fixture({ refine: async () => { throw new Error("private provider diagnostic"); } });
  await failed.session.start();
  assert.equal(failed.events.at(-1).phase, "failed");
  assert.equal(JSON.stringify(failed.events).includes("private provider diagnostic"), false);
  assert.equal(await failed.session.decide(failed.events.at(-1).id, "apply"), false);
  failed.session.cancel();
  const unchanged = fixture({ refine: async (text) => ({ status: "success", refined_text: text }) });
  await unchanged.session.start();
  assert.equal(unchanged.events.at(-1).unchanged, true); assert.equal(unchanged.calls.includes("apply"), false);
  unchanged.session.cancel();
});

test("known setup failures explain the fix and unknown diagnostics stay private; neither can apply", async () => {
  for (const reason of ["python_unavailable", "model_settings_missing", "secret provider log"]) {
    const { session, events, calls } = fixture({ refine: async () => ({ status: "error", reason }) });
    await session.start();
    assert.equal(events.at(-1).phase, "failed");
    if (reason === "python_unavailable") assert.match(events.at(-1).message, /Python could not start/);
    if (reason === "model_settings_missing") assert.match(events.at(-1).message, /settings file was not found/);
    assert.equal(JSON.stringify(events).includes("secret provider log"), false);
    assert.equal(await session.decide(events.at(-1).id, "apply"), false);
    assert.equal(calls.includes("apply"), false);
    session.cancel();
  }
});

test("cancelled capture/model cannot open a late card; concurrent shortcuts are refused", async () => {
  let release;
  const { session, events } = fixture({ refine: () => new Promise((resolve) => { release = resolve; }) });
  const running = session.start(); await new Promise(setImmediate);
  assert.equal(await session.start(), false);
  session.cancel(); release({ status: "success", refined_text: "Can you help me?" }); await running;
  assert.equal(events.at(-1).phase, "cancel"); assert.equal(events.some((event) => event.phase === "ready"), false);
});

test("writes cannot be replayed, cancelled, or expired midway and uncertainty is surfaced", async () => {
  let release;
  const { session, events } = fixture({ composer: { async apply() { return new Promise((resolve) => { release = resolve; }); } } });
  await session.start(); const id = events.at(-1).id;
  const applying = session.decide(id, "apply"); await new Promise(setImmediate);
  assert.equal(session.cancel(), false); assert.equal(await session.decide(id, "apply"), false);
  release({ applied: true, submitted: false }); await applying;
  assert.equal(events.at(-1).phase, "applied");
  const unknown = fixture({ composer: { async apply() { throw new Error("process_timeout"); } } });
  await unknown.session.start(); await unknown.session.decide(unknown.events.at(-1).id, "apply");
  assert.equal(unknown.events.at(-1).phase, "application_unknown");
  assert.equal(unknown.session.active, null);
});

test("a failed accessibility check is distinguished from a detected draft change", async () => {
  const missing = fixture({ interval: 5, composer: { async verify() { throw new Error("composer_unavailable"); } } });
  await missing.session.start(); await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(missing.events.at(-1).phase, "verification_unavailable");
  assert.equal(missing.calls.includes("apply"), false);
  const edited = fixture({ interval: 5, composer: { async verify() {
    const error = new Error("stale_draft"); error.reason = "text_changed"; throw error;
  } } });
  await edited.session.start(); await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(edited.events.at(-1).phase, "stale_draft");
  assert.match(edited.events.at(-1).message, /text in the original input changed/);
  assert.equal(edited.calls.includes("apply"), false);
});

test("switching windows hides and preserves a review; a verified return still requires one explicit Apply", async (t) => {
  let modelCalls = 0;
  const f = focusFixture({ interval: 5, refine: async () => { modelCalls++; return { status: "success", refined_text: "Can you help me?" }; } });
  t.after(() => f.session.cancel());
  await f.session.start(); const id = f.session.active.id;
  f.move("away"); await until(() => f.session.active.suspended);
  assert.equal(f.events.at(-1).phase, "suspended");
  assert.equal("original" in f.events.at(-1), false);
  assert.equal("refined" in f.events.at(-1), false);
  assert.equal(f.session.active.abort.signal.aborted, false);
  const checks = f.verificationCalls();
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(f.verificationCalls(), checks, "Background visibility waits must not repeatedly read the composer.");
  assert.equal(await f.session.decide(id, "apply"), false);
  assert.equal(await f.session.start(), false);
  f.move("target"); await until(() => !f.session.active.suspended);
  assert.equal(f.events.at(-1).phase, "ready"); assert.equal(f.events.at(-1).id, id);
  assert.equal(f.events.at(-1).refined, "Can you help me?");
  assert.equal(f.events.some((event) => event.phase === "stale_draft"), false);
  assert.equal(modelCalls, 1); assert.equal(f.calls.includes("apply"), false);
  assert.equal(await f.session.decide(id, "apply"), true);
  assert.equal(await f.session.decide(id, "apply"), false);
});

test("a successful or failed model result stays hidden until the original input is verified again", async (t) => {
  for (const result of [{ status: "success", refined_text: "Can you help me?" }, { status: "error", reason: "model_timeout" }]) {
    let release;
    const f = focusFixture({ refine: () => new Promise((resolve) => { release = resolve; }) });
    t.after(() => f.session.cancel());
    const running = f.session.start(); await until(() => release);
    f.move("away"); await until(() => f.session.active.suspended);
    const count = f.events.length;
    release(result); await running;
    assert.equal(f.events.length, count); assert.equal(f.events.at(-1).phase, "suspended");
    f.move("target"); await until(() => !f.session.active.suspended);
    assert.equal(f.events.at(-1).phase, result.status === "success" ? "ready" : "failed");
    assert.equal(f.calls.includes("apply"), false);
    f.session.cancel();
  }
});

test("a changed draft, attachment/context, destination, or window cannot resume a hidden review", async (t) => {
  for (const reason of ["text_changed", "context_changed", "destination_changed", "window_changed"]) {
    const f = focusFixture(); t.after(() => f.session.cancel());
    await f.session.start(); const id = f.session.active.id;
    f.move("away"); await until(() => f.session.active.suspended);
    f.change(reason); f.move("target"); await until(() => !f.session.active);
    assert.equal(f.events.at(-1).phase, "stale_draft");
    assert.equal(f.events.at(-1).silent, true);
    assert.equal("original" in f.events.at(-1), false);
    assert.equal("refined" in f.events.at(-1), false);
    assert.equal(await f.session.decide(id, "apply"), false);
    assert.equal(f.calls.includes("apply"), false);
    f.change(undefined); await f.session.start();
    assert.notEqual(f.session.active.id, id);
    assert.equal(await f.session.decide(id, "apply"), false);
    f.session.cancel();
  }
});

test("hidden cancellation and expiry are quiet, erase the result, and cannot reopen on return", async (t) => {
  for (const cancel of [true, false]) {
    const f = focusFixture({ timeout: cancel ? 10000 : 50 }); t.after(() => f.session.cancel());
    await f.session.start(); const job = f.session.active;
    f.move("away"); await until(() => job.suspended);
    if (cancel) f.session.cancel(); else await until(() => !f.session.active);
    assert.equal(f.events.at(-1).phase, cancel ? "cancel" : "expired");
    assert.equal(f.events.at(-1).silent, true);
    assert.equal(job.snapshot, null); assert.equal(job.refined, null); assert.equal(job.view, null);
    const count = f.events.length;
    f.move("target"); await new Promise(setImmediate);
    assert.equal(f.events.length, count);
    assert.equal(await f.session.decide(job.id, "apply"), false);
  }
});

test("a newer departure wins over an older in-progress verification", async (t) => {
  let release;
  const f = focusFixture(); t.after(() => f.session.cancel());
  await f.session.start(); const job = f.session.active;
  f.session.suspend(job);
  f.session.composer.verify = () => new Promise((resolve) => { release = resolve; });
  const checking = f.session.check(job);
  await until(() => release);
  f.session.suspend(job); release();
  assert.equal(await checking, false);
  assert.equal(job.suspended, true); assert.equal(f.events.at(-1).phase, "suspended");
});

test("failed foreground observation quietly blocks the review without exposing native diagnostics", async () => {
  const f = fixture({ composer: { async waitForForeground() { throw new Error("private native output"); } } });
  await f.session.start();
  assert.equal(f.session.active, null);
  assert.equal(f.events.at(-1).phase, "verification_unavailable");
  assert.equal(f.events.at(-1).silent, true);
  assert.equal(JSON.stringify(f.events).includes("private native output"), false);
  assert.equal(f.calls.includes("apply"), false);
});

test("manual edits stay local until explicit Apply, which uses the final submitted wording exactly once", async (t) => {
  let modelCalls = 0, applied;
  const f = fixture({ refine: async () => { modelCalls++; return { status: "success", refined_text: "Can you help me?" }; },
    composer: { async apply(snapshot, text) { applied = text; assert.equal(snapshot.text, "Can you helps me?");
      return { applied: true, submitted: false }; } } });
  t.after(() => f.session.cancel());
  await f.session.start(); const id = f.session.active.id;
  assert.equal(f.session.edit("another-review", "Not this draft"), false);
  assert.equal(f.session.edit(id, "Could you help me?"), true);
  assert.equal(f.session.active.view.refined, "Could you help me?");
  assert.equal(applied, undefined); assert.equal(modelCalls, 1);
  const final = "  Could you help me with this?\n中文保持不变。\n";
  assert.equal(await f.session.decide(id, "apply", final), true);
  assert.equal(applied, final);
  assert.equal(f.session.edit(id, "Late edit"), false);
  assert.equal(await f.session.decide(id, "apply", final), false);
  assert.equal(modelCalls, 1);
});

test("empty, oversized, and malformed edits cannot apply or consume a ready review", async (t) => {
  const f = fixture(); t.after(() => f.session.cancel());
  await f.session.start(); const id = f.session.active.id;
  for (const text of [null, 12, {}, "😀".repeat(32769)]) assert.equal(f.session.edit(id, text), false);
  for (const text of ["", " \n", null, {}, "😀".repeat(32769)]) {
    assert.equal(await f.session.decide(id, "apply", text), false);
    assert.equal(f.session.active.phase, "ready");
  }
  assert.equal(f.session.edit(id, ""), true);
  assert.equal(await f.session.decide(id, "apply"), false);
  assert.equal(f.session.edit(id, "Can you help me?"), true);
  assert.equal(await f.session.decide(id, "apply"), true);
  assert.equal(f.calls.filter((call) => call === "apply").length, 1);
});

test("manual edits survive a hidden review, but stale inputs and late edits during Apply remain blocked", async (t) => {
  let release, applied;
  const f = focusFixture({ composer: { async apply(_snapshot, text) {
    applied = text; await new Promise((resolve) => { release = resolve; }); return { applied: true, submitted: false };
  } } });
  t.after(() => f.session.cancel());
  await f.session.start(); const id = f.session.active.id;
  assert.equal(f.session.edit(id, "Could you help me?"), true);
  f.move("away"); await until(() => f.session.active.suspended);
  assert.equal(f.session.edit(id, "Could you please help me?"), true, "A queued final input event may arrive after hiding.");
  assert.equal(await f.session.decide(id, "apply"), false);
  f.move("target"); await until(() => !f.session.active.suspended);
  assert.equal(f.events.at(-1).refined, "Could you please help me?");
  const running = f.session.decide(id, "apply"); await until(() => release);
  assert.equal(f.session.edit(id, "Must not replace the approved edit"), false);
  assert.equal(await f.session.decide(id, "apply", "Second write"), false);
  release(); assert.equal(await running, true);
  assert.equal(applied, "Could you please help me?");

  const stale = focusFixture(); t.after(() => stale.session.cancel());
  await stale.session.start(); const staleId = stale.session.active.id;
  stale.session.edit(staleId, "Could you help me?");
  stale.change("text_changed");
  assert.equal(await stale.session.decide(staleId, "apply"), false);
  assert.equal(stale.calls.includes("apply"), false);
});

test("manual edits cannot enable Apply after model failure, cancellation, or expiry", async (t) => {
  for (const action of ["keep", "cancel"]) {
    const f = fixture(); await f.session.start(); const id = f.session.active.id;
    assert.equal(f.session.edit(id, "Could you help me?"), true);
    assert.equal(await f.session.decide(id, action), true);
    assert.equal(f.calls.includes("apply"), false);
    assert.equal(f.session.edit(id, "Late edit"), false);
  }
  const failed = fixture({ refine: async () => ({ status: "error" }) }); t.after(() => failed.session.cancel());
  await failed.session.start(); const failedId = failed.session.active.id;
  assert.equal(failed.session.edit(failedId, "Invent a successful suggestion"), false);
  assert.equal(await failed.session.decide(failedId, "apply", "Invent a successful suggestion"), false);
  const expired = fixture({ timeout: 30 }); t.after(() => expired.session.cancel());
  await expired.session.start(); const id = expired.session.active.id;
  expired.session.edit(id, "Could you help me?");
  await until(() => !expired.session.active);
  assert.equal(expired.session.edit(id, "Late edit"), false);
  assert.equal(await expired.session.decide(id, "apply", "Late edit"), false);
});
