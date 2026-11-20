"use strict";

// Runs only this app's renderer with synthetic inputs. No global shortcuts,
// accessibility calls, real model, or external conversation are involved.
const { app, BrowserWindow, ipcMain } = require("electron");
const fs = require("node:fs/promises");
const syncFs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const assert = require("node:assert/strict");
const { pathToFileURL } = require("node:url");
const { REVIEW_SIZE, securePreferences, trustedSender } = require("./window-policy");

const userData = syncFs.mkdtempSync(path.join(os.tmpdir(), "word-refiner-ui-test-"));
app.setPath("userData", userData);
const file = path.join(__dirname, "renderer/index.html"), url = pathToFileURL(file).href;
let window, other, trayWindow, state = { id: "synthetic-review", phase: "ready", original: "Can you helps me?",
  refined: "Can you help me? <img src=x onerror=alert(1)>" }, decisions = [];
let errors = 0, checkedConfig, saved, edits = [];
let connected = false, modelSaves = [];
let startup = { available: true, enabled: false, registered: false, message: "" }, startupCalls = [], failStartup = false;
let modelState = { revision: "a".repeat(64), has_api_key: false, provider_removed: true, settings: {
  provider: "openai_chatgpt", model: "gpt-6-luna", model_reasoning_effort: "none", timeout_seconds: 60 } };

async function waitUntil(predicate) {
  for (let i = 0; i < 100; i++) {
    if (predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  throw new Error("Renderer decision did not reach the main process.");
}

async function waitFor(expression) {
  for (let i = 0; i < 100; i++) {
    if (await window.webContents.executeJavaScript(expression)) return;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  throw new Error("Renderer did not reach the expected state.");
}

async function publish(value) { state = value; window.webContents.send("companion:state", value); }

function reviewLayout() {
  return window.webContents.executeJavaScript(`(() => {
    const editor = document.getElementById('refined');
    const review = document.getElementById('review');
    const apply = document.getElementById('apply');
    return {
      review: review.getBoundingClientRect().toJSON(),
      editor: editor.getBoundingClientRect().toJSON(),
      editorHeight: editor.clientHeight,
      editorScrollHeight: editor.scrollHeight,
      lineHeight: parseFloat(getComputedStyle(editor).lineHeight),
      apply: apply.getBoundingClientRect().toJSON(),
      kite: apply.querySelector('.apply-kite').getBoundingClientRect().toJSON(),
      scrollWidth: document.documentElement.scrollWidth
    };
  })()`);
}

function assertSplitApply({ review, editor, apply, kite }) {
  assert.equal(apply.right, review.right - 1, "Apply reaches the inside edge of the frame.");
  assert.equal(apply.top, review.top + 1, "Apply starts at the top of the glass.");
  assert.equal(apply.bottom, review.bottom - 1, "Apply fills the entire height.");
  assert.equal(editor.right, apply.left, "Text wraps in the left column.");
  assert.ok(Math.abs((kite.left + kite.right) / 2 - (apply.left + apply.right) / 2) <= 1);
  assert.equal((kite.top + kite.bottom) / 2, (apply.top + apply.bottom) / 2);
}

async function screenshot(directory, filename) {
  await window.webContents.executeJavaScript("Promise.race([new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))), new Promise((_, reject) => setTimeout(() => reject(new Error('Owned test window could not paint')), 5000))])");
  const image = await window.capturePage(undefined, { stayHidden: true });
  await fs.writeFile(path.join(directory, filename), image.toPNG());
  return image;
}

app.whenReady().then(async () => {
  window = new BrowserWindow({ ...REVIEW_SIZE, show: false, frame: false, transparent: true, alwaysOnTop: true,
    webPreferences: securePreferences(path.join(__dirname, "preload.js")) });
  window.webContents.on("console-message", (details) => { if (details.level === "error") errors++; });
  function checked(event, action) { if (!trustedSender(event, window, url)) throw new Error("untrusted_sender"); return action(); }
  ipcMain.handle("companion:state", (event) => checked(event, () => state));
  ipcMain.handle("companion:decision", (event, value) => checked(event, () => { decisions.push(value); return true; }));
  ipcMain.handle("companion:edit", (event, value) => checked(event, () => {
    edits.push(value); state = { ...state, refined: value.text, unchanged: value.text === state.original }; return true;
  }));
  ipcMain.handle("companion:dismiss", (event) => checked(event, () => { decisions.push({ action: "dismiss" }); return true; }));
  ipcMain.handle("companion:check", (event, value) => checked(event, () => {
    checkedConfig = value; return value.runtime === "wsl" ? { ok: true, message: "Backend prerequisites are ready." }
      : { ok: false, message: "Python could not start. Select Windows → WSL." };
  }));
  ipcMain.handle("companion:save", (event, value) => checked(event, () => { saved = value; return { ok: true }; }));
  ipcMain.handle("companion:startup", (event, value) => checked(event, () => {
    startupCalls.push(value);
    if (failStartup) return { ok: false, startup, message: "Synthetic startup change failed." };
    startup = { ...startup, enabled: value.enabled, registered: value.enabled };
    return { ok: true, startup, message: value.enabled ? "Starts at sign-in." : "Automatic startup is off." };
  }));
  ipcMain.handle("companion:account", (event, value) => checked(event, () => {
    if (value.action === "signin") connected = true;
    return { ok: true, account: { active: connected ? "synthetic-connection" : null, connected, sharing: connected,
      profiles: connected ? [{ id: "synthetic-connection", label: "<img src=x>@example.invalid" }] : [] },
      message: "" };
  }));
  ipcMain.handle("companion:model", (event, value) => checked(event, () => {
    if (value.action === "save") {
      modelSaves.push(value.value);
      modelState = { revision: "b".repeat(64), has_api_key: Boolean(value.value.api_key), settings: { ...value.value.settings,
        ...(value.value.api_key ? { credential_id: "synthetic-stored-key" } : {}) } };
    }
    return { ok: true, model: modelState, message: value.action === "save" ? "Model provider saved." : "" };
  }));
  await window.loadFile(file);
  window.showInactive();
  await waitFor("document.getElementById('apply').hidden === false");
  assert.equal(await window.webContents.executeJavaScript("typeof require"), "undefined");
  assert.equal(await window.webContents.executeJavaScript("typeof process"), "undefined");
  assert.equal(await window.webContents.executeJavaScript("document.querySelectorAll('img').length"), 0);
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refined').value"), state.refined);
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refined').tagName"), "TEXTAREA");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refined').readOnly"), false);
  assert.deepEqual(await window.webContents.executeJavaScript(`[...document.querySelectorAll('button, textarea, main > *')]
    .filter(element => element.checkVisibility()).map(element => element.id)`),
    ["review", "refined", "apply"], "Review shows a single box with the editor and Apply.");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('review-status').hidden"), true);
  assertSplitApply(await reviewLayout());
  window.setSize(320, REVIEW_SIZE.height);
  await waitFor("innerWidth === 320");
  const narrow = await reviewLayout();
  assertSplitApply(narrow);
  assert.ok(narrow.review.width === 320 && narrow.review.height === REVIEW_SIZE.height &&
    narrow.apply.width === 48 && narrow.scrollWidth <= 320, `Apply must stay visible in a narrow review: ${JSON.stringify(narrow)}`);
  await window.webContents.executeJavaScript(`document.elementFromPoint(${narrow.apply.left + 8}, ${narrow.apply.top + 5}).click()`);
  window.setSize(REVIEW_SIZE.width, REVIEW_SIZE.height);
  await waitFor("document.getElementById('apply').hidden === false");
  await waitUntil(() => decisions.length === 1);
  assert.deepEqual(decisions[0], { id: "synthetic-review", action: "apply" });
  decisions = [];
  const manual = "  Could you help me?\n中文保持不变。 <script>literal text</script>\n";
  await window.webContents.executeJavaScript(`document.getElementById('refined').value = ${JSON.stringify(manual)}; document.getElementById('refined').dispatchEvent(new Event('input', {bubbles:true}))`);
  await waitUntil(() => edits.length === 1);
  assert.deepEqual(edits[0], { id: "synthetic-review", text: manual });
  assert.equal(decisions.length, 0);
  await window.webContents.executeJavaScript("document.getElementById('apply').click()");
  await waitUntil(() => decisions.length === 1);
  assert.deepEqual(decisions[0], { id: "synthetic-review", action: "apply", text: manual });
  decisions = [];
  other = new BrowserWindow({ width: 300, height: 200, show: false, webPreferences: securePreferences(undefined) });
  await other.loadURL("about:blank"); other.show(); other.focus();
  await waitUntil(() => other.isFocused());
  const originalReview = state;
  await publish({ id: state.id, phase: "suspended" }); window.hide();
  await waitFor("document.getElementById('refined').hidden && document.getElementById('refined').value === ''");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('apply').hidden"), true);
  await window.webContents.executeJavaScript("document.dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', ctrlKey: true, bubbles: true}))");
  assert.equal(decisions.length, 0);
  await publish(originalReview); window.showInactive();
  await waitFor("document.getElementById('apply').hidden === false");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refined').value"), manual);
  assert.equal(other.isFocused(), true, "Restoring the renderer must not activate its native window.");
  assert.equal(window.isFocused(), false);
  other.destroy(); other = undefined;
  await window.webContents.executeJavaScript("document.getElementById('refined').value = ''; document.getElementById('refined').dispatchEvent(new Event('input', {bubbles:true})); document.dispatchEvent(new KeyboardEvent('keydown', {key:'Enter', ctrlKey:true,bubbles:true}))");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('apply').disabled"), true);
  assert.equal(decisions.length, 0);
  await window.webContents.executeJavaScript(`document.getElementById('refined').value = ${JSON.stringify(manual)}; document.getElementById('refined').dispatchEvent(new Event('input', {bubbles:true}))`);
  await waitUntil(() => state.refined === manual);
  await window.webContents.executeJavaScript("document.getElementById('refined').value = '😀'.repeat(32769); document.getElementById('refined').dispatchEvent(new Event('input', {bubbles:true}))");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refined').value"), manual);
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('edit-status').textContent.includes('128 KiB')"), true);
  await window.webContents.executeJavaScript("document.dispatchEvent(new KeyboardEvent('keydown', {key:'Enter',ctrlKey:true,isComposing:true,bubbles:true})); document.dispatchEvent(new KeyboardEvent('keydown', {key:'Escape',isComposing:true,bubbles:true})); document.dispatchEvent(new KeyboardEvent('keydown', {key:'Enter',bubbles:true}))");
  assert.equal(decisions.length, 0);
  await publish({ ...state, unchanged: true });
  await waitFor("document.getElementById('edit-status').textContent === ''");
  assert.equal(decisions.length, 0, "An unchanged suggestion also needs an explicit decision.");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('apply').hidden"), false);
  await window.webContents.executeJavaScript("document.dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', ctrlKey: true, bubbles: true}))");
  await waitUntil(() => decisions.length === 1);
  assert.deepEqual(decisions[0], { id: "synthetic-review", action: "apply" });
  decisions = [];
  await publish({ id: "error-review", phase: "failed", original: "Synthetic original", message: "Unavailable" });
  await waitFor("document.getElementById('review-status').textContent === 'Unavailable'");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('apply').disabled"), true);
  await window.webContents.executeJavaScript("document.getElementById('apply').click(); document.dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', ctrlKey: true, bubbles: true}))");
  assert.equal(decisions.length, 0);
  await window.webContents.executeJavaScript("document.dispatchEvent(new KeyboardEvent('keydown', {key: 'Escape', bubbles: true}))");
  await waitUntil(() => decisions.length === 1);
  assert.deepEqual(decisions[0], { action: "dismiss" });
  await publish({ id: "pending-review", phase: "applying" });
  await waitFor("document.getElementById('review-status').textContent === 'Updating the original input…'");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refined').value"), "");
  window.setSize(540, 580);
  const configuration = { shortcut: "Control+Alt+R", runtime: "native", python: "python",
    root: "C:\\Synthetic\\backend", settings: "C:\\Synthetic\\provider.json", distribution: "" };
  await publish({ phase: "settings", config: configuration, startup });
  await waitFor("document.getElementById('configuration').hidden === false && !document.getElementById('save-settings').disabled");
  await waitFor("document.getElementById('account-signin').disabled === false");
  assert.equal(await window.webContents.executeJavaScript("document.querySelectorAll('[role=tab]').length"), 2);
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('model-tab').getAttribute('aria-selected')"), "true");
  assert.deepEqual(await window.webContents.executeJavaScript("Array.from(document.getElementById('model-provider').options, option => option.value)"),
    ["openai_chatgpt", "openai_api", "openrouter", "openai_compatible", "anthropic"]);
  assert.equal(await window.webContents.executeJavaScript("document.querySelector('[name=root]').checkVisibility()"), false);
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('model-name').value"), "gpt-6-luna");
  await window.webContents.executeJavaScript("document.getElementById('account-signin').click()");
  await waitFor("document.getElementById('account-status').textContent.includes('Using ChatGPT plan') && !document.getElementById('account-signin').disabled");
  assert.equal(await window.webContents.executeJavaScript("document.querySelectorAll('img').length"), 0);
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('model-status').textContent.includes('Codex CLI refinement was removed')"), true);
  assert.equal(modelSaves.length, 0);
  await window.webContents.executeJavaScript("document.getElementById('save-settings').click()");
  await waitUntil(() => modelSaves.length === 1);
  await waitFor("document.getElementById('model-status').textContent.includes('saved') && !document.getElementById('save-settings').disabled");
  assert.deepEqual(modelSaves[0].settings, modelState.settings);
  assert.equal(saved, undefined, "Saving a provider must not submit companion or refinement settings.");
  await window.webContents.executeJavaScript("document.getElementById('model-tab').focus(); document.getElementById('model-tab').dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowRight',bubbles:true}))");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refine-tab').getAttribute('aria-selected')"), "true");
  assert.equal(await window.webContents.executeJavaScript("document.activeElement.id"), "refine-tab");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('start-at-login').checked"), false);
  await window.webContents.executeJavaScript("document.getElementById('start-at-login').click()");
  await waitFor("!document.getElementById('start-at-login').disabled && document.getElementById('start-at-login').checked");
  assert.deepEqual(startupCalls, [{ enabled: true }]);
  assert.equal(saved, undefined, "Startup saves independently of backend and refinement settings.");
  assert.equal(modelSaves.length, 1);
  await window.webContents.executeJavaScript("document.getElementById('model-tab').click(); document.getElementById('refine-tab').click()");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('start-at-login').checked"), true);
  failStartup = true;
  await window.webContents.executeJavaScript("document.getElementById('start-at-login').click()");
  await waitFor("document.getElementById('startup-status').textContent.includes('failed')");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('start-at-login').checked"), true, "Failed writes must restore the confirmed system state.");
  failStartup = false;
  await window.webContents.executeJavaScript("document.getElementById('start-at-login').click()");
  await waitFor("!document.getElementById('start-at-login').disabled && !document.getElementById('start-at-login').checked");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refine-translate').checked"), false);
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refine-language').disabled"), true);
  await window.webContents.executeJavaScript("document.getElementById('refine-translate').click(); document.getElementById('refine-language').value='zh-CN'; document.getElementById('refine-style').value='professional'; document.querySelector('[name=shortcut]').value='Control+Shift+Alt+R'");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refine-language').disabled"), false);
  await window.webContents.executeJavaScript("document.getElementById('model-tab').click(); document.getElementById('refine-tab').click()");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refine-language').value"), "zh-CN");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refine-style').value"), "professional");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('advanced-settings').open"), false);
  await window.webContents.executeJavaScript("document.getElementById('save-settings').click()");
  await waitUntil(() => saved !== undefined);
  const refinement = { translate: true, target_language: "zh-CN", style: "professional" };
  assert.deepEqual(saved, { ...configuration, shortcut: "Control+Shift+Alt+R", refinement }, "Refinement preferences must preserve all collapsed runtime values.");
  assert.equal(modelSaves.length, 1);
  const output = path.resolve(__dirname, "../../../data/electron-smoke");
  await fs.mkdir(output, { recursive: true });
  await window.webContents.executeJavaScript("document.getElementById('settings-content').scrollTop = 0");
  await screenshot(output, "refine-settings.png");
  saved = undefined;
  await window.webContents.executeJavaScript("document.querySelector('[name=python]').value = ''; document.getElementById('save-settings').click()");
  await waitFor("document.getElementById('advanced-settings').open === true");
  assert.equal(saved, undefined, "Invalid hidden runtime values must not be saved.");
  assert.equal(await window.webContents.executeJavaScript("document.activeElement.name"), "python");
  await window.webContents.executeJavaScript("document.querySelector('[name=python]').value = 'python'; document.getElementById('check').scrollIntoView({block:'nearest'}); document.getElementById('check').click()");
  await waitFor("document.getElementById('config-status').textContent.includes('Python could not start')");
  assert.equal(checkedConfig.runtime, "native"); assert.equal(saved, undefined);
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('check').disabled"), false);
  await window.webContents.executeJavaScript("document.querySelector('[name=runtime]').value='wsl'; document.querySelector('[name=runtime]').dispatchEvent(new Event('change')); document.querySelector('[name=distribution]').value='Synthetic Ubuntu'; document.querySelector('[name=root]').value='/synthetic/backend'; document.querySelector('[name=settings]').value='/synthetic/provider.json'; document.getElementById('check').click()");
  await waitFor("document.getElementById('config-status').textContent.includes('prerequisites are ready')");
  assert.equal(checkedConfig.runtime, "wsl"); assert.equal(checkedConfig.distribution, "Synthetic Ubuntu");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('distribution-label').hidden"), false);
  await window.webContents.executeJavaScript("document.getElementById('advanced-settings').open=false; document.getElementById('save-settings').click()");
  await waitUntil(() => saved !== undefined);
  assert.equal(saved.runtime, "wsl"); assert.equal(saved.distribution, "Synthetic Ubuntu");
  assert.equal(saved.root, "/synthetic/backend"); assert.equal(saved.settings, "/synthetic/provider.json");
  assert.deepEqual(saved.refinement, refinement);
  await window.webContents.executeJavaScript("document.getElementById('model-tab').click()");
  for (const provider of ["openai_api", "openrouter", "openai_compatible", "anthropic"]) {
    const before = modelSaves.length;
    await window.webContents.executeJavaScript(`document.getElementById('model-provider').value=${JSON.stringify(provider)}; document.getElementById('model-provider').dispatchEvent(new Event('change')); document.getElementById('model-name').value='synthetic/model';`);
    if (["openai_compatible", "anthropic"].includes(provider)) await window.webContents.executeJavaScript("document.getElementById('model-base-url').value='https://synthetic.example.invalid/v1'; document.getElementById('model-base-url').dispatchEvent(new Event('input'))");
    assert.equal(await window.webContents.executeJavaScript("document.getElementById('chatgpt-connection').hidden"), true);
    assert.equal(await window.webContents.executeJavaScript("document.getElementById('api-connection').hidden"), false);
    await window.webContents.executeJavaScript("document.getElementById('model-api-key').value='synthetic-only-key'; document.getElementById('save-settings').click()");
    await waitUntil(() => modelSaves.length === before + 1);
    await waitFor("document.getElementById('model-api-key').value === '' && !document.getElementById('save-settings').disabled");
    assert.equal(modelSaves.at(-1).settings.provider, provider);
    assert.equal(modelSaves.at(-1).api_key, "synthetic-only-key");
    assert.equal(await window.webContents.executeJavaScript("document.getElementById('model-api-key').placeholder.includes('Saved key')"), true);
  }
  await window.webContents.executeJavaScript("document.getElementById('model-base-url').value='https://different.example.invalid/v1'; document.getElementById('model-base-url').dispatchEvent(new Event('input'))");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('model-api-key').placeholder.includes('Saved key')"), false);
  await window.webContents.executeJavaScript("document.getElementById('model-advanced').open=true; document.getElementById('model-timeout').value='0'; document.getElementById('model-advanced').open=false; document.getElementById('save-settings').click()");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('model-advanced').open"), true);
  assert.equal(modelSaves.length, 5, "Invalid model options must not be saved.");
  await window.webContents.executeJavaScript("document.getElementById('model-timeout').value='60'; document.getElementById('model-advanced').open=false; document.getElementById('settings-content').scrollTop=0");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('config-status').hidden"), true);
  await screenshot(output, "model-provider.png");
  await window.webContents.executeJavaScript("document.getElementById('refine-tab').click(); document.getElementById('start-at-login').scrollIntoView({block:'center'})");
  await screenshot(output, "startup.png");
  window.setSize(420, 400);
  for (const panel of ["model", "refine"]) {
    await window.webContents.executeJavaScript(`document.getElementById('${panel}-tab').click()`);
    assert.equal(await window.webContents.executeJavaScript("document.getElementById('save-settings').getBoundingClientRect().bottom <= innerHeight"), true);
    assert.equal(await window.webContents.executeJavaScript("document.documentElement.scrollWidth <= innerWidth"), true);
    assert.equal(await window.webContents.executeJavaScript("document.getElementById('settings-content').scrollWidth <= document.getElementById('settings-content').clientWidth"), true);
  }
  await publish({ phase: "settings", config: configuration,
    startup: { available: false, enabled: false, message: "Automatic startup is unavailable in this fixture." } });
  await waitFor("!document.getElementById('save-settings').disabled");
  await window.webContents.executeJavaScript("document.getElementById('refine-tab').click()");
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('start-at-login').disabled"), true);
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('startup-status').textContent.includes('unavailable')"), true);
  assert.equal(startupCalls.length, 3, "An unavailable startup control must not write anything.");
  window.setSize(REVIEW_SIZE.width, REVIEW_SIZE.height);
  await publish({ phase: "welcome", shortcut: "Control+Shift+Alt+R" });
  await waitFor("!document.getElementById('shortcut-guide').hidden");
  assert.deepEqual(await window.webContents.executeJavaScript("[...document.querySelectorAll('#shortcut-keys kbd')].map(key => key.textContent)"),
    ["Ctrl", "Shift", "Alt", "R"]);
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('review').hidden"), true);
  await screenshot(output, "shortcut-guide.png");

  const trayFile = path.join(__dirname, "renderer/tray.html");
  const trayUrl = pathToFileURL(trayFile).href;
  const trayActions = [];
  trayWindow = new BrowserWindow({ width: 230, height: 152, show: false, frame: false, transparent: true,
    webPreferences: securePreferences(path.join(__dirname, "tray-preload.js")) });
  ipcMain.handle("companion:tray-action", (event, action) => {
    if (!trustedSender(event, trayWindow, trayUrl)) throw new Error("untrusted tray sender");
    trayActions.push(action);
  });
  await trayWindow.loadFile(trayFile);
  trayWindow.show();
  await trayWindow.webContents.executeJavaScript("document.querySelector('[data-action=settings]').focus()");
  await trayWindow.webContents.executeJavaScript("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
  await fs.writeFile(path.join(output, "tray-menu.png"), (await trayWindow.capturePage()).toPNG());
  assert.equal(await trayWindow.webContents.executeJavaScript("typeof window.companion"), "undefined");
  assert.equal(await trayWindow.webContents.executeJavaScript("document.documentElement.scrollHeight <= innerHeight"), true);
  await trayWindow.webContents.executeJavaScript(`document.dispatchEvent(new KeyboardEvent('keydown', {key: 'ArrowDown'}));
    document.activeElement.click(); document.dispatchEvent(new KeyboardEvent('keydown', {key: 'Escape'}));`);
  await waitUntil(() => trayActions.length === 2);
  assert.deepEqual(trayActions, ["help", "dismiss"]);
  trayWindow.destroy(); trayWindow = undefined;

  await publish({ id: "preview", phase: "ready", original: "Can you helps me with this function?",
    refined: "Could you help me simplify this function while keeping the behavior the same?" });
  await waitFor("document.getElementById('refined').value.includes('simplify this function')");
  await waitFor("document.getElementById('apply').hasAttribute('data-lens-ready')");
  const compact = await reviewLayout();
  assertSplitApply(compact);
  assert.equal(compact.apply.width, 74);
  assert.equal(compact.editorHeight, 2 * compact.lineHeight);
  assert.equal(compact.editorScrollHeight, compact.editorHeight, "Two lines should fit without scrolling.");
  await window.webContents.executeJavaScript("Promise.all(document.getAnimations().map(animation => animation.finished.catch(() => {})))");
  await screenshot(output, "card.png");
  await window.webContents.executeJavaScript(`document.getElementById('review').style.background =
    'repeating-linear-gradient(135deg, #e79fb4 0 6px, #cdddeb 6px 12px)'`);
  const rimOn = await screenshot(output, "review-rim-on.png");
  await window.webContents.executeJavaScript("document.getElementById('apply').removeAttribute('data-lens-ready')");
  const rimOff = await screenshot(output, "review-rim-off.png");
  await window.webContents.executeJavaScript(`document.getElementById('review').style.removeProperty('background');
    document.getElementById('apply').setAttribute('data-lens-ready', '');`);
  const rimBounds = { x: compact.apply.left + 3, y: compact.apply.top + 3, width: 14, height: 24 };
  const rimOnPixels = rimOn.crop(rimBounds).toBitmap();
  const rimOffPixels = rimOff.crop(rimBounds).toBitmap();
  assert.ok(rimOnPixels.length > 0 && rimOnPixels.length === rimOffPixels.length &&
    rimOnPixels.some((color, index) => Math.abs(color - rimOffPixels[index]) >= 10),
    "The production filter bends the backdrop at the edge of Apply.");
  const fullLine = await window.webContents.executeJavaScript(`(() => {
    const editor = document.getElementById('refined');
    const style = getComputedStyle(editor);
    const canvas = document.createElement('canvas').getContext('2d');
    canvas.font = style.font;
    const available = editor.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
    return 'W'.repeat(Math.floor(available / canvas.measureText('W').width));
  })()`);
  await publish({ ...state, refined: `${fullLine}\nShort last line.` });
  await waitFor("document.getElementById('refined').value.endsWith('Short last line.')");
  const twoLines = await reviewLayout();
  assertSplitApply(twoLines);
  assert.equal(twoLines.editorHeight, 2 * twoLines.lineHeight);
  assert.equal(twoLines.editorScrollHeight, twoLines.editorHeight);
  assert.equal(await window.webContents.executeJavaScript(
    `document.elementFromPoint(${twoLines.apply.left - 1}, ${twoLines.editor.top + twoLines.lineHeight / 2}).id`
  ), "refined", "Text immediately left of the divider must remain editable.");
  await publish({ ...state, refined: fullLine });
  await waitFor(`document.getElementById('refined').value === ${JSON.stringify(fullLine)}`);
  const full = await reviewLayout();
  assertSplitApply(full);
  assert.equal(full.editorHeight, full.lineHeight, "A full line fits next to the button.");
  await publish({ ...state, refined: "First line\nSecond line\nThird line\nFourth line" });
  await waitFor("document.getElementById('refined').value.endsWith('Fourth line')");
  const long = await reviewLayout();
  assertSplitApply(long);
  assert.ok(long.editorScrollHeight > long.editorHeight, "Long suggestions remain scrollable.");
  assert.ok(long.apply.bottom <= long.review.bottom, "Apply stays within the compact review when the editor scrolls.");
  assert.equal(await window.webContents.executeJavaScript(`(() => {
    const editor = document.getElementById('refined');
    editor.scrollTop = editor.scrollHeight;
    return editor.scrollTop > 0;
  })()`), true);
  const scrollTop = await window.webContents.executeJavaScript("document.getElementById('refined').scrollTop");
  window.setSize(512, REVIEW_SIZE.height);
  await waitFor("innerWidth === 512");
  assertSplitApply(await reviewLayout());
  assert.equal(await window.webContents.executeJavaScript("document.getElementById('refined').scrollTop"), scrollTop,
    "Resizing must keep the editor's scroll position.");
  assert.equal(errors, 0);
  process.stdout.write("Electron renderer smoke passed: sandbox, literal text, choices, two settings tabs, independent startup toggle and failure recovery, provider migration and all provider forms, private API key entry, refinement preferences, preserved runtime values, hidden-field validation, backend checks, visible Save at small sizes, unchanged/error states, and text cleanup.\n");
  window.destroy(); app.quit();
}).catch((error) => {
  // This harness handles synthetic fixtures only, so its assertions are safe to
  // report. Production provider/native diagnostics remain suppressed.
  process.stderr.write(`Electron renderer smoke failed: ${error.stack}\n`);
  window?.destroy(); other?.destroy(); trayWindow?.destroy(); app.exit(1);
});

app.on("will-quit", () => {
  // Chromium can still hold its temporary cache open during Windows shutdown.
  // Cleanup must not turn a completed test into an uncaught-error dialog.
  try { syncFs.rmSync(userData, { recursive: true, force: true, maxRetries: 3, retryDelay: 50 }); }
  catch (error) { if (!["EPERM", "EBUSY", "ENOTEMPTY"].includes(error.code)) throw error; }
});
