"use strict";

// Owned Windows fixtures only. No shortcut, real draft, model, or Send action.
const { app, BrowserWindow } = require("electron");
const assert = require("node:assert/strict");
const fs = require("node:fs"), os = require("node:os"), path = require("node:path");
const { createWindowsComposer } = require("../../platforms/windows/composer");
const { nativeScope, securePreferences } = require("./window-policy");
const { CompanionSession } = require("./session");
const { spawn } = require("node:child_process");
const directory = fs.mkdtempSync(path.join(os.tmpdir(), "word-refiner-input-test-"));
app.setPath("userData", directory);
const composer = createWindowsComposer({ scope: "focused" });
let input, review, other, session;
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
async function until(predicate) {
  for (let i = 0; i < 500; i++) { if (predicate()) return; await pause(20); }
  throw new Error("Owned focused-input fixture did not reach its expected state.");
}
async function focus(window, id) {
  window.show(); window.focus(); await until(() => window.isFocused());
  if (id) await window.webContents.executeJavaScript(`document.getElementById(${JSON.stringify(id)}).focus()`);
  await window.webContents.executeJavaScript("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
}
async function capture(id = "single") {
  await focus(input, id);
  let result;
  try { result = await composer.capture("Generic input fixture", undefined, nativeScope(review)); }
  catch (error) { throw new Error(`Owned input capture failed: ${error.message}/${error.reason || "unknown"}; field ${id}`); }
  assert.equal(result.snapshot.process_id, process.pid, "Captured an external process.");
  assert.equal(result.snapshot.window_handle, nativeScope(input).window_handle, "Captured an external window.");
  return result.snapshot;
}
async function reject(promise, reason) {
  await assert.rejects(promise, (error) => error.reason === reason,
    `Expected safe owned-fixture rejection: ${reason}`);
}

async function nativeForm(scope) {
  const control = path.join(directory, "native-form"); fs.mkdirSync(control);
  const child = spawn("powershell.exe", ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File",
    path.join(__dirname, "test/fixtures/native-input-form.ps1"), "-ControlDirectory", control],
  { stdio: "ignore", windowsHide: true });
  let sequence = 0;
  const read = (file) => { try { return JSON.parse(fs.readFileSync(path.join(control, file), "utf8")); } catch { return undefined; } };
  async function command(operation, field = "single", text) {
    const id = String(++sequence);
    fs.writeFileSync(path.join(control, `command-${id}.json`), JSON.stringify({ id, operation, field, text }));
    if (operation === "close") return;
    await until(() => read(`answer-${id}.json`)?.id === id);
    return read(`answer-${id}.json`);
  }
  try {
    await until(() => read("ready.json"));
    const identity = read("ready.json");
    assert.equal(identity.process_id, child.pid, "Native form belongs to an external process.");
    for (const field of ["single", "multi"]) {
      const focused = await command("focus", field);
      assert.equal(focused.focused, true, "Owned native field could not be focused.");
      assert.equal(focused.foreground, true, "Owned native form could not become foreground.");
      let captured;
      try { captured = await composer.capture("Owned native input fixture", undefined, scope); }
      catch (error) { throw new Error(`Owned native form capture failed: ${error.message}/${error.reason || "unknown"}; field ${field}`); }
      const { snapshot } = captured;
      assert.equal(snapshot.process_id, child.pid); assert.equal(snapshot.window_handle, identity.window_handle);
      assert.equal(snapshot.text, "Can you helps me?");
      await focus(review);
      assert.equal((await composer.apply(snapshot, "Can you help me?", undefined, scope)).applied, true);
      assert.equal((await command("read", field)).text, "Can you help me?");
    }
    await command("set", "multi", "Can you helps me?\r\n中文保持不变。");
    await command("focus", "multi");
    const { snapshot: paragraphs } = await composer.capture("Owned native input fixture", undefined, scope);
    assert.equal(paragraphs.process_id, child.pid); assert.equal(paragraphs.window_handle, identity.window_handle);
    assert.equal(paragraphs.text, "Can you helps me?\r\n中文保持不变。");
    await focus(review);
    assert.equal((await composer.apply(paragraphs, "Can you help me?\n中文保持不变。", undefined, scope)).applied, true);
    assert.equal((await command("read", "multi")).last_line, 1, "Native multiline replacement must keep both displayed paragraphs.");
    for (const [field, reason] of [["readonly", "read_only_input"], ["password", "protected_input"]]) {
      await command("focus", field); await reject(composer.capture("Owned native input fixture"), reason);
    }
    await command("set", "multi", "x".repeat(131073));
    await command("focus", "multi"); await reject(composer.capture("Owned native input fixture"), "draft_too_large");
    process.stdout.write("Owned WinForms single/multiline inputs and protected/read-only/size guards passed.\n");
  } finally {
    try {
      await command("close");
      for (let i = 0; i < 100 && child.exitCode === null; i++) await pause(20);
    } finally { if (child.exitCode === null) child.kill(); }
  }
}

app.whenReady().then(async () => {
  assert.equal(process.platform, "win32");
  input = new BrowserWindow({ width: 700, height: 620, show: false, webPreferences: securePreferences(undefined) });
  review = new BrowserWindow({ width: 360, height: 200, show: false, webPreferences: securePreferences(undefined) });
  other = new BrowserWindow({ width: 320, height: 200, show: false, webPreferences: securePreferences(undefined) });
  await input.loadFile(path.join(__dirname, "test/fixtures/focused-input.html"));
  for (const window of [review, other]) await window.loadFile(path.join(__dirname, "test/fixtures/review.html"));
  const scope = nativeScope(review);
  await input.webContents.executeJavaScript("window.sent = 0; document.addEventListener('click', event => { if (event.target.closest('#send')) window.sent++ })");
  for (const id of ["single", "multi", "editable"]) {
    const snapshot = await capture(id);
    assert.equal(snapshot.profile, "focused_input"); assert.equal(snapshot.context_version, 2);
    await composer.verify(snapshot, undefined, scope);
    await focus(review);
    await composer.verify(snapshot, undefined, scope);
    assert.equal(await composer.waitForForeground(snapshot, undefined, undefined, scope), "companion");
    const replacement = snapshot.text.replace("helps", "help");
    const result = await composer.apply(snapshot, replacement, undefined, scope);
    assert.equal(result.applied, true); assert.equal(result.submitted, false);
    const text = await input.webContents.executeJavaScript(`document.getElementById(${JSON.stringify(id)}).${id === "editable" ? "textContent" : "value"}`);
    assert.equal(text, replacement);
    assert.equal(await input.webContents.executeJavaScript("document.getElementById('readonly').value"), "Synthetic read-only text");
  }
  process.stdout.write("Owned web input read/write checks passed.\n");
  for (const [id, reason] of [["readonly", "read_only_input"], ["password", "protected_input"], ["send", "input_not_focused"],
    ["embedded", "unsupported_input"]]) {
    await focus(input, id); await reject(composer.capture("Generic input fixture"), reason);
  }
  // Chromium Value may expose only a prefix; use its complete Text range both
  // for the snapshot and readback, never approve an unseen suffix.
  await input.webContents.executeJavaScript("document.getElementById('multi').value = 'x'.repeat(12000)");
  const long = await capture("multi");
  assert.equal(long.text, "x".repeat(12000));
  await focus(review);
  assert.equal((await composer.apply(long, "y".repeat(12001), undefined, scope)).applied, true);
  assert.equal(await input.webContents.executeJavaScript("document.getElementById('multi').value === 'y'.repeat(12001)"), true);
  for (const [value, reason] of [["", "empty_draft"], ["x".repeat(131073), "draft_too_large"]]) {
    await input.webContents.executeJavaScript(`document.getElementById('single').value = ${JSON.stringify(value)}; document.getElementById('single').dispatchEvent(new Event('input', {bubbles:true}))`);
    await focus(input, "single");
    await reject(composer.capture("Generic input fixture"), reason);
  }
  await input.webContents.executeJavaScript("document.getElementById('single').value = 'Can you helps me?'");
  const dynamic = await capture();
  await focus(review);
  // The page may refresh around the same input while inference or review is
  // pending. Neither presentation nor unrelated message bodies are its context.
  await input.webContents.executeJavaScript(`
    document.getElementById('background').innerHTML = '<h2>Unrelated streamed heading</h2><p>Updated message body</p><button>Copy</button>';
    document.getElementById('form').className = 'focused-style';
    document.getElementById('status').textContent = 'Updated transient status';
    const send = document.getElementById('send'); send.replaceWith(send.cloneNode(true));
  `);
  await composer.verify(dynamic, undefined, scope);
  assert.equal((await composer.apply(dynamic, 'Synthetic refreshed-page edit', undefined, scope)).applied, true);
  assert.equal(await input.webContents.executeJavaScript("document.getElementById('single').value"), 'Synthetic refreshed-page edit');
  assert.equal(await input.webContents.executeJavaScript("window.sent"), 0);
  await reject(composer.verify({ ...dynamic, context_version: 1 }, undefined, scope), 'destination_changed');
  // SPA reuse of the same input is bound to the accessible form/conversation
  // anchors. Chromium's document URL pattern can retain the initial URL.
  const navigation = await capture();
  await input.webContents.executeJavaScript("history.replaceState(null, '', '#synthetic-conversation-b'); document.getElementById('context').textContent = 'Synthetic conversation B'");
  await reject(composer.apply(navigation, 'Must not be written', undefined, scope), 'context_changed');
  assert.equal(await input.webContents.executeJavaScript("document.getElementById('single').value"), navigation.text);
  const attachment = await capture();
  await input.webContents.executeJavaScript("const image = document.createElement('span'); image.id='attachment'; image.setAttribute('role','img'); image.setAttribute('aria-label','New synthetic attachment'); image.textContent='Attachment'; document.getElementById('form').append(image)");
  await reject(composer.apply(attachment, 'Must not be written', undefined, scope), 'context_changed');
  await input.webContents.executeJavaScript("document.getElementById('attachment').remove()");
  const options = await capture();
  await input.webContents.executeJavaScript("document.getElementById('form').setAttribute('aria-label','Synthetic form with different options')");
  await reject(composer.verify(options, undefined, scope), 'context_changed');
  process.stdout.write("Dynamic web content/style/control refresh accepted; conversation-heading, local attachment and form changes refused.\n");
  const ungrouped = await capture('ungrouped');
  await focus(review);
  await input.webContents.executeJavaScript("document.getElementById('background').textContent = 'Another unrelated update'; const p=document.createElement('p'); p.textContent='Direct background prose'; document.body.append(p)");
  assert.equal((await composer.apply(ungrouped, 'Synthetic ungrouped edit', undefined, scope)).applied, true);
  assert.equal(await input.webContents.executeJavaScript("document.getElementById('ungrouped').value"), 'Synthetic ungrouped edit');
  const stable = await capture();
  await focus(review);
  await reject(composer.verify(stable), "foreground_changed");
  await reject(composer.verify(stable, undefined, { ...scope, process_id: scope.process_id + 1 }), "companion_changed");
  await reject(composer.verify({ ...stable, process_started: "0" }, undefined, scope), "window_changed");
  await focus(other); await reject(composer.verify(stable, undefined, scope), "foreground_changed");
  await focus(input, "multi"); await reject(composer.verify(stable, undefined, scope), "destination_changed");
  await focus(input, "single");
  await input.webContents.executeJavaScript("document.getElementById('context').textContent = 'Synthetic form B'");
  await reject(composer.verify(stable, undefined, scope), "context_changed");
  const changed = await capture();
  await input.webContents.executeJavaScript("document.getElementById('single').value = 'Newer synthetic draft'");
  await reject(composer.apply(changed, "Must not be written", undefined, scope), "text_changed");
  const replaced = await capture();
  await input.webContents.executeJavaScript("const old = document.getElementById('single'); const next = old.cloneNode(true); next.value = old.value; old.replaceWith(next); next.focus()");
  await reject(composer.verify(replaced, undefined, scope), "destination_changed");
  await focus(review); await reject(composer.capture(undefined, undefined, scope), "own_window");
  review.setAlwaysOnTop(true);
  let modelCalls = 0;
  const events = [];
  session = new CompanionSession({ composer: { ...composer, async capture(...args) {
    const result = await composer.capture("Generic input fixture", args[1], args[2]);
    assert.equal(result.snapshot.process_id, process.pid); assert.equal(result.snapshot.window_handle, nativeScope(input).window_handle);
    return result;
  } }, companion: () => scope, refine: async (text) => {
    modelCalls++;
    await input.webContents.executeJavaScript("document.getElementById('background').textContent = 'Synthetic update during inference'");
    return { status: "success", refined_text: text };
  },
  publish: (state) => {
    events.push(state);
    if (state.silent || ["suspended", "cancel", "keep", "applied"].includes(state.phase)) review.hide();
    else if (state.phase !== "applying") review.showInactive();
  } });
  await focus(input, "single"); await session.start();
  assert.equal(session.active?.phase, "ready");
  const id = session.active.id;
  assert.equal(session.edit(id, "Manually edited synthetic text."), true);
  await focus(review); assert.equal(await session.check(session.active), true);
  assert.equal(review.isVisible(), true); assert.equal(session.active.suspended, undefined);
  await focus(other); await until(() => session.active?.suspended === true);
  assert.equal(review.isVisible(), false); assert.equal(await session.decide(id, "apply"), false);
  await focus(input, "single"); await until(() => session.active?.suspended === false);
  assert.equal(session.active.refined, "Manually edited synthetic text."); assert.equal(modelCalls, 1);
  await focus(review); assert.equal(await session.decide(id, "apply"), true);
  assert.equal(await input.webContents.executeJavaScript("document.getElementById('single').value"), "Manually edited synthetic text.");
  assert.equal(await input.webContents.executeJavaScript("window.sent"), 0);
  assert.equal(events.some((event) => event.phase === "applied"), true);
  await nativeForm(scope);
  process.stdout.write("Windows focused-input smoke passed: single-line, multiline, contenteditable, protected/read-only/empty/size guards, bound input/process/context, window hide/resume, retained manual edits, explicit Apply and no Send.\n");
  input.destroy(); review.destroy(); other.destroy(); app.quit();
}).catch((error) => {
  process.stderr.write(`Windows focused-input smoke failed (${error.reason || "unknown"}): ${error.stack}\n`);
  session?.cancel(); input?.destroy(); review?.destroy(); other?.destroy(); app.exit(1);
});
app.on("will-quit", () => {
  try { fs.rmSync(directory, { recursive: true, force: true }); }
  catch { /* Chromium can retain profile locks until after process exit. */ }
});
