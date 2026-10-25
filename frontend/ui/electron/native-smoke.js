"use strict";

// Windows-only integration harness. Launch with an isolated Electron executable
// named Code.exe so the public connector can inspect these OWNED test windows.
// It never registers a shortcut, accesses a model, or sends a message.
const { app, BrowserWindow } = require("electron");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createWindowsComposer } = require("../../platforms/windows/composer");
const { nativeScope, securePreferences } = require("./window-policy");
const { CompanionSession } = require("./session");
const { runJsonProcess } = require("../../shared/json-process");

const userData = fs.mkdtempSync(path.join(os.tmpdir(), "word-refiner-native-test-"));
app.setPath("userData", userData);
let input, review, other, session;
const composer = createWindowsComposer({ scope: "focused" });

async function focus(window, draft = false) {
  window.show(); window.focus();
  for (let i = 0; i < 100 && !window.isFocused(); i++) await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(window.isFocused(), true, "The owned fixture window could not be focused.");
  if (draft) await window.webContents.executeJavaScript("document.getElementById('draft').focus()");
}

async function capture() {
  await focus(input, true);
  let captured;
  try { captured = await composer.capture("Word Refiner native Codex fixture"); }
  catch (error) { throw new Error(`Owned fixture capture failed: ${error.message}/${error.reason || 'unknown'}`); }
  const { snapshot } = captured;
  // Prove ownership BEFORE any apply operation, or any text assertion that
  // could print a value. A focus race must never edit an external Code window.
  assert.equal(snapshot.process_id, process.pid, "Captured window is not owned by the fixture.");
  assert.equal(snapshot.window_handle, nativeScope(input).window_handle);
  assert.equal(snapshot.context_version, 2);
  return snapshot;
}

async function waitUntil(predicate) {
  for (let i = 0; i < 400; i++) {
    if (predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  throw new Error("Owned native session did not reach the expected state.");
}

async function verifyAcrossFocus(snapshot, from, to, scope) {
  // Pause an isolated COPY after it has checked the owned synthetic draft.
  // This makes the foreground transition deterministic, without runtime test
  // hooks or timing guesses about PowerShell startup/UI Automation latency.
  const directory = fs.mkdtempSync(path.join(userData, "foreground-gate-"));
  const ready = path.join(directory, "ready"), release = path.join(directory, "release");
  const helper = path.join(directory, "composer.ps1");
  const literal = (value) => `'${value.replaceAll("'", "''")}'`;
  const source = fs.readFileSync(path.join(__dirname, "../../platforms/windows/composer.ps1"), "utf8");
  const marker = "        Assert-State $state $expected\n";
  assert.equal(source.split(marker).length, 2, "Native fixture synchronization point changed.");
  fs.writeFileSync(helper, source.replace(marker, marker + `
        [IO.File]::WriteAllText(${literal(ready)}, 'ready')
        $gateDeadline = [DateTime]::UtcNow.AddSeconds(10)
        while (-not [IO.File]::Exists(${literal(release)})) {
            if ([DateTime]::UtcNow -ge $gateDeadline) { throw 'fixture_gate_timeout' }
            Start-Sleep -Milliseconds 10
        }
`));
  const gated = createWindowsComposer({ run: (executable, args, request, options) =>
    runJsonProcess(executable, [...args.slice(0, -1), helper], request, options) });
  await focus(from, from === input);
  const pending = gated.verify(snapshot, undefined, scope).then((value) => ({ value }), (error) => ({ error }));
  try {
    await waitUntil(() => fs.existsSync(ready));
    await focus(to, to === input);
    fs.writeFileSync(release, "release");
    const result = await pending;
    if (result.error) throw result.error;
    return result.value;
  } finally {
    fs.writeFileSync(release, "release");
    await pending;
    fs.rmSync(directory, { recursive: true, force: true });
  }
}

app.whenReady().then(async () => {
  assert.equal(process.platform, "win32");
  assert.equal(path.basename(process.execPath).toLowerCase(), "code.exe");
  input = new BrowserWindow({ width: 640, height: 480, show: false, webPreferences: securePreferences(undefined) });
  review = new BrowserWindow({ width: 360, height: 200, show: false, webPreferences: securePreferences(undefined) });
  await input.loadFile(path.join(__dirname, "test/fixtures/composer.html"));
  await review.loadFile(path.join(__dirname, "test/fixtures/review.html"));
  input.setTitle("Word Refiner native Codex fixture");
  // Do not pre-enable accessibility: the FIRST capture must also work while
  // Chromium's public accessibility tree is being initialized.
  const first = await capture();
  // The universal host delegates Codex to the existing specialized profile;
  // callers that keep the legacy default still accept the same snapshot.
  await createWindowsComposer().verify(first, undefined, nativeScope(review));
  // A visible, nonempty draft is insufficient: the input itself must own focus.
  await focus(input, true);
  await input.webContents.executeJavaScript("document.getElementById('send').focus()");
  await assert.rejects(composer.capture("Word Refiner native Codex fixture"), (error) => error.message === "composer_unavailable" && error.reason === "input_not_focused");
  for (const [value, reason] of [["", "empty_draft"], ["x".repeat(131073), "draft_too_large"]]) {
    await input.webContents.executeJavaScript(`document.getElementById('draft').textContent = ${JSON.stringify(value)}`);
    await focus(input, true);
    await assert.rejects(composer.capture("Word Refiner native Codex fixture"), (error) => error.message === "composer_unavailable" && error.reason === reason);
  }
  await input.webContents.executeJavaScript("document.getElementById('draft').textContent = 'Can you helps me?'");
  await input.webContents.executeJavaScript("const duplicate = document.getElementById('draft').cloneNode(true); duplicate.id = 'duplicate'; document.getElementById('draft').after(duplicate)");
  await focus(input, true);
  await assert.rejects(composer.capture("Word Refiner native Codex fixture"), (error) => error.reason === "composer_not_found");
  await input.webContents.executeJavaScript("document.getElementById('duplicate').remove()");
  const snapshot = await capture();
  assert.equal(snapshot.text, "Can you helps me?");
  // Model streaming, announcements, composer status, and Send/Stop are transient.
  await input.webContents.executeJavaScript("document.getElementById('history').textContent = 'Synthetic streamed answer changed'; document.getElementById('status').textContent = 'Assistant working'; document.getElementById('composer-status').textContent = 'Draft blurred'; document.getElementById('send').textContent = 'Stop'");
  await focus(review);
  const scope = nativeScope(review);
  await composer.verify(snapshot, undefined, scope);
  assert.equal(await composer.waitForForeground(snapshot, undefined, undefined, scope), "companion");
  await assert.rejects(composer.waitForForeground(snapshot, undefined, undefined, { ...scope, process_id: scope.process_id + 1 }),
    (error) => error.reason === "companion_changed");
  // Missing/wrong companion identity cannot release a background destination.
  await assert.rejects(composer.verify(snapshot), (error) => error.reason === "foreground_changed");
  await assert.rejects(composer.verify(snapshot, undefined, { ...scope, process_id: scope.process_id + 1 }),
    (error) => error.reason === "companion_changed");
  // Clicking the review editor legitimately moves foreground between these
  // two windows WHILE a periodic draft verification can still be in flight.
  await verifyAcrossFocus(snapshot, input, review, scope);
  await verifyAcrossFocus(snapshot, review, input, scope);
  other = new BrowserWindow({ width: 300, height: 200, show: false, webPreferences: securePreferences(undefined) });
  await other.loadFile(path.join(__dirname, "test/fixtures/review.html"));
  await assert.rejects(verifyAcrossFocus(snapshot, input, other, scope), (error) => error.reason === "foreground_changed");
  await assert.rejects(verifyAcrossFocus(snapshot, review, other, scope), (error) => error.reason === "foreground_changed");
  await assert.rejects(verifyAcrossFocus(snapshot, input, review), (error) => error.reason === "foreground_changed");
  await assert.rejects(verifyAcrossFocus(snapshot, input, review, { ...scope, process_id: scope.process_id + 1 }),
    (error) => error.reason === "companion_changed");
  // Actual attachment, conversation-header, and draft changes still invalidate.
  for (const [id, next, reason] of [["attachment", "different-file.txt", "context_changed"],
    ["title", "Synthetic conversation B", "context_changed"], ["draft", "Newer synthetic draft", "text_changed"]]) {
    const scenario = await capture();
    await focus(review);
    const original = await input.webContents.executeJavaScript(`document.getElementById(${JSON.stringify(id)}).textContent`);
    await input.webContents.executeJavaScript(`document.getElementById(${JSON.stringify(id)}).textContent = ${JSON.stringify(next)}`);
    await assert.rejects(composer.verify(scenario, undefined, scope), (error) => error.reason === reason);
    await input.webContents.executeJavaScript(`document.getElementById(${JSON.stringify(id)}).textContent = ${JSON.stringify(original)}`);
  }
  // Mutation is restricted to the owned fixture, with fresh IDs after restoring
  // text. Approval itself never invokes the Send button or types a key.
  const finalSnapshot = await capture();
  await input.webContents.executeJavaScript("window.fixtureSent = false; document.getElementById('send').addEventListener('click', () => { window.fixtureSent = true; })");
  await focus(review);
  let result;
  try { result = await composer.apply(finalSnapshot, "Can you help me?", undefined, scope); }
  catch (error) {
    const changed = await input.webContents.executeJavaScript("document.getElementById('draft').textContent === 'Can you help me?'");
    throw new Error(`Owned fixture apply failed: ${error.message}/${error.reason || 'unknown'}; owned DOM matches revision: ${changed}`);
  }
  assert.equal(result.applied, true); assert.equal(result.submitted, false);
  assert.equal(await input.webContents.executeJavaScript("document.getElementById('draft').textContent"), "Can you help me?");
  assert.equal(await input.webContents.executeJavaScript("window.fixtureSent"), false);
  // Exercise the session lifecycle against actual Win32 foreground state. The
  // unrelated window deliberately shares this Code.exe process, but its HWND
  // is not the captured target or trusted review card.
  review.setAlwaysOnTop(true);
  let modelCalls = 0;
  const events = [];
  const ownedComposer = { ...composer, async capture(...args) {
    const result = await composer.capture("Word Refiner native Codex fixture", args[1], args[2]);
    assert.equal(result.snapshot.process_id, process.pid);
    assert.equal(result.snapshot.window_handle, nativeScope(input).window_handle);
    return result;
  } };
  function startSession() {
    session = new CompanionSession({ composer: ownedComposer, companion: () => nativeScope(review),
      refine: async (text) => { modelCalls++; return { status: "success", refined_text: text.replace("helps", "help") }; },
      publish: (state) => {
        events.push(state);
        if (state.silent || ["suspended", "cancel", "keep", "applied"].includes(state.phase)) review.hide();
        else if (state.phase !== "applying") review.showInactive();
      } });
    return session;
  }
  await input.webContents.executeJavaScript("document.getElementById('draft').textContent = 'Can you helps me?'");
  await focus(input, true);
  await startSession().start(); const reviewId = session.active.id;
  const edited = "Could you help me with this?";
  assert.equal(session.edit(reviewId, edited), true);
  assert.equal(input.isFocused(), true, "Model completion must not steal the owned input's focus.");
  await focus(other);
  await waitUntil(() => session.active?.suspended === true);
  assert.equal(review.isVisible(), false); assert.equal(other.isFocused(), true);
  assert.equal(await session.decide(reviewId, "apply"), false);
  await focus(input, true);
  await waitUntil(() => session.active?.suspended === false);
  assert.equal(review.isVisible(), true); assert.equal(input.isFocused(), true);
  assert.equal(session.active.id, reviewId); assert.equal(modelCalls, 1);
  assert.equal(session.active.view.refined, edited);
  assert.equal(await session.decide(reviewId, "apply"), true);
  assert.equal(await input.webContents.executeJavaScript("document.getElementById('draft').textContent"), edited);
  assert.equal(await input.webContents.executeJavaScript("window.fixtureSent"), false);
  await focus(input, true);
  await startSession().start(); const staleId = session.active.id;
  await focus(other); await waitUntil(() => session.active?.suspended === true);
  await input.webContents.executeJavaScript("document.getElementById('draft').textContent = 'Newer synthetic draft'");
  await focus(input, true); await waitUntil(() => session.active === null);
  assert.equal(events.at(-1).phase, "stale_draft"); assert.equal(events.at(-1).silent, true);
  assert.equal(review.isVisible(), false); assert.equal(await session.decide(staleId, "apply"), false);
  assert.equal(await input.webContents.executeJavaScript("document.getElementById('draft').textContent"), "Newer synthetic draft");
  process.stdout.write("Windows native composer smoke passed: Codex profile delegation, cold capture, focus/empty/size/ambiguity guards, trusted foreground transitions during verification, strict stale/apply checks, quiet window departure, verified same-review return without focus theft or repeated inference, quiet changed-draft invalidation, and no send.\n");
  input.destroy(); review.destroy(); other.destroy(); app.quit();
}).catch((error) => {
  // Only assertion text from owned synthetic fixtures and fixed native codes.
  process.stderr.write(`Windows native composer smoke failed: ${error.stack}\n`);
  session?.cancel(); input?.destroy(); review?.destroy(); other?.destroy(); app.exit(1);
});

app.on("will-quit", () => {
  try { fs.rmSync(userData, { recursive: true, force: true }); }
  catch { /* Chromium can retain profile locks until after process exit. */ }
});
