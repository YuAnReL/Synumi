"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");

const rendererSource = (name) => fs.readFileSync(path.join(__dirname, "../renderer", name), "utf8");
const bridge = rendererSource("tauri-bridge.js");

function loadLocale(window, document, languages = ["en-US"]) {
  const context = { window, document, navigator: { languages } };
  vm.runInNewContext(rendererSource("messages.js"), context);
  vm.runInNewContext(rendererSource("i18n.js"), context);
}

test("the renderer can read states and send explicit review decisions through a limited IPC bridge", async () => {
  let notify, notifyWorkArea, state = { phase: "paused" }, subscribed = false, release;
  const requests = [];
  const window = { __TAURI__: {
    core: { invoke: async (command, value) => {
      assert.equal(subscribed, true);
      requests.push([command, value && JSON.parse(JSON.stringify(value))]);
      return state;
    } },
    event: { listen: (name, handler) => {
      if (name === "review-work-area-changed") {
        notifyWorkArea = handler;
        return Promise.resolve(() => {});
      }
      assert.equal(name, "review-changed");
      notify = handler;
      return new Promise((resolve) => { release = () => { subscribed = true; resolve(() => {}); }; });
    } },
  } };
  vm.runInNewContext(bridge, { window });
  const delivered = new Promise((resolve) => window.companion.onState(resolve));
  const initial = window.companion.state();
  assert.deepEqual(requests, []);
  release();
  assert.deepEqual(await initial, { phase: "paused" });
  state = { phase: "ready", id: 17, refined: "A preview suggestion" };
  notify({ payload: { phase: "ignored" } });
  assert.deepEqual(await delivered, state);
  await window.companion.edit(17, "An edited suggestion");
  await window.companion.resize(17, 52);
  await window.companion.decide(17, "apply", "Final wording");
  await window.companion.dismiss();
  await window.companion.drag(17);
  await window.companion.drag();
  const workArea = new Promise((resolve) => window.companion.onWorkArea(resolve));
  notifyWorkArea({ payload: { id: 17, max_height: 600 } });
  assert.deepEqual(await workArea, { id: 17, max_height: 600 });
  assert.deepEqual(requests, [["review_state", undefined], ["review_state", undefined],
    ["review_edit", { id: 17, text: "An edited suggestion" }], ["review_resize", { id: 17, height: 52 }],
    ["review_decision", { id: 17, action: "apply", text: "Final wording" }], ["review_dismiss", undefined],
    ["popup_drag", { id: 17 }], ["popup_drag", {}]]);
  assert.deepEqual(Object.keys(window.companion).sort(), ["decide", "dismiss", "drag", "edit", "onState", "onWorkArea", "resize", "state"]);
});

test("the setup recordings are encoded to loop in all three languages", () => {
  const infiniteLoop = Buffer.from("\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00", "latin1");
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const gif = fs.readFileSync(path.join(__dirname, "../renderer", `guide-setup-${locale}.gif`));
    assert.equal(gif.toString("ascii", 0, 6), "GIF89a");
    assert.ok(gif.includes(infiniteLoop), `${locale} recording must loop`);
  }
});

test("the guide selects the localized recording on entry and unloads it when leaving setup", async () => {
  const guideMarkup = rendererSource("index.html").match(/<ul class="guide-workflows"[^>]*>([\s\S]*?)<\/ul>/)[1];
  const workflowLabels = [...guideMarkup.matchAll(/data-i18n="([^"]+)"/g)].map(([, key]) => key);
  assert.deepEqual(workflowLabels, [
    "guideDraftTitle", "guideDraft", "guideSelectionTitle", "guideSelection", "guideClipboardTitle", "guideClipboard",
  ]);
  const requests = [];
  const nodes = new Map();
  let render, renderInitial, focused;
  class Element extends EventTarget {
    attributes = new Map();
    style = {};
    setAttribute(name, value) { this.attributes.set(name, value); }
    getAttribute(name) { return this.attributes.get(name) ?? null; }
    removeAttribute(name) { this.attributes.delete(name); }
    focus() { focused = this; }
    replaceChildren(...children) {
      this.textContent = children.map((child) => child.textContent).join(" ");
    }
  }

  const document = new EventTarget();
  document.documentElement = { lang: "en" };
  document.querySelectorAll = () => [];
  document.getElementById = (id) => {
    if (!nodes.has(id)) nodes.set(id, new Element());
    return nodes.get(id);
  };
  document.createElement = () => new Element();
  const state = { phase: "welcome", platform: "windows", shortcut: "Ctrl+Shift+F8" };
  const window = Object.assign(new EventTarget(), { companion: {
    onState: (callback) => { render = callback; },
    state: () => new Promise((resolve) => { renderInitial = resolve; }),
    onWorkArea: () => {},
    drag: async (id) => { assert.equal(id, undefined); requests.push("drag"); },
    dismiss: () => {
      requests.push("dismiss");
      render({ phase: "paused", ui_language: document.documentElement.lang });
    },
  } });
  loadLocale(window, document);
  const renderer = rendererSource("renderer.js");
  vm.runInNewContext(renderer, {
    window, document, CSS: { supports: () => false },
    ResizeObserver: class { observe() {} },
  });

  renderInitial(state);
  await Promise.resolve();
  const guide = nodes.get("shortcut-guide");
  assert.equal(guide.hidden, false);
  assert.equal(nodes.get("review").hidden, true);
  assert.equal(focused, guide);
  assert.equal(nodes.get("guide-setup").hidden, false);
  assert.equal(nodes.get("guide-shortcuts").hidden, true);
  assert.equal(nodes.get("guide-next").hidden, false);
  assert.equal(nodes.get("guide-back").hidden, true);
  assert.equal(nodes.get("guide-done").hidden, true);
  assert.equal(nodes.get("guide-accessibility").hidden, true);
  assert.equal(nodes.get("guide-progress").textContent, "1 of 2");
  assert.match(nodes.get("guide-settings-location").textContent, /notification area/);
  const recording = nodes.get("guide-recording");
  const motion = nodes.get("guide-recording-motion");
  assert.equal(recording.getAttribute("src"), "guide-setup-en.webp");
  assert.equal(motion.getAttribute("srcset"), "guide-setup-en.gif");

  nodes.get("guide-next").dispatchEvent(new Event("click"));
  assert.equal(recording.getAttribute("src"), null);
  assert.equal(motion.getAttribute("srcset"), null);
  assert.equal(nodes.get("guide-setup").hidden, true);
  assert.equal(nodes.get("guide-shortcuts").hidden, false);
  assert.equal(nodes.get("guide-next").hidden, true);
  assert.equal(nodes.get("guide-back").hidden, false);
  assert.equal(nodes.get("guide-done").hidden, false);
  assert.equal(nodes.get("guide-progress").textContent, "2 of 2");
  assert.equal(focused, nodes.get("shortcut-title"));
  assert.equal(nodes.get("shortcut-keys").textContent, "Ctrl + Shift + F8");
  render({ ...state, ui_language: "zh-CN" });
  assert.equal(nodes.get("guide-shortcuts").hidden, false);
  assert.equal(nodes.get("guide-progress").textContent, "第 2 页 / 共 2 页");

  nodes.get("guide-back").dispatchEvent(new Event("click"));
  assert.equal(nodes.get("guide-setup").hidden, false);
  assert.equal(nodes.get("guide-shortcuts").hidden, true);
  assert.equal(focused, nodes.get("guide-setup-title"));
  assert.equal(recording.getAttribute("src"), "guide-setup-zh-CN.webp");
  assert.equal(motion.getAttribute("srcset"), "guide-setup-zh-CN.gif");
  render({ ...state, ui_language: "zh-TW" });
  assert.equal(recording.getAttribute("src"), "guide-setup-zh-TW.webp");
  assert.equal(motion.getAttribute("srcset"), "guide-setup-zh-TW.gif");

  const titleBar = nodes.get("guide-drag");
  const drag = Object.assign(new Event("mousedown", { cancelable: true }), { button: 0 });
  titleBar.dispatchEvent(drag);
  assert.equal(drag.defaultPrevented, true);
  nodes.get("guide-close").dispatchEvent(new Event("click"));
  assert.equal(guide.hidden, true);
  assert.equal(recording.getAttribute("src"), null);
  assert.equal(motion.getAttribute("srcset"), null);
  titleBar.dispatchEvent(drag);
  render({ ...state, platform: "macos", shortcut: "Super+Alt+Shift+Space" });
  assert.equal(nodes.get("guide-setup").hidden, false);
  assert.equal(nodes.get("guide-accessibility").hidden, false);
  assert.match(nodes.get("guide-settings-location").textContent, /menu bar/);
  nodes.get("guide-next").dispatchEvent(new Event("click"));
  assert.equal(nodes.get("shortcut-keys").textContent, "⌘ + ⌥ + ⇧ + Space");
  nodes.get("guide-done").dispatchEvent(new Event("click"));
  assert.equal(guide.hidden, true);
  render(state);
  assert.equal(nodes.get("guide-setup").hidden, false);
  const escape = new Event("keydown", { cancelable: true });
  escape.key = "Escape";
  document.dispatchEvent(escape);
  assert.equal(guide.hidden, true);
  assert.equal(nodes.get("review").hidden, false);
  assert.deepEqual(requests, ["drag", "dismiss", "dismiss", "dismiss"]);
  render({ phase: "setup-error", message_key: "verifyFailed", ui_language: "zh-TW" });
  assert.equal(document.documentElement.lang, "zh-TW");
  assert.equal(nodes.get("review-status").textContent, window.synumiMessages["zh-TW"].verifyFailed);
  render({ phase: "setup-error", message_key: "workflowDocumentInvalid", document_number: 2, ui_language: "zh-TW" });
  assert.equal(nodes.get("review-status").textContent, "#2 · " + window.synumiMessages["zh-TW"].workflowDocumentInvalid);
});

function reviewFixture({ copy } = {}) {
  const document = new EventTarget();
  const nodes = new Map(), decisions = [], edits = [], sizes = [], drags = [];
  class Element extends EventTarget {
    attributes = new Map();
    style = {};
    setAttribute(name, value) { this.attributes.set(name, value); }
    focus() {}
    select() { this.selected = true; }
  }
  document.documentElement = {};
  document.querySelectorAll = () => [];
  document.getElementById = (id) => {
    if (!nodes.has(id)) nodes.set(id, new Element());
    return nodes.get(id);
  };
  let render, measure, workArea;
  const window = Object.assign(new EventTarget(), { companion: {
    onState: (callback) => { render = callback; }, state: async () => ({ phase: "paused" }),
    onWorkArea: (callback) => { workArea = callback; },
    decide: async (...args) => { decisions.push(args); return true; },
    drag: async (id) => { drags.push(id); },
    edit: async (...args) => { edits.push(args); },
    resize: async (...args) => { sizes.push(args); },
  } });
  loadLocale(window, document);
  vm.runInNewContext(rendererSource("renderer.js"), {
    window, document, TextEncoder, CSS: { supports: () => false },
    ResizeObserver: class { constructor(callback) { measure = callback; } observe() {} },
    navigator: { clipboard: { writeText: copy } },
  });
  const enter = (type, options = {}) => {
    const event = Object.assign(new Event(type, { cancelable: true }), { key: "Enter", ...options });
    document.dispatchEvent(event);
    return event.defaultPrevented;
  };
  return { window, nodes, render, enter, decisions, edits, measure, sizes, drags,
    workArea: (value) => workArea(value) };
}

test("the waiting status and grip move the active review without taking editor clicks", async () => {
  const { nodes, render, drags, decisions } = reviewFixture();
  await Promise.resolve();
  const grip = nodes.get("review-drag");
  const press = (node, button = 0) => {
    const event = Object.assign(new Event("mousedown", { cancelable: true }), { button });
    node.dispatchEvent(event);
    return event.defaultPrevented;
  };
  assert.equal(grip.hidden, true);
  assert.equal(press(grip), false);
  render({ phase: "refining", id: 17 });
  assert.equal(grip.hidden, false);
  assert.equal(press(grip, 2), false);
  assert.equal(press(grip), true);
  assert.equal(press(nodes.get("review-status"), 2), false);
  assert.equal(press(nodes.get("review-status")), true);
  render({ phase: "refining", id: 17, preview: "Partial", max_height: 700 });
  assert.equal(press(nodes.get("review-status")), false);
  assert.equal(press(nodes.get("refined")), false);
  render({ phase: "ready", id: 17, refined: "A suggestion", max_height: 700 });
  assert.equal(press(nodes.get("refined")), false);
  assert.equal(press(nodes.get("apply")), false);
  assert.equal(press(grip), true);
  render({ phase: "applying", id: 17 });
  assert.equal(grip.hidden, true);
  assert.equal(press(grip), false);
  assert.deepEqual(drags, [17, 17, 17]);
  assert.deepEqual(decisions, []);
});

test("ready reviews request their measured height as suggestions grow and shrink", async () => {
  const { nodes, render, measure, sizes, workArea } = reviewFixture();
  await Promise.resolve();
  const review = nodes.get("review");
  const editor = nodes.get("refined");
  let height = 88;
  review.getBoundingClientRect = () => ({ height });
  render({ phase: "refining", id: 17 });
  measure();
  assert.deepEqual(sizes, []);

  render({ phase: "ready", id: 17, refined: "A long suggestion.\n".repeat(12), max_height: 700 });
  assert.equal(review.style.maxHeight, "700px");
  height = 333.5;
  measure();
  editor.value = "Shortened.";
  editor.dispatchEvent(new Event("input"));
  workArea({ id: 18, max_height: 600 });
  assert.equal(review.style.maxHeight, "700px");
  workArea({ id: 17, max_height: 500 });
  assert.equal(review.style.maxHeight, "500px");
  assert.equal(editor.value, "Shortened.");
  height = 52;
  measure();
  render({ phase: "paused" });
  assert.equal(review.style.maxHeight, "");
  measure();
  assert.deepEqual(sizes, [[17, 334], [17, 52]]);
});

test("streamed suggestions grow before Apply can be used and clear on failure", async () => {
  const { nodes, render, enter, decisions, edits, measure, sizes } = reviewFixture();
  await Promise.resolve();
  const editor = nodes.get("refined");
  const action = nodes.get("apply");
  nodes.get("review").getBoundingClientRect = () => ({ height: 100 });
  const streaming = { id: 17, phase: "refining", max_height: 600, preview: "<draft> I have" };
  render(streaming);
  assert.equal(editor.hidden, false);
  assert.equal(editor.value, streaming.preview);
  assert.equal(editor.attributes.get("aria-label"), "Refinement preview");
  assert.equal(editor.readOnly, true);
  assert.equal(action.disabled, true);
  action.dispatchEvent(new Event("click"));
  editor.dispatchEvent(new Event("input"));
  assert.equal(enter("keydown"), false);
  assert.deepEqual(decisions, []);
  assert.deepEqual(edits, []);
  render({ ...streaming, preview: "<draft> I have a question." });
  assert.equal(editor.value, "<draft> I have a question.");
  measure();
  assert.deepEqual(sizes, [[17, 100]]);

  render({ ...streaming, phase: "ready", refined: "<draft> I have a question." });
  assert.equal(editor.readOnly, false);
  assert.equal(action.disabled, false);
  assert.equal(enter("keyup"), false);
  assert.deepEqual(decisions, []);
  enter("keydown");
  enter("keyup");
  assert.deepEqual(decisions, [[17, "apply", undefined]]);

  editor.value = "Local edit after validation.";
  await Promise.resolve();
  editor.dispatchEvent(new Event("input"));
  render({ ...streaming, phase: "ready", refined: "An older host snapshot." });
  assert.equal(editor.value, "Local edit after validation.");

  render({ ...streaming, id: 18 });
  render({ phase: "setup-error", message_key: "refinementFailed" });
  assert.equal(editor.hidden, true);
  assert.equal(editor.value, "");
  assert.equal(action.disabled, true);
});

test("Enter applies a ready review on release and Shift+Enter remains available for editing", async () => {
  const { nodes, render, enter, decisions, edits } = reviewFixture();
  await Promise.resolve();
  const state = { phase: "ready", id: 17, refined: "Better wording." };
  render({ ...state, phase: "refining" });
  assert.equal(enter("keydown"), false);
  render(state);
  assert.equal(enter("keydown", { repeat: true }), true);
  assert.equal(enter("keyup"), false);
  assert.equal(enter("keydown", { isComposing: true }), false);
  assert.equal(enter("keydown", { keyCode: 229 }), false);
  assert.equal(enter("keyup"), false);
  assert.equal(enter("keydown", { shiftKey: true }), false);
  assert.equal(enter("keyup", { shiftKey: true }), false);
  assert.deepEqual(decisions, []);

  const editor = nodes.get("refined");
  editor.value = "Edited wording.\nA new line.";
  editor.dispatchEvent(new Event("input"));
  assert.deepEqual(edits, [[17, editor.value]]);
  assert.equal(enter("keydown"), true);
  assert.equal(enter("keydown", { repeat: true }), true);
  assert.deepEqual(decisions, []);
  assert.equal(enter("keyup"), true);
  assert.equal(enter("keyup"), false);
  assert.deepEqual(decisions, [[17, "apply", editor.value]]);
});

test("Enter requires a fresh press after focus loss or a change of review", async () => {
  const { window, render, enter, decisions } = reviewFixture();
  await Promise.resolve();
  const state = { phase: "ready", id: 17, refined: "Better wording." };
  render(state);
  enter("keydown");
  window.dispatchEvent(new Event("blur"));
  assert.equal(enter("keyup"), false);
  enter("keydown");
  render({ ...state, id: 18 });
  assert.equal(enter("keyup"), false);
  assert.deepEqual(decisions, []);

  assert.equal(enter("keydown", { ctrlKey: true }), true);
  assert.equal(enter("keyup", { ctrlKey: true }), true);
  assert.deepEqual(decisions, [[18, "apply", undefined]]);
});

test("copy-only review closes after Enter copies, and stays open if copying fails", async () => {
  const copies = [];
  let rejectCopy = false;
  const { nodes, render, enter, decisions } = reviewFixture({ copy: async (value) => {
    if (rejectCopy) throw Error("clipboard unavailable");
    copies.push(value);
  } });
  await Promise.resolve();
  const state = { phase: "ready", id: 1, refined: "Better wording.", copy_only: true };
  render(state);
  const action = nodes.get("apply");
  assert.equal(action.attributes.get("aria-label"), "Copy suggestion");
  enter("keydown");
  assert.deepEqual(copies, []);
  enter("keyup");
  await new Promise(setImmediate);
  assert.deepEqual(copies, ["Better wording."]);
  assert.deepEqual(decisions, [[1, "keep"]]);

  render({ ...state, id: 2 });
  rejectCopy = true;
  action.dispatchEvent(new Event("click"));
  await new Promise(setImmediate);
  assert.equal(nodes.get("refined").hidden, false);
  assert.equal(nodes.get("refined").selected, true);
  assert.equal(nodes.get("edit-status").textContent, "Press Ctrl+C to copy the selected suggestion.");
  assert.deepEqual(decisions, [[1, "keep"]]);

  render({ ...state, id: 3, copy_only: false });
  action.dispatchEvent(new Event("click"));
  await new Promise(setImmediate);
  assert.deepEqual(decisions, [[1, "keep"], [3, "apply", undefined]]);
});

test("macOS copy-only review sends edited text to the native clipboard without applying", async () => {
  const { nodes, render, enter, decisions } = reviewFixture();
  await new Promise(resolve => setImmediate(resolve));
  render({ phase: "ready", id: 41, refined: "A suggestion.", copy_only: true,
    clipboard: true, native_clipboard: true, platform: "macos" });
  const editor = nodes.get("refined");
  editor.value = "An edited suggestion.";
  editor.dispatchEvent(new Event("input"));
  enter("keydown");
  assert.deepEqual(decisions, []);
  enter("keyup");
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(decisions, [[41, "copy", "An edited suggestion."]]);
});

test("a delayed clipboard write cannot close a newer review", async () => {
  let copied;
  const { nodes, render, enter, decisions } = reviewFixture({
    copy: () => new Promise((resolve) => { copied = resolve; }),
  });
  await Promise.resolve();
  const review = { phase: "ready", id: 5, refined: "First suggestion.", copy_only: true };
  render(review);
  enter("keydown");
  enter("keyup");
  assert.equal(nodes.get("apply").disabled, true);
  assert.deepEqual(decisions, []);

  render({ ...review, id: 6, refined: "New suggestion." });
  copied();
  await new Promise(setImmediate);
  assert.deepEqual(decisions, []);
  assert.equal(nodes.get("refined").value, "New suggestion.");
});

test("shortcut clipboard review streams read-only text and then copies the edited suggestion", async () => {
  const copies = [];
  const { nodes, render, enter, decisions, edits } = reviewFixture({ copy: async (text) => {
    copies.push(text);
  } });
  await Promise.resolve();
  const clipboard = { id: 17, clipboard: true, copy_only: true, original: "<draft> I has a question." };
  const editor = nodes.get("refined");
  const action = nodes.get("apply");
  render({ ...clipboard, phase: "refining" });
  assert.equal(action.hidden, true);
  render({ ...clipboard, phase: "refining", preview: "<draft> I have" });
  assert.equal(editor.value, "<draft> I have");
  assert.equal(editor.readOnly, true);
  assert.equal(editor.attributes.get("aria-label"), "Refinement preview");
  assert.equal(editor.attributes.get("placeholder"), "");
  assert.equal(action.disabled, true);
  enter("keydown");
  enter("keyup");
  await new Promise(setImmediate);
  assert.deepEqual(decisions, []);
  assert.deepEqual(copies, []);
  assert.deepEqual(edits, []);

  render({ ...clipboard, phase: "ready", refined: "<draft> I have a question." });
  assert.equal(action.attributes.get("aria-label"), "Copy suggestion");
  assert.equal(editor.readOnly, false);
  editor.value = "<draft> I have another question.";
  editor.dispatchEvent(new Event("input"));
  action.dispatchEvent(new Event("click"));
  await new Promise(setImmediate);
  assert.deepEqual(decisions, [[17, "keep"]]);
  assert.deepEqual(copies, [editor.value]);
});

test("every interface language covers all English message keys and the embedded HTML labels", () => {
  const window = {};
  loadLocale(window, {});
  const catalogs = window.synumiMessages;
  const supported = ["en", "zh-CN", "zh-TW"];
  assert.deepEqual(Object.keys(window.synumiLocale.languages), supported);
  assert.deepEqual(Object.keys(catalogs), supported);
  const keys = Object.keys(catalogs.en).sort();
  for (const [code, messages] of Object.entries(catalogs)) {
    assert.deepEqual(Object.keys(messages).sort(), keys, code);
    assert.ok(Object.values(messages).every((message) => typeof message === "string" && message.trim()), code);
  }
  for (const page of ["index.html", "settings.html", "tray.html", "launcher.html", "input-form.html", "screenshot.html"]) {
    for (const [, key] of rendererSource(page).matchAll(/data-i18n(?:-[a-z-]+)?="([^"]+)"/g)) {
      assert.ok(Object.hasOwn(catalogs.en, key), key);
    }
  }
});

test("system language recognizes regional and script variants and falls back to English", () => {
  for (const [languages, expected] of [
    [["zh-Hant"], "zh-TW"], [["zh-Hant-CN"], "zh-TW"], [["zh-HK"], "zh-TW"],
    [["zh-SG"], "zh-CN"], [["zh-Hans-TW"], "zh-CN"], [["en-GB", "zh-TW"], "en"],
    [["ja-JP", "zh-MO"], "zh-TW"], [["ar-EG", "zh-SG"], "zh-CN"], [["de-DE", "fr-FR"], "en"],
  ]) {
    const window = {};
    const document = { documentElement: {}, querySelectorAll: () => [] };
    loadLocale(window, document, languages);
    window.synumiLocale.use("system");
    assert.equal(document.documentElement.lang, expected);
    window.synumiLocale.use("zh-CN");
    assert.equal(document.documentElement.lang, "zh-CN");
    window.synumiLocale.use("ar");
    assert.equal(document.documentElement.lang, expected);
  }
});

function settingsFixture({ savedModel, modelSaveError, testConnection, savedTheme, accountAction, macAction,
  workflow, workflowAction, workflowProfiles } = {}) {
  const nodes = new Map();
  const requests = [];
  let focused;
  class Element extends EventTarget {
    attributes = new Map();
    dataset = {};
    value = "";
    files = [];
    append(...children) { (this.children ??= []).push(...children); }
    setAttribute(name, value) { this.attributes.set(name, value); }
    getAttribute(name) { return this.attributes.get(name); }
    removeAttribute(name) { this.attributes.delete(name); }
    toggleAttribute(name, enabled) {
      if (enabled) this.attributes.set(name, "");
      else this.attributes.delete(name);
    }
    focus() { focused = this; }
    select() { this.focus(); }
    showModal() { this.open = true; }
    close() { this.open = false; }
    querySelectorAll() { return []; }
    replaceChildren(...children) { this.children = children; }
  }
  const byId = (id) => {
    if (!nodes.has(id)) nodes.set(id, Object.assign(new Element(), { id }));
    return nodes.get(id);
  };
  const html = rendererSource("settings.html");
  const declaredIds = new Set(Array.from(html.matchAll(/\bid="([^"]+)"/g), ([, id]) => id));
  const { build } = JSON.parse(fs.readFileSync(path.join(__dirname, "../src-tauri/tauri.conf.json"), "utf8"));
  for (const [, script] of html.matchAll(/<script src="([^"]+)"/g)) {
    assert.ok(build.frontendDist.includes(`../renderer/${script}`), `Missing embedded Settings script: ${script}`);
  }
  const tabIds = Array.from(html.matchAll(/<button\b[^>]*\brole="tab"[^>]*>/g), ([button]) => {
    const id = /\bid="([^"]+)"/.exec(button)[1];
    byId(id).setAttribute("aria-controls", /\baria-controls="([^"]+)"/.exec(button)[1]);
    return id;
  });
  assert.deepEqual(tabIds, ["workflows-tab", "refine-tab", "model-tab"]);
  const [workflowsTab, generalTab, providerTab] = tabIds.map(byId);
  const tabList = new Element();
  tabList.querySelectorAll = () => [workflowsTab, generalTab, providerTab];
  const form = byId("configuration");
  form.querySelector = () => tabList;
  const controls = new Element();
  controls.querySelector = () => new Element();
  const theme = byId("interface-theme");
  const themeOptions = ["system", "light", "dark"].map((value) => Object.assign(new Element(), { value }));
  theme.querySelectorAll = () => themeOptions;
  theme.querySelector = () => themeOptions.find((option) => option.checked);
  theme.disabled = true;

  const general = { ui_language: "en", ui_theme: savedTheme, platform: macAction ? "macos" : "windows" };
  let model = { default_chatgpt_model: "default-model", default_openrouter_model: "openai/gpt-6-luna",
    ...(savedModel ?? { revision: "initial", settings: { provider: "openai_chatgpt", model: "example-model" } }) };
  const window = new EventTarget();
  const tauriEvents = new Map();
  window.__TAURI__ = { core: { invoke: async (_command, { action, value }) => {
    requests.push({ action, value });
    if (action === "workflow_freeze") {
      if (value.shortcut === "Ctrl+Alt+F9") throw "This shortcut is unavailable. Choose another combination.";
      workflow = { ...workflow, ...structuredClone(value), id: value.id ?? "new-workflow",
        builtin: Boolean(value.id && workflow?.builtin), registered: Boolean(value.shortcut) };
      return workflow;
    }
    if (workflow && action.startsWith("workflow_")) {
      if (action === "workflow_list") return [{ ...workflow, name: workflow.workflow.name }];
      if (action === "workflow_read") return structuredClone(workflow);
      if (action === "workflow_profiles") return workflowProfiles?.(value) ?? { default: ["text"], profiles: [] };
      if (action === "workflow_history") return [];
      if (action === "workflow_session_close") return null;
    }
    if (workflowAction && action.startsWith("workflow_")) {
      const reply = await workflowAction(action, value);
      if (reply !== undefined) return reply;
    }
    if (action === "workflow_input_entries") return [
      { id: "focused_text", revision: "builtin", name: "Focused text", kind: "focused_text" },
      { id: "clipboard", revision: "builtin", name: "Clipboard", kind: "clipboard" },
    ];
    if (action === "workflow_input_diagnostic") return null;
    if (action === "language_set") {
      if (value === "zh-CN") throw "Could not save your preferences.";
      general.ui_language = value;
      return value;
    }
    if (action === "theme_set") {
      if (value === "light") throw "Could not save your preferences.";
      general.ui_theme = value;
      return value;
    }
    if (action === "model_save") {
      if (modelSaveError) throw modelSaveError;
      model = { ...model, revision: "saved", settings: value.settings };
      return model;
    }
    if (action === "model_test") return testConnection(value);
    if (action.startsWith("account_") && accountAction) return accountAction(action, value);
    if (macAction && /^(accessibility|startup)_/.test(action)) return macAction(action, value);
    return { general_get: general, model_get: model,
      launcher_shortcut_get: { shortcut: "Ctrl+Alt+Space", registered: true },
      startup_get: { available: true }, account_status: {} }[action];
  } }, event: { async listen(name, callback) { tauriEvents.set(name, callback); } } };
  const document = new class extends EventTarget {
    getElementById = (id) => declaredIds.has(id) ? byId(id) : null;
    createElement = (tag) => Object.assign(new Element(), { tagName: tag.toUpperCase() });
    querySelector = () => controls;
    documentElement = { lang: "en", dataset: {} };
    body = new Element();
    visibilityState = "visible";
    get activeElement() { return focused; }
    querySelectorAll = (selector) => selector === "[data-i18n]" ?
      [...nodes.values()].filter((node) => node.dataset.i18n) : [];
  };
  let interval;
  loadLocale(window, document);
  const renderer = rendererSource("settings.js");
  const context = vm.createContext({
    window, document, Event, Option: class extends Element {
      constructor(label, value) {
        super();
        this.textContent = label;
        this.value = value;
      }
    }, crypto, TextEncoder, requestAnimationFrame() {}, cancelAnimationFrame() {}, clearInterval() {}, setInterval(callback) { interval = callback; },
  });
  if (workflow) {
    vm.runInContext(rendererSource("recording.js"), context);
    vm.runInContext(rendererSource("workflows.js"), context);
  }
  vm.runInContext(renderer, context);
  const settle = () => new Promise(setImmediate);
  const submit = () => form.dispatchEvent(new Event("submit", { cancelable: true }));
  return { byId, requests, window, document, generalTab, providerTab, workflowsTab, tabList, themeOptions,
    focused: () => focused, settle, submit, tick: () => interval?.(),
    emit: (name, payload) => tauriEvents.get(name)?.({ payload }) };
}

test("Mac Settings opens Accessibility and confirms permission independently", async () => {
  let status = false;
  let canOpen = true;
  const { byId, requests, window, settle, tick, generalTab } = settingsFixture({ macAction(action) {
    if (action === "startup_get") return { available: true, enabled: false };
    if (action === "accessibility_open") {
      if (!canOpen) throw "Synthetic System Settings failure";
      return null;
    }
    if (status === undefined) throw "Synthetic status failure";
    return { trusted: status };
  } });
  const label = byId("accessibility-status");
  const button = byId("accessibility-permission");
  const recheck = byId("accessibility-recheck");
  await settle();
  generalTab.dispatchEvent(new Event("click"));
  assert.equal(label.dataset.i18n, "accessibilityHelp");
  button.dispatchEvent(new Event("click"));
  assert.equal(label.dataset.i18n, "accessibilityOpening");
  await settle();
  assert.ok(requests.some(({ action }) => action === "accessibility_open"));
  assert.equal(label.dataset.i18n, "accessibilityWaiting");

  recheck.dispatchEvent(new Event("click"));
  await settle();
  assert.equal(requests.at(-1).action, "accessibility_get");
  assert.equal(label.dataset.i18n, "accessibilityStillNeeded");

  status = true;
  tick();
  await settle();
  assert.equal(label.dataset.i18n, "accessibilityAllowed");
  assert.equal(button.hidden, true);

  status = false;
  window.dispatchEvent(new Event("focus"));
  await settle();
  assert.equal(label.dataset.i18n, "accessibilityHelp");
  assert.equal(button.hidden, false);

  canOpen = false;
  button.dispatchEvent(new Event("click"));
  await settle();
  assert.equal(label.dataset.i18n, "accessibilityOpenFailed");

  status = undefined;
  tick();
  await settle();
  assert.equal(label.dataset.i18n, "accessibilityCheckFailed");
});

test("Mac login startup can be enabled, approved externally, then disabled", async () => {
  let state = { available: true, enabled: false };
  const { byId, requests, window, settle } = settingsFixture({ macAction(action, value) {
    if (action === "startup_set") {
      state = { available: true, enabled: false, requires_approval: value };
    }
    if (action === "startup_get" || action === "startup_set") return state;
    if (action === "startup_open") return null;
    return { trusted: false };
  } });
  const startup = byId("start-at-login");
  const approve = byId("startup-approve");
  const label = byId("startup-status");
  await settle();
  assert.equal(startup.disabled, false);
  assert.equal(label.dataset.i18n, "startupOff");

  startup.checked = true;
  startup.dispatchEvent(new Event("change"));
  await settle();
  assert.equal(label.dataset.i18n, "startupNeedsApproval");
  assert.equal(approve.hidden, false);
  approve.dispatchEvent(new Event("click"));
  assert.ok(requests.some(({ action }) => action === "startup_open"));

  state = { available: true, enabled: true };
  window.dispatchEvent(new Event("focus"));
  await settle();
  assert.equal(label.dataset.i18n, "startupEnabled");
  assert.equal(approve.hidden, true);
  assert.equal(startup.checked, true);

  startup.checked = false;
  startup.dispatchEvent(new Event("change"));
  await settle();
  assert.equal(label.dataset.i18n, "startupOff");
  assert.equal(startup.checked, false);
});

test("the Dashboard opens Workflows and saves the active model page", async () => {
  const accountAction = (action) => action === "account_models" ? ["example-model"] :
    { active: "example", connected: true, sharing: true };
  const { byId, requests, generalTab, providerTab, workflowsTab, tabList, focused, settle, submit } =
    settingsFixture({ accountAction });
  const save = byId("save-settings");
  const content = byId("settings-content");
  assert.equal(save.disabled, true);
  await settle();

  assert.equal(workflowsTab.getAttribute("aria-selected"), "true");
  assert.equal(byId("workflows-panel").hidden, false);
  assert.equal(byId("workflow-library").hidden, false);
  assert.equal(byId("refine-panel").hidden, true);
  assert.equal(byId("model-panel").hidden, true);
  assert.equal(save.hidden, true);
  content.scrollTop = 120;
  submit();
  await settle();
  assert.ok(requests.every(({ action }) => !action.endsWith("_save")));
  assert.equal(content.scrollTop, 120);

  const press = (key) => tabList.dispatchEvent(Object.assign(new Event("keydown", { cancelable: true }), { key }));
  press("ArrowDown");
  assert.equal(focused(), generalTab);
  assert.equal(byId("workflow-library").hidden, true);
  press("End");
  assert.equal(focused(), providerTab);
  assert.equal(byId("model-panel").hidden, false);
  assert.equal(content.scrollTop, 0);
  assert.equal(save.textContent, "Save provider");
  await settle();
  content.scrollTop = 180;
  submit();
  await settle();
  assert.equal(requests.at(-1).action, "model_save");
  assert.equal(content.scrollTop, 180);

  press("Home");
  assert.equal(focused(), workflowsTab);
  assert.equal(byId("model-panel").hidden, true);
  assert.equal(byId("settings-footer").hidden, true);
  assert.equal(content.scrollTop, 0);
});

test("the ChatGPT model picker follows the active connection and saves its selected model", async () => {
  const profiles = [{ id: "first", label: "First" }, { id: "second", label: "Second" }];
  let active = "first";
  let sharing = false;
  let firstLoadFails = true;
  const accountAction = (action, value) => {
    if (action === "account_models") {
      assert.ok(sharing);
      if (firstLoadFails) {
        firstLoadFails = false;
        throw "Synthetic network failure";
      }
      return active === "first" ? ["example-model", "alternate-model"] : ["other-model"];
    }
    if (action === "account_signin") sharing = true;
    if (action === "account_select") active = value;
    if (action === "account_signout") sharing = false;
    return { active, connected: action !== "account_signout", sharing, profiles, revoked: true };
  };
  const { byId, providerTab, requests, settle, submit } = settingsFixture({ accountAction });
  const picker = byId("account-model");
  const status = byId("account-model-status");
  const refresh = byId("account-model-refresh");
  const save = byId("save-settings");
  const options = () => picker.children.map((option) => option.value);

  await settle();
  providerTab.dispatchEvent(new Event("click"));
  assert.equal(byId("model-name").hidden, true);
  assert.equal(picker.disabled, true);
  assert.equal(refresh.disabled, true);
  assert.equal(save.disabled, true);
  assert.equal(status.dataset.i18n, "accountModelsNeedConnection");
  assert.ok(!requests.some(({ action }) => action === "account_models"));

  byId("account-signin").dispatchEvent(new Event("click"));
  await settle();
  assert.equal(status.dataset.i18n, "accountModelsFailedWithDefault");
  assert.equal(picker.value, "default-model");
  assert.equal(refresh.disabled, false);
  assert.equal(save.disabled, false);
  assert.ok(!requests.some(({ action }) => action === "model_save"));

  refresh.dispatchEvent(new Event("click"));
  assert.equal(status.dataset.i18n, "accountModelsLoading");
  assert.equal(picker.value, "default-model");
  await settle();
  assert.deepEqual(options(), ["", "example-model", "alternate-model"]);
  assert.equal(picker.value, "example-model");
  assert.equal(save.disabled, false);

  picker.value = "alternate-model";
  picker.dispatchEvent(new Event("change"));
  refresh.dispatchEvent(new Event("click"));
  await settle();
  assert.equal(picker.value, "alternate-model");
  submit();
  await settle();
  assert.equal(requests.at(-1).action, "model_save");
  assert.equal(requests.at(-1).value.settings.model, "alternate-model");

  const profilePicker = byId("account-profile");
  profilePicker.value = "second";
  profilePicker.dispatchEvent(new Event("change"));
  await settle();
  assert.deepEqual(options(), ["", "other-model"]);
  assert.equal(picker.value, "");
  assert.equal(status.dataset.i18n, "accountModelUnavailable");
  assert.equal(save.disabled, true);
  submit();
  assert.equal(requests.at(-1).action, "account_models");

  byId("account-signout").dispatchEvent(new Event("click"));
  await settle();
  assert.deepEqual(options(), [""]);
  assert.equal(picker.disabled, true);
  assert.equal(save.disabled, true);
});

test("Model provider shows an expired ChatGPT login and clears the notice after reconnecting", async () => {
  let expired = true;
  const { byId, providerTab, settle } = settingsFixture({ accountAction(action) {
    if (action === "account_signin") expired = false;
    if (action === "account_models") {
      if (expired) throw "chatgptLoginExpired";
      return ["example-model"];
    }
    return { active: "first", connected: true, sharing: true };
  } });
  await settle();
  providerTab.dispatchEvent(new Event("click"));
  await settle();
  assert.equal(byId("account-status").dataset.i18n, "chatgptLoginExpiredStatus");
  assert.equal(byId("account-model-status").dataset.i18n, "chatgptLoginExpired");
  assert.equal(byId("save-settings").disabled, true);
  assert.equal(byId("account-signin").disabled, false);

  byId("account-signin").dispatchEvent(new Event("click"));
  await settle();
  assert.equal(byId("account-status").dataset.i18n, "accountSharing");
  assert.equal(byId("account-model-status").hidden, true);
  assert.equal(byId("save-settings").disabled, false);
});

test("ChatGPT settings can save the built-in default during a catalog outage", async () => {
  let resolveModels;
  let rejectModels;
  const { byId, providerTab, requests, settle, submit } = settingsFixture({
    savedModel: { revision: "initial", settings: { provider: "openai_api", model: "api-model" } },
    accountAction(action) {
      if (action === "account_models") return new Promise((resolve, reject) => {
        resolveModels = resolve;
        rejectModels = reject;
      });
      return { active: "first", connected: true, sharing: true };
    },
  });
  await settle();
  providerTab.dispatchEvent(new Event("click"));
  const provider = byId("model-provider");
  provider.value = "openai_chatgpt";
  provider.dispatchEvent(new Event("change"));
  const picker = byId("account-model");
  const save = byId("save-settings");
  assert.equal(picker.value, "default-model");

  rejectModels("Synthetic catalog failure");
  await settle();
  assert.equal(save.disabled, false);
  submit();
  await settle();
  assert.equal(requests.at(-1).action, "model_save");
  assert.equal(requests.at(-1).value.settings.model, "default-model");

  byId("account-model-refresh").dispatchEvent(new Event("click"));
  resolveModels(["default-model", "another-model"]);
  await settle();
  assert.equal(picker.value, "default-model");
  picker.value = "another-model";
  picker.dispatchEvent(new Event("change"));
  submit();
  await settle();
  assert.equal(requests.at(-1).value.settings.model, "another-model");
});

test("Base URL help follows the selected provider", async () => {
  const { byId, settle, window } = settingsFixture();
  const provider = byId("model-provider");
  const baseUrl = byId("model-base-url");
  const help = byId("model-base-url-help");
  await settle();
  assert.equal(help.hidden, true);

  provider.value = "openai_compatible";
  provider.dispatchEvent(new Event("change"));
  assert.equal(help.hidden, false);
  assert.match(help.textContent, /\/chat\/completions/);
  assert.equal(baseUrl.getAttribute("aria-describedby"), help.id);

  provider.value = "anthropic";
  provider.dispatchEvent(new Event("change"));
  assert.equal(help.hidden, false);
  assert.match(help.textContent, /https:\/\/api\.anthropic\.com\/v1/);
  assert.match(help.textContent, /\/messages/);
  assert.equal(baseUrl.getAttribute("aria-describedby"), help.id);
  window.synumiLocale.use("zh-CN");
  assert.match(help.textContent, /Synumi 会自动添加 \/messages/);

  provider.value = "openai_api";
  provider.dispatchEvent(new Event("change"));
  assert.equal(help.hidden, true);
  assert.equal(baseUrl.getAttribute("aria-describedby"), undefined);
});

test("Settings shows a saved-key mask only for its provider and endpoint", async () => {
  const base = "https://example.invalid/v1";
  const { byId, providerTab, requests, settle, submit } = settingsFixture({
    savedModel: { revision: "initial", has_api_key: true,
      settings: { provider: "openai_compatible", model: "synthetic", base_url: base } },
    testConnection: async () => { throw "providerConnectionFailed"; },
  });
  await settle();
  providerTab.dispatchEvent(new Event("click"));
  const key = byId("model-api-key");
  const baseUrl = byId("model-base-url");
  const provider = byId("model-provider");
  const mask = key.placeholder;
  assert.match(mask, /^•+$/);
  assert.equal(key.value, "");

  baseUrl.value = "https://other.example.invalid/v1";
  baseUrl.dispatchEvent(new Event("input"));
  assert.equal(key.placeholder, "");
  baseUrl.value = `${base}/ `;
  baseUrl.dispatchEvent(new Event("input"));
  assert.equal(key.placeholder, mask);

  provider.value = "openai_api";
  provider.dispatchEvent(new Event("change"));
  assert.equal(key.placeholder, "");
  provider.value = "openai_compatible";
  provider.dispatchEvent(new Event("change"));
  assert.equal(key.placeholder, mask);

  submit();
  await settle();
  assert.equal(requests.at(-2).action, "model_save");
  assert.equal(requests.at(-2).value.api_key, "");

  key.value = "synthetic-replacement";
  submit();
  await settle();
  assert.equal(requests.at(-2).value.api_key, "synthetic-replacement");
});

test("Settings shows the cause when Base URL validation fails", async () => {
  const { byId, providerTab, requests, window, focused, settle, submit } =
    settingsFixture({ modelSaveError: "baseUrlHttpsRequired" });
  await settle();
  providerTab.dispatchEvent(new Event("click"));
  const provider = byId("model-provider");
  provider.value = "openai_compatible";
  provider.dispatchEvent(new Event("change"));
  const baseUrl = byId("model-base-url");
  const status = byId("model-status");
  baseUrl.closest = () => null;
  baseUrl.checkValidity = () => false;
  baseUrl.validity = { valueMissing: true };
  byId("model-panel").querySelectorAll = () => [baseUrl];

  submit();
  assert.equal(status.dataset.i18n, "baseUrlRequired");
  assert.equal(focused(), baseUrl);
  assert.ok(!requests.some(({ action }) => action === "model_save"));

  baseUrl.value = "http://192.168.1.1/v1";
  baseUrl.checkValidity = () => true;
  window.synumiLocale.use("zh-CN");
  submit();
  await settle();
  assert.equal(requests.at(-1).action, "model_save");
  assert.equal(status.dataset.i18n, "baseUrlHttpsRequired");
  assert.match(status.textContent, /请使用 HTTPS/);
  assert.equal(byId("save-settings").disabled, false);
});

test("API provider save confirms the connection only after the saved revision passes its test", async () => {
  let completeTest;
  const testConnection = () => new Promise((resolve) => { completeTest = resolve; });
  const { byId, providerTab, requests, window, settle, submit } = settingsFixture({ testConnection });
  await settle();
  providerTab.dispatchEvent(new Event("click"));
  const provider = byId("model-provider");
  const status = byId("model-status");
  const save = byId("save-settings");
  provider.value = "openai_compatible";
  provider.dispatchEvent(new Event("change"));
  Object.defineProperty(provider, "selectedOptions", {
    get: () => [{ textContent: window.synumiLocale.text("openaiCompatible") }],
  });
  assert.equal(save.dataset.i18n, "saveAndTestProvider");
  submit();
  await settle();
  assert.equal(requests.at(-2).action, "model_save");
  assert.deepEqual(requests.at(-1), { action: "model_test", value: "saved" });
  assert.equal(status.dataset.i18n, "providerTesting");
  assert.equal(save.disabled, true);

  completeTest();
  await settle();
  assert.equal(status.textContent, "Saved and connected to OpenAI compatible.");
  assert.equal(save.disabled, false);

  const language = byId("interface-language");
  language.value = "zh-TW";
  language.dispatchEvent(new Event("change"));
  await settle();
  assert.match(status.textContent, /已成功連線至/);
  assert.ok(status.textContent.includes(window.synumiLocale.text("openaiCompatible")));
  byId("model-panel").dispatchEvent(new Event("input"));
  assert.equal(status.dataset.i18n, "saveProviderHint");
});

test("a failed connection test keeps the saved revision and shows the provider error", async () => {
  const testConnection = async () => { throw "providerConnectionNotFound"; };
  const { byId, providerTab, requests, settle, submit } = settingsFixture({ testConnection });
  await settle();
  providerTab.dispatchEvent(new Event("click"));
  const provider = byId("model-provider");
  provider.value = "openai_compatible";
  provider.dispatchEvent(new Event("change"));
  submit();
  await settle();
  assert.equal(byId("model-status").dataset.i18n, "providerConnectionNotFound");
  assert.match(byId("model-status").textContent, /^Saved\./);
  assert.equal(byId("save-settings").disabled, false);

  submit();
  await settle();
  assert.equal(requests.at(-2).value.revision, "saved");
});

function pressShortcut(button, key, options = {}) {
  const event = Object.assign(new Event("keydown", { cancelable: true }), {
    key, getModifierState: () => false, ...options,
  });
  button.dispatchEvent(event);
  return event.defaultPrevented;
}

function polishFixture() {
  return JSON.parse(fs.readFileSync(path.resolve(__dirname, "../../backend/src/modules/workflow/builtins/polish.json"), "utf8"));
}

async function openBuiltInPolish(custom, workflowAction, shortcut = "") {
  const fixture = settingsFixture({ workflowAction, workflow: {
    id: custom ? "ebaddf7b-30e2-40f3-9354-0621c694cdec" : "78469c4e-9346-4b89-a614-76c1f5a421b7",
    builtin: !custom, registered: Boolean(shortcut), shortcut, workflow: custom ?? polishFixture(),
  } });
  const { byId, workflowsTab, settle } = fixture;
  await settle();
  workflowsTab.dispatchEvent(new Event("click"));
  await settle();
  const row = byId("workflow-list").children[0];
  assert.equal(row.children[0].textContent, custom?.name ?? "Polish text");
  assert.equal(row.children[1]?.textContent ?? "", shortcut);
  row.children[0].dispatchEvent(new Event("click"));
  await settle();
  return fixture;
}

test("OpenRouter defaults both IDs to Luna and saves the two choices independently", async () => {
  const { byId, requests, settle, submit, providerTab } = settingsFixture({ testConnection: async () => {} });
  await settle();
  providerTab.dispatchEvent(new Event("click"));
  const choose = provider => {
    byId("model-provider").value = provider;
    byId("model-provider").dispatchEvent(new Event("change"));
  };
  const image = byId("model-image-name");
  const model = byId("model-name");
  for (const provider of ["openai_chatgpt", "anthropic", "openai_api", "openai_compatible"]) {
    choose(provider);
    assert.equal(byId("model-image-field").hidden, true);
    assert.equal(image.disabled, true);
  }
  choose("openrouter");
  assert.equal(image.disabled, false);
  assert.equal(byId("model-image-field").hidden, false);
  assert.equal(model.value, "openai/gpt-6-luna");
  assert.equal(image.value, model.value);
  model.value = "vendor/text";
  image.value = " vendor/image ";
  submit();
  await settle();
  const saved = requests.find(r => r.action === "model_save").value.settings;
  assert.equal(saved.model, "vendor/text");
  assert.equal(saved.openrouter_image_model, "vendor/image");
  choose("anthropic");
  choose("openrouter");
  assert.equal(model.value, "vendor/text");
  assert.equal(image.value, "vendor/image");
  choose("openai_api");
  model.value = "gpt-6-luna";
  submit();
  await settle();
  assert.ok(!Object.hasOwn(requests.filter(r => r.action === "model_save").at(-1).value.settings,
    "openrouter_image_model"));
});

test("OpenRouter Agent reasoning follows the text model and stays independent of general reasoning", async () => {
  const { byId, requests, settle, submit, providerTab } = settingsFixture({
    savedModel: { revision: "initial", settings: {
      provider: "openrouter", model: "z-ai/glm-5.3-flash", openrouter_image_model: "other/vision",
      model_reasoning_effort: "high",
    } },
    testConnection: async () => {},
  });
  await settle();
  providerTab.dispatchEvent(new Event("click"));
  const agent = byId("agent-reasoning");
  const model = byId("model-name");
  const provider = byId("model-provider");
  const saved = () => requests.filter(r => r.action === "model_save").at(-1).value.settings;
  assert.equal(agent.value, "default");
  assert.equal(agent.disabled, false);
  assert.ok(!byId("agent-reasoning-label").hidden);
  assert.deepEqual(agent.children.map(o => o.value), ["default", "inherit", "low", "high", "max"]);
  assert.equal(agent.children[0].textContent, "Provider default");
  agent.value = "low";
  submit();
  await settle();
  assert.equal(saved().workflow_agent_reasoning_effort, "low");
  assert.equal(saved().model_reasoning_effort, "high");
  assert.equal(agent.value, "low");
  model.value = "another/model";
  model.dispatchEvent(new Event("input"));
  assert.ok(agent.children.some(o => o.value === "medium"));
  agent.value = "medium";
  model.value = "z-ai/glm-5.3-flash:nitro";
  model.dispatchEvent(new Event("input"));
  assert.equal(agent.value, "default");
  submit();
  await settle();
  assert.ok(!Object.hasOwn(saved(), "workflow_agent_reasoning_effort"));
  agent.value = "max";
  provider.value = "openai_api";
  provider.dispatchEvent(new Event("change"));
  assert.ok(!byId("agent-reasoning-label").hidden);
  assert.equal(agent.disabled, false);
  assert.equal(agent.value, "default");
  model.value = "gpt-6-luna";
  submit();
  await settle();
  assert.ok(!Object.hasOwn(saved(), "workflow_agent_reasoning_effort"));
});

test("Agent effort saves across provider protocols without leaking to the general setting", async () => {
  for (const provider of ["openai_chatgpt", "openai_api", "anthropic", "openai_compatible"]) {
    const { byId, requests, settle, submit, providerTab } = settingsFixture({
      savedModel: { revision: "initial", settings: { provider, model: "synthetic" } },
      accountAction: action => action === "account_models" ? ["synthetic"] : { connected: true, sharing: true },
      testConnection: async () => {},
    });
    await settle();
    providerTab.dispatchEvent(new Event("click"));
    await settle();
    const agent = byId("agent-reasoning");
    assert.ok(agent.children.some(option => option.value === "low"));
    if (provider === "anthropic") assert.ok(!agent.children.some(option => option.value === "none"));
    agent.value = "low";
    submit();
    await settle();
    const settings = requests.find(r => r.action === "model_save").value.settings;
    assert.equal(settings.workflow_agent_reasoning_effort, "low");
    assert.ok(!Object.hasOwn(settings, "model_reasoning_effort"));
    assert.equal(agent.value, "low");
  }
});

test("node reasoning saves locally by ID and uses the selected text and image model levels", async () => {
  const graph = polishFixture();
  const first = graph.nodes.find(n => n.type === "llm");
  graph.nodes.push({ ...first, id: "vision", modalities: ["image"] });
  const { byId, requests, settle, workflowsTab } = settingsFixture({
    workflow: { id: "existing", workflow: graph, builtin: false, node_efforts: { vision: "high" } },
    workflowAction: action => action === "workflow_test_case_get" ? { text: "notes" } : undefined,
    workflowProfiles: () => ({ default: ["text", "image"], default_provider: "openrouter",
      default_model: "vendor/text", default_image_model: "z-ai/glm-5.3-flash", profiles: [] }),
  });
  await settle();
  workflowsTab.dispatchEvent(new Event("click"));
  await settle();
  const open = async () => {
    byId("workflow-list").children[0].children[0].dispatchEvent(new Event("click"));
    await settle();
  };
  await open();
  const controls = () => byId("workflow-effort-list").children.map(row => row.children[1]);
  const [text, image] = controls();
  assert.ok(text.children.some(o => o.value === "medium"));
  assert.deepEqual(image.children.map(o => o.value), ["default", "inherit", "low", "high", "max"]);
  assert.equal(text.value, "default");
  assert.equal(image.value, "high");
  text.value = "medium";
  text.dispatchEvent(new Event("change"));
  assert.equal(byId("workflow-freeze").textContent, "Save settings");
  byId("workflow-debug").dispatchEvent(new Event("click"));
  await settle();
  const preview = requests.find(r => r.action === "workflow_debug").value;
  assert.deepEqual({ ...preview.node_efforts }, { [first.id]: "medium", vision: "high" });
  byId("workflow-freeze").dispatchEvent(new Event("click"));
  await settle();
  const saved = requests.find(r => r.action === "workflow_freeze").value;
  assert.deepEqual({ ...saved.node_efforts }, { [first.id]: "medium", vision: "high" });
  assert.ok(!Object.hasOwn(saved.workflow, "node_efforts"));
  assert.ok(!requests.some(r => r.action === "workflow_generate"));
  byId("workflow-back").dispatchEvent(new Event("click"));
  await settle();
  await open();
  assert.deepEqual(controls().map(c => c.value), ["medium", "high"]);
});

test("legacy OpenRouter settings keep the text ID and prefill only the missing image ID", async () => {
  const { byId, settle } = settingsFixture({ savedModel: {
    revision: "old", settings: { provider: "openrouter", model: "custom/text" },
  } });
  await settle();
  assert.equal(byId("model-name").value, "custom/text");
  assert.equal(byId("model-image-name").value, "openai/gpt-6-luna");
});

test("new drafts bind a local profile before generation and reuse it after freezing", async () => {
  const profile = { id: "local-copy", model: "vendor/text", image_model: "vendor/image",
    pinned: true, capabilities: ["text", "image"] };
  const { byId, requests, settle, workflowsTab } = settingsFixture({
    workflow: { id: "old", workflow: polishFixture(), builtin: false, shortcut: "" },
    workflowAction: action => action === "workflow_generate" ? { draft: polishFixture() } : undefined,
    workflowProfiles: options => ({ profiles: [profile], default: ["text"],
      pinned: options.pin_default ? profile.id : null }),
  });
  await settle();
  workflowsTab.dispatchEvent(new Event("click"));
  await settle();
  const click = async id => { byId("workflow-" + id).dispatchEvent(new Event("click")); await settle(); };
  const open = async () => {
    byId("workflow-list").children[0].children[0].dispatchEvent(new Event("click"));
    await settle();
  };
  await open();
  assert.equal(byId("workflow-profile").value, "");
  await click("new");
  assert.equal(byId("workflow-profile").value, profile.id);
  assert.match(byId("workflow-profile-models").textContent, /vendor\/text.*vendor\/image/);
  assert.equal(byId("workflow-profile-image-label").hidden, true);
  byId("workflow-request").value = "Create a workflow";
  await click("generate");
  assert.equal(requests.find(r => r.action === "workflow_generate").value.profile, profile.id);
  await click("freeze");
  const saved = requests.find(r => r.action === "workflow_freeze").value;
  assert.equal(saved.profile, profile.id);
  assert.ok(!JSON.stringify(saved.workflow).includes("vendor/"));
  await click("back");
  await open();
  assert.equal(byId("workflow-profile").value, profile.id);
  assert.equal(requests.filter(r => r.action === "workflow_profiles").at(-1).value.pin_default, false);
});

test("API Agent and workflow output limits start at 32K and save independently", async () => {
  const { byId, requests, settle, submit, providerTab, workflowsTab } = await openBuiltInPolish(polishFixture(),
    (action) => action === "workflow_generate" ? { draft: polishFixture() } : undefined);
  const agent = byId("model-max-tokens");
  const limit = byId("workflow-max-tokens");
  assert.equal(Number(agent.value), 32768);
  assert.equal(Number(limit.value), 32768);
  providerTab.dispatchEvent(new Event("click"));
  byId("model-provider").value = "openrouter";
  byId("model-provider").dispatchEvent(new Event("change"));
  agent.valueAsNumber = 16384;
  submit();
  await settle();
  const saved = requests.find(({ action }) => action === "model_save");
  assert.equal(saved.value.settings.max_output_tokens, 16384);
  workflowsTab.dispatchEvent(new Event("click"));
  await settle();
  assert.equal(Number(limit.value), 32768);
  const edit = (value) => { limit.value = value; limit.dispatchEvent(new Event("input")); };
  for (const value of ["", "255", "32768.5", "65537"]) {
    edit(value);
    assert.equal(byId("workflow-max-tokens-error").hidden, false);
    assert.equal(byId("workflow-freeze").disabled, true);
    assert.equal(byId("workflow-debug").disabled, true);
  }
  edit("8192");
  assert.equal(byId("workflow-max-tokens-error").hidden, true);
  assert.equal(byId("workflow-freeze").textContent, "Save settings");
  byId("workflow-freeze").dispatchEvent(new Event("click"));
  await settle();
  const frozen = requests.find(({ action }) => action === "workflow_freeze").value;
  assert.equal(frozen.max_output_tokens, 8192);
  assert.ok(!Object.hasOwn(frozen.workflow, "max_output_tokens"));
  assert.ok(!requests.some(({ action }) => action === "workflow_generate"));
  byId("workflow-back").dispatchEvent(new Event("click"));
  await settle();
  byId("workflow-new").dispatchEvent(new Event("click"));
  await settle();
  assert.equal(Number(limit.value), 32768);
  byId("workflow-list").children[0].children[0].dispatchEvent(new Event("click"));
  await settle();
  assert.equal(Number(limit.value), 8192);
  edit("4096");
  byId("workflow-request").value = "Update the description";
  byId("workflow-generate").dispatchEvent(new Event("click"));
  await settle();
  const sent = requests.find(({ action }) => action === "workflow_generate").value;
  assert.equal(sent.max_output_tokens, 4096);
  assert.equal(frozen.max_output_tokens, 8192);
  assert.equal(Number(agent.value), 16384);
});

test("the workflow diagram sits between the conversation history and the message box in document order", () => {
  const sections = rendererSource("settings.html").matchAll(/id="(workflow-(?:dialogue|graph|composer))"/g);
  assert.deepEqual(Array.from(sections, ([, id]) => id), ["workflow-dialogue", "workflow-graph", "workflow-composer"]);
});

test("the Dashboard keeps the workflow library and toggles the tools independently of the editor", async () => {
  const { byId, generalTab, workflowsTab, requests, settle, focused } = await openBuiltInPolish();
  const active = byId("workflow-list").children[0].children[0];
  assert.equal(active.getAttribute("aria-current"), "true");
  assert.equal(byId("workflow-library").hidden, false);
  active.dispatchEvent(new Event("click"));
  await settle();
  assert.equal(requests.filter(({ action }) => action === "workflow_read").length, 1);
  const toggle = byId("workflow-tools-toggle");
  toggle.dispatchEvent(new Event("click"));
  assert.equal(byId("workflow-tools").hidden, true);
  assert.equal(toggle.getAttribute("aria-expanded"), "false");
  toggle.dispatchEvent(new Event("click"));
  assert.equal(byId("workflow-tools").hidden, false);

  generalTab.dispatchEvent(new Event("click"));
  workflowsTab.dispatchEvent(new Event("click"));
  await settle();
  assert.equal(byId("workflow-editor").hidden, false);
  assert.equal(byId("workflow-welcome").hidden, true);

  byId("workflow-back").dispatchEvent(new Event("click"));
  assert.equal(byId("workflow-editor").hidden, true);
  assert.equal(byId("workflow-welcome").hidden, false);
  assert.equal(focused(), byId("workflow-list").children[0].children[0]);
});

test("the built-in workflow saves its values through the generic parameters panel", async () => {
  const { byId, requests, settle } = await openBuiltInPolish();
  assert.equal(byId("workflow-shortcut").value, "");
  assert.doesNotMatch(byId("workflow-status").textContent, /unavailable/);
  assert.equal(byId("workflow-parameters").hidden, false);
  assert.equal(byId("workflow-composer").hidden, true);
  assert.equal(byId("workflow-request").disabled, true);
  assert.equal(byId("workflow-launch-condition").disabled, false);
  byId("workflow-request").value = "Change the built-in graph";
  byId("workflow-generate").dispatchEvent(new Event("click"));
  await settle();
  assert.ok(requests.every(({ action }) => action !== "workflow_generate"));
  const controls = byId("workflow-parameter-fields").children.map((row) => row.children[1]);
  const param = (name) => controls.find((control) => control.id === "workflow-param-" + name);
  const style = param("style");
  assert.ok(style.children.some((option) => option.value === "workplace_friendly"));
  style.value = "workplace_friendly";
  style.dispatchEvent(new Event("change"));
  const convert = param("translate");
  convert.checked = true;
  convert.dispatchEvent(new Event("change"));
  const language = param("target_language");
  language.value = "ja";
  language.dispatchEvent(new Event("change"));
  assert.ok(requests.every(({ action }) => action !== "workflow_freeze"));
  assert.equal(byId("workflow-freeze").disabled, false);
  byId("workflow-freeze").dispatchEvent(new Event("click"));
  await settle();
  const { value } = requests.find(({ action }) => action === "workflow_freeze");
  const saved = Object.fromEntries(Object.entries(value.workflow.parameters)
    .filter(([, parameter]) => parameter.value !== undefined)
    .map(([key, parameter]) => [key, parameter.value]));
  assert.deepEqual(saved, {
    translate: true, target_language: "ja", style: "workplace_friendly",
  });
  assert.equal(value.shortcut, "");
  assert.equal(byId("workflow-status").textContent, "Settings saved");
});

test("custom polish style requires a description and keeps it when switching to a preset", async () => {
  const { byId, requests, settle } = await openBuiltInPolish();
  const rows = byId("workflow-parameter-fields").children;
  const style = rows.find((row) => row.children[1].id === "workflow-param-style").children[1];
  const row = rows.find((item) => item.children[1].id === "workflow-param-custom_style");
  const [caption, input, error] = row.children;
  const freeze = byId("workflow-freeze");
  const debug = byId("workflow-debug");
  byId("workflow-sample").value = "Synthetic draft";
  byId("workflow-sample").dispatchEvent(new Event("input"));
  assert.match(caption.textContent, /Style description/);
  assert.equal(input.tagName, "TEXTAREA");
  assert.equal(row.hidden, true);
  style.value = "custom";
  style.dispatchEvent(new Event("change"));
  assert.equal(row.hidden, false);
  assert.equal(freeze.disabled, true);
  assert.equal(debug.disabled, true);
  assert.match(error.textContent, /Enter text/);
  input.value = "界".repeat(1001);
  input.dispatchEvent(new Event("input"));
  assert.equal(freeze.disabled, true);
  assert.match(error.textContent, /1000/);

  const description = "Use short sentences.\nKeep a calm tone.";
  input.value = " " + description + "\n ";
  input.dispatchEvent(new Event("input"));
  assert.equal(freeze.disabled, false);
  assert.equal(debug.disabled, false);
  style.value = "friendly";
  style.dispatchEvent(new Event("change"));
  assert.equal(row.hidden, true);
  freeze.dispatchEvent(new Event("click"));
  await settle();
  const { parameters } = requests.find(({ action }) => action === "workflow_freeze").value.workflow;
  assert.equal(parameters.style.value, "friendly");
  assert.equal(parameters.custom_style.value, description);
});

test("scripted Input binds entries and displays missing modalities with their conditions", async () => {
  const failure = {
    status: "no_match", missingModalities: ["text"], failedChecks: [
      { source: "clipboard", modality: "text", condition: "Recent copy", reason: "The copy was 28 seconds ago." },
    ],
  };
  const { byId, requests, settle, emit } = await openBuiltInPolish(null, (action) => {
    if (action === "workflow_input_diagnostic") return { request_id: 7, revision: "test", result: failure };
    if (action === "workflow_input_probe") return { result: failure, preview: null };
  });
  assert.equal(byId("workflow-input-options").hidden, true);
  assert.equal(byId("workflow-scripted-input").hidden, false);
  const rows = byId("workflow-entry-bindings").children;
  assert.deepEqual(Array.from(rows, (row) => row.children[1].value), ["focused_text", "clipboard"]);
  const listText = (node) => [node.textContent, ...(node.children ?? []).map(listText)].filter(Boolean).join(" ");
  assert.match(listText(byId("workflow-input-last-result")), /Text.*Recent copy.*28 seconds/);
  byId("workflow-input-probe").dispatchEvent(new Event("click"));
  await settle();
  assert.match(listText(byId("workflow-input-probe-result")), /Input did not match/);
  assert.deepEqual({ ...requests.find(({ action }) => action === "workflow_input_probe").value.entry_bindings },
    { focused: "focused_text", clipboard: "clipboard" });
  await emit("workflow-input-diagnostic", "78469c4e-9346-4b89-a614-76c1f5a421b7");
  await settle();
  assert.equal(requests.filter(({ action }) => action === "workflow_input_diagnostic").length, 2);
});

test("data entries list the host's methods by modality and use that modality when probing", async () => {
  const methods = [
    { kind: "focused_text", modalities: ["text"] },
    { kind: "selected_text", modalities: ["text"] },
    { kind: "clipboard", modalities: ["text", "image"] },
    { kind: "file", modalities: ["text", "audio", "image", "video", "document"] },
  ];
  const entries = methods.filter(({ kind }) => kind !== "file")
    .map(({ kind }) => ({ id: kind, revision: "builtin", name: kind, kind }));
  entries.push({ id: "local", revision: "saved", name: "Sample", kind: "file", path: "C:\\Samples\\sample.wav" });
  const { byId, requests, settle } = await openBuiltInPolish(null, (action) => {
    if (action === "workflow_input_methods") return methods;
    if (action === "workflow_input_entries") return entries;
    if (action === "workflow_input_entry_probe") return { result: { status: "ready" } };
  });
  const click = (id) => byId("workflow-" + id).dispatchEvent(new Event("click"));
  const method = byId("workflow-entry-kind");
  const offered = () => method.children.map(({ value }) => value);
  click("entries-open");
  await settle();
  assert.deepEqual(Array.from(offered()), ["focused_text", "selected_text", "clipboard", "file"]);
  assert.equal(byId("workflow-screenshot").hidden, true);
  assert.equal(byId("workflow-entry-id-row").hidden, true);
  assert.equal(byId("workflow-entry-save").hidden, true);
  method.value = "selected_text";
  method.dispatchEvent(new Event("change"));
  click("entry-probe");
  await settle();

  click("entry-category-image");
  assert.equal(byId("workflow-entry-category-text").getAttribute("aria-pressed"), "false");
  assert.equal(byId("workflow-entry-category-image").getAttribute("aria-pressed"), "true");
  assert.deepEqual(Array.from(offered()), ["clipboard", "file"]);
  assert.equal(byId("workflow-screenshot").hidden, false);
  click("screenshot");
  await settle();
  assert.equal(requests.filter(({ action }) => action === "workflow_screenshot_open").length, 1);
  click("entry-probe");
  await settle();

  click("entry-category-audio");
  assert.deepEqual(Array.from(offered()), ["file"]);
  assert.equal(byId("workflow-screenshot").hidden, true);
  assert.equal(byId("workflow-entry-id-row").hidden, false);
  assert.equal(byId("workflow-entry-id").value, "local");
  click("entry-probe");
  await settle();
  click("entry-category-document");
  assert.deepEqual(Array.from(offered()), ["file"]);
  click("entry-probe");
  await settle();
  const probes = requests.filter(({ action }) => action === "workflow_input_entry_probe").map(({ value }) => ({ ...value }));
  assert.deepEqual(probes, [
    { id: "selected_text", modality: "text" },
    { id: "clipboard", modality: "image" },
    { id: "local", modality: "audio" },
    { id: "local", modality: "document" },
  ]);
});

test("document selection parses immediately, displays literal local text and preserves a good selection on failure", async () => {
  const selected = {
    path: "/docs/data.xlsx", file: { name: "data.xlsx", size: 2123 },
    document: { status: "complete", format: "xlsx", count: 3 }, excerpt: "<strong>Orders</strong>",
  };
  let choices = 0;
  const { byId, requests, settle } = await openBuiltInPolish(null, (action, mode) => {
    if (action === "workflow_input_methods") return [{ kind: "file", modalities: ["document"] }];
    if (action === "workflow_input_entry_choose_file") {
      assert.equal(mode, "document");
      if (++choices === 1) return selected;
      if (choices === 2) return null;
      throw "document_invalid";
    }
  });
  const click = async id => { byId("workflow-" + id).dispatchEvent(new Event("click")); await settle(); };
  await click("entries-open");
  await click("entry-category-document");
  await click("entry-file");
  const result = byId("workflow-entry-result");
  assert.ok(result.children.some(node => node.textContent.includes("3 visible sheets")));
  assert.equal(result.children.at(-1).textContent, selected.excerpt);
  await click("entry-file");
  assert.equal(result.children.at(-1).textContent, selected.excerpt);
  await click("entry-file");
  assert.match(result.textContent, /damaged document/);
  assert.equal(byId("workflow-entry-path").textContent, selected.path);
  assert.ok(!requests.some(r => ["workflow_generate", "workflow_debug", "workflow_input_entry_probe"].includes(r.action)));
});

test("conversation attachment reports missed PDF pages without forwarding the parsed document", async () => {
  const selected = { path: "/docs/input.pdf", name: "input.pdf",
    document: { status: "partial", format: "pdf", count: 3, missing_pages: [2, 4] } };
  const { byId, requests, settle } = await openBuiltInPolish(polishFixture(), (action, mode) => {
    if (action === "workflow_input_entry_choose_file") {
      assert.equal(mode, "attachment");
      return selected;
    }
    if (action === "workflow_generate") return { message: "Ready" };
  });
  byId("workflow-attach-input-file").dispatchEvent(new Event("click"));
  await settle();
  assert.match(byId("workflow-attached-input-file").textContent, /Partial extraction.*2, 4/);
  byId("workflow-request").value = "Bind this source";
  byId("workflow-generate").dispatchEvent(new Event("click"));
  await settle();
  const request = requests.find(r => r.action === "workflow_generate").value;
  assert.equal(request.input_file, selected.path);
  assert.ok(!JSON.stringify(request).includes("missing_pages"));
});

test("the launcher keeps focus by workflow ID when checks reorder the list and grey rows only disclose reasons", async () => {
  const document = new EventTarget();
  class Element extends EventTarget {
    children = [];
    dataset = {};
    attributes = new Map();
    textContent = "";
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(name, value) { this.attributes.set(name, value); }
    focus() { document.activeElement = this; }
  }
  const root = new Element(), dismiss = new Element(), status = new Element();
  const elements = { "launcher-rows": root, "launcher-close": dismiss, "launcher-status": status };
  document.getElementById = (id) => elements[id];
  document.createElement = () => new Element();
  document.documentElement = { lang: "en" };
  document.body = document.activeElement = new Element();
  document.querySelectorAll = () => [];
  let changed;
  const actions = [];
  const miss = { status: "no_match", missingModalities: ["image"],
    failedChecks: [{ modality: "image", condition: "Read copied image", reason: "There was no image." }] };
  const pending = { id: "earlier", name: "Earlier workflow", matched: false };
  const ready = { id: "ready", name: "Ready workflow", matched: true, diagnostic: { status: "ready" } };
  const form = { id: "form", name: "Interactive workflow", matched: false, interactive: true };
  const polish = {
    id: "polish", name: "Polish text", builtin: true, matched: false, copyTextToRetry: true,
    diagnostic: { status: "no_match", missingModalities: ["text"],
      failedChecks: [{ source: "clipboard", modality: "text", condition: "Read copied text", reason: "There was no text." }] },
  };
  let rows = [pending, { id: "unavailable", name: "Unavailable workflow", matched: false, diagnostic: miss }, form, ready, polish];
  const window = { __TAURI__: {
    core: { async invoke(command, args) {
      if (command === "launcher_state") return { language: "en", rows };
      actions.push({ ...args });
    } },
    event: { async listen(name, callback) {
      assert.equal(name, "workflow-launcher-changed");
      changed = callback;
    } },
  } };
  loadLocale(window, document);
  vm.runInNewContext(rendererSource("launcher.js"), { document, window });
  const settle = () => new Promise(setImmediate);
  const list = () => root.children.flatMap((group) => group.children[1].children);
  const ids = () => list().map((item) => item.children[0].dataset.workflowId);
  await settle();
  assert.deepEqual(ids(), ["ready", "form", "earlier", "unavailable", "polish"]);
  assert.equal(list()[1].children[0].disabled, undefined);
  const polishRow = list()[4].children[0];
  assert.match(polishRow.children[0].children[1].textContent, /copy the text in the original app.*within 15 seconds/);
  const disabled = list()[3].children[0];
  assert.equal(disabled.children[0].children.length, 1);
  disabled.focus();
  disabled.dispatchEvent(new Event("click"));
  await settle();
  assert.equal(document.activeElement.dataset.workflowId, "unavailable");
  assert.match(list()[3].children[1].children[0].textContent, /Read copied image.*There was no image/);
  assert.deepEqual(actions, []);
  rows = [{ ...pending, matched: true, diagnostic: { status: "ready" } }, ...rows.slice(1)];
  changed();
  await settle();
  assert.deepEqual(ids(), ["earlier", "ready", "form", "unavailable", "polish"]);
  assert.equal(document.activeElement.dataset.workflowId, "unavailable");
  const first = list()[2].children[0];
  first.dispatchEvent(new Event("click"));
  first.dispatchEvent(new Event("click"));
  await settle();
  assert.deepEqual(actions, [{ action: "run", workflowId: "form" }]);
});

async function inputFormFixture(fields, attachments = {}, reply = () => null, sendsDocuments = false, inline = false) {
  const document = new EventTarget();
  const elements = new Map();
  const actions = [];
  class Element extends EventTarget {
    children = [];
    textContent = "";
    value = "";
    style = {};
    classList = { toggle() {} };
    querySelector(tag) { return this.children.find(child => child.tag === tag); }
    dataset = {};
    replaceChildren(...children) { this.children = []; this.append(...children); }
    remove() {
      if (this.parent) this.parent.children = this.parent.children.filter(c => c !== this);
    }
    append(...children) { children.forEach(child => { if (typeof child !== "string") child.parent = this; }); this.children.push(...children); }
    setAttribute() {}
    focus() { document.activeElement = this; }
  }
  document.getElementById = (id) => {
    if (!elements.has(id)) elements.set(id, new Element());
    return elements.get(id);
  };
  document.createElement = (tag) => Object.assign(new Element(), { tag });
  document.createElementNS = (_, tag) => document.createElement(tag);
  document.documentElement = { lang: "en" };
  document.querySelectorAll = () => [];
  let nextId = 0;
  const initial = Object.entries(attachments).map(([modality, name]) => ({ id: String(++nextId), modality, name }));
  const window = Object.assign(new EventTarget(), { __TAURI__: { core: { async invoke(command, args) {
    if (command === "input_form_state") return { language: "en", name: "Notes", fields, attachments: initial, sends_documents: sendsDocuments, inline_result: inline };
    actions.push({ ...args.action });
    const result = await reply(args.action);
    if (result?.name !== undefined) {
      return { id: String(++nextId), modality: args.action.modality ?? "audio", replacedId: args.action.replace, ...result };
    }
    return result;
  } } } });
  loadLocale(window, document);
  document.hasFocus = () => true;
  vm.runInNewContext(rendererSource("recording.js"), { window, document, setInterval() {}, clearInterval() {} });
  if (inline) {
    window.matchMedia = () => Object.assign(new EventTarget(), { matches: true });
    for (const id of ["copy-result", "edit-result", "expand-result"]) {
      document.getElementById(id).append(document.createElement("span"));
    }
    vm.runInNewContext(rendererSource("workflow-cards.js"), { window, document, clearTimeout, setTimeout, Event });
  }
  vm.runInNewContext(rendererSource("input-form.js"), { window, document, Event });
  const settle = () => new Promise(setImmediate);
  await settle();
  return { actions, byId: document.getElementById, settle, window, document };
}

test("form grips and the running status move the window without consuming input, stop or result actions", async () => {
  let finish;
  const { actions, byId, settle, window, document } = await inputFormFixture([
    { modality: "text", label: "Text", methods: ["typing"], required: true },
    { modality: "image", label: "Image", methods: ["file"] },
  ], {}, action => {
    if (action.kind !== "submit") return;
    window.dispatchEvent(Object.assign(new Event("form-running"), { detail: "run" }));
    return new Promise(resolve => { finish = resolve; });
  }, false, true);
  const press = (node, button = 0) => {
    const event = Object.assign(new Event("mousedown", { cancelable: true }), { button });
    node.dispatchEvent(event);
    return event.defaultPrevented;
  };
  const draft = byId("form-editor").children[0];
  draft.value = "Keep this draft";
  assert.equal(press(draft), false);
  assert.equal(press(byId("choose")), false);
  assert.equal(press(byId("form-info")), false);
  assert.equal(press(byId("form-drag")), true);
  byId("form-content").dispatchEvent(new Event("submit"));
  await settle();
  assert.equal(byId("progress-card").hidden, false);
  assert.equal(press(byId("progress-drag"), 2), false);
  assert.equal(press(byId("progress-drag")), true);
  assert.equal(press(byId("stop-run")), false);
  assert.equal(document.activeElement, byId("stop-run"));
  finish({ result: { id: "run", text: "Result" } });
  await settle();
  assert.equal(byId("result-text").value, "Result");
  assert.equal(press(byId("result-text")), false);
  assert.equal(press(byId("copy-result")), false);
  assert.equal(press(byId("result-drag")), true);
  assert.equal(draft.value, "Keep this draft");
  assert.deepEqual(actions.map(action => action.kind), ["drag", "submit", "drag", "drag"]);
});

test("display-only results preserve both drafts, restore ordered files and gate hidden actions", async () => {
  const { actions, byId, settle, window, document } = await inputFormFixture([
    { modality: "text", label: "Text", methods: ["typing"], required: true },
    { modality: "document", label: "Files", methods: ["file"] },
  ], { document: "same.docx" }, action => {
    if (action.kind === "submit") return { result: { id: "a", text: "literal <b>result</b>" } };
    if (action.kind === "file") return { items: [{ id: "2", name: "same.docx", modality: "document" }] };
  }, false, true);
  const click = async id => { byId(id).dispatchEvent(new Event("click")); await settle(); };
  const draft = byId("form-editor").children[0];
  draft.value = "original";
  await click("more");
  byId("form-content").dispatchEvent(new Event("submit"));
  await settle();
  assert.equal(document.activeElement, byId("recall"));
  assert.equal(byId("form-content").inert, true);
  assert.equal(byId("deliveries").hidden, true);
  assert.equal(byId("result-text").value, "literal <b>result</b>");
  window.dispatchEvent(Object.assign(new Event("form-drop"), { detail: "ignored" }));
  byId("form-content").dispatchEvent(new Event("submit"));
  assert.deepEqual(actions.map(a => a.kind), ["file", "submit"]);
  await click("edit-result");
  byId("result-text").value = "local revision";
  await click("recall");
  assert.equal(document.activeElement, draft);
  assert.equal(byId("result-face").inert, true);
  draft.value = "new input";
  byId("files").children[0].children[2].dispatchEvent(new Event("click"));
  await settle();
  await click("corner");
  assert.equal(byId("previous").hidden, false);
  await click("copy-result");
  assert.deepEqual(actions.at(-1), { kind: "copy_result", id: "a", text: "local revision" });
  await click("recall");
  await click("restore-input");
  assert.equal(draft.value, "original");
  await click("corner");
  assert.deepEqual(byId("minis").children.map(icon => icon.dataset.id), ["1", "2"]);
  assert.equal(byId("previous").hidden, true);
  assert.equal(byId("result-text").value, "local revision");
  assert.equal(actions.filter(a => a.kind === "submit").length, 1);
  window.dispatchEvent(new Event("pagehide"));
});

test("the result strip saves only the current ordered images and survives the native picker", async () => {
  let release, count = 0;
  const { actions, byId, settle, window } = await inputFormFixture([
    { modality: "text", label: "Text", methods: ["typing"], required: true },
  ], {}, action => {
    if (action.kind === "submit") {
      count++;
      const files = Array.from({ length: count === 1 ? 9 : 1 }, (_, i) =>
        ({ modality: "image", name: "grid-" + (9 - i) + ".png" }));
      return { result: { id: String(count), text: "Result", files } };
    }
    if (action.kind === "save_image") return new Promise(resolve => { release = resolve; });
    if (action.kind === "save_images") return 9;
  }, false, true);
  byId("form-editor").children[0].value = "input";
  byId("form-content").dispatchEvent(new Event("submit"));
  await settle();
  const strip = byId("result-files"), all = byId("save-all");
  assert.equal(strip.children.length, 9);
  assert.equal(all.hidden, false);
  const old = strip.children[3];
  assert.equal(old.title, "Save grid-6.png");
  old.dispatchEvent(new Event("click"));
  window.dispatchEvent(new Event("blur"));
  all.onclick();
  assert.deepEqual(actions.at(-1), { kind: "save_image", id: "1", index: 3 });
  release(null);
  await settle();
  assert.equal(byId("result-status").textContent, "");
  await all.onclick();
  assert.deepEqual(actions.at(-1), { kind: "save_images", id: "1" });
  assert.match(byId("result-status").textContent, /9/);
  byId("rerun").dispatchEvent(new Event("click"));
  await settle();
  assert.equal(strip.children.length, 1);
  assert.equal(all.hidden, true);
  old.dispatchEvent(new Event("click"));
  assert.equal(actions.at(-1).kind, "submit");
  window.dispatchEvent(new Event("blur"));
  assert.equal(actions.at(-1).kind, "cancel");
});

test("stopping, failing and closing a form run cannot replace a successful result", async () => {
  let finish, count = 0;
  const { actions, byId, settle, window, document } = await inputFormFixture([
    { modality: "text", label: "Text", methods: ["typing"], required: true },
  ], {}, action => {
    if (action.kind === "stop") finish({ stopped: true });
    if (action.kind !== "submit") return;
    window.dispatchEvent(Object.assign(new Event("form-running"), { detail: String(++count) }));
    if (count === 2) return { result: { id: "2", text: "previous" } };
    if (count === 4) throw "workflowOperationFailed";
    return new Promise(resolve => { finish = resolve; });
  }, false, true);
  const draft = byId("form-editor").children[0];
  draft.value = "body";
  const send = async () => { byId("form-content").dispatchEvent(new Event("submit")); await settle(); };
  const click = async id => { byId(id).dispatchEvent(new Event("click")); await settle(); };
  await send();
  assert.equal(document.activeElement, byId("stop-run"));
  document.dispatchEvent(Object.assign(new Event("keydown"), { key: "Escape" }));
  await settle();
  assert.equal(byId("form-content").inert, false);
  await send();
  await click("rerun");
  await click("stop-run");
  assert.deepEqual(actions.filter(a => a.kind === "stop").map(a => a.id), ["1", "3"]);
  assert.equal(byId("result-text").value, "previous");
  await click("rerun");
  assert.match(byId("result-status").textContent, /Could not finish/);
  assert.equal(byId("result-text").value, "previous");
  await click("rerun");
  window.dispatchEvent(new Event("blur"));
  finish({ result: { id: "5", text: "too late" } });
  await settle();
  assert.equal(actions.at(-1).kind, "cancel");
  assert.equal(byId("result-text").value, "previous");
});

test("audio recording gates Run, preserves the last take on cancellation and submits no audio over the form bridge", async () => {
  const { actions, byId, settle } = await inputFormFixture([
    { modality: "audio", label: "Voice", methods: ["file", "microphone"], required: true },
  ], {}, ({ command }) => {
    if (command?.op === "start") return { id: "take" };
    if (command?.op === "status") return { ready: true, elapsed_ms: 3300, limit_ms: 120000 };
    if (command?.op === "stop") return { name: "Recording.wav", audio: "synthetic", elapsed_ms: 3300 };
  });
  const click = async control => { control.dispatchEvent(new Event("click")); await settle(); };
  const field = byId("form-fields").children[0];
  const [record, cancel, play, time] = byId("form-tools").children.find(c => c.className === "audio-recorder").children;
  const [file, remove] = field.children.find(c => c.className === "form-actions").children;
  const run = byId("form-submit");
  assert.deepEqual(actions, []);
  assert.equal(run.disabled, true);
  await click(record);
  assert.equal(record.textContent, "Stop recording");
  assert.equal(file.disabled, true);
  assert.equal(time.textContent, "0:03 / 2:00");
  await click(record);
  assert.equal(play.hidden, false);
  assert.equal(run.disabled, false);
  await click(record);
  assert.equal(run.disabled, true);
  await click(cancel);
  assert.equal(run.disabled, false);
  assert.equal(record.textContent, "Record again");
  assert.equal(play.hidden, false);
  byId("form-content").dispatchEvent(new Event("submit", { cancelable: true }));
  await settle();
  assert.deepEqual(actions.at(-1), { kind: "submit", text: null });
  assert.deepEqual(actions.slice(0,-1).map(a => a.command.op), ["start","status","stop","start","status","cancel"]);
  assert.ok(actions.every(a => !JSON.stringify(a).includes("synthetic")));
  await click(remove);
  assert.equal(play.hidden, true);
  assert.equal(run.disabled, true);
});

test("a late start is cancelled after dismissal and a denied microphone does not replace an uploaded file", async () => {
  let resolveStart;
  let attempt = 0;
  const { actions, byId, settle } = await inputFormFixture([
    { modality: "audio", label: "Voice", methods: ["file","microphone"], required: true }
  ], {audio:"existing.wav"}, ({command}) => {
    if (command?.op === "start") {
      if (++attempt === 1) throw "recordingPermission";
      return new Promise(resolve => { resolveStart = resolve; });
    }
  });
  const field = byId("form-fields").children[0];
  const [record,,,,message] = byId("form-tools").children.find(c => c.className === "audio-recorder").children;
  const click = async control => { control.dispatchEvent(new Event("click")); await settle(); };
  await click(record);
  assert.match(message.textContent, /microphone access/);
  assert.equal(byId("form-submit").disabled, false);
  assert.equal(field.children.find(c=>c.className === "form-attachment").textContent, "existing.wav");
  await click(record);
  await click(byId("form-close"));
  resolveStart({id:"late"});
  await settle();
  assert.deepEqual({...actions.at(-1).command}, {op:"cancel",id:"late"});
});

test("the document field uses a file picker, gates submission and keeps the question separate", async () => {
  const { actions, byId, settle } = await inputFormFixture([
    { modality: "document", label: "Report", methods: ["file"], required: true },
    { modality: "text", label: "Question", methods: ["typing"], required: true },
  ], {}, () => ({ name: "order.xlsx", document: { status: "complete", format: "xlsx", count: 2 } }));
  const [field] = byId("form-fields").children;
  const [choose, remove] = field.children.find(c => c.className === "form-actions").children;
  const click = async control => { control.dispatchEvent(new Event("click")); await settle(); };
  await click(choose);
  assert.deepEqual(actions[0], { kind: "file", modality: "document" });
  assert.equal(choose.textContent, "Replace file");
  assert.equal(byId("form-submit").disabled, true);
  const typed = byId("form-editor").children.find(c => c.tag === "textarea");
  typed.value = "How many?";
  typed.dispatchEvent(new Event("input"));
  assert.equal(byId("form-submit").disabled, false);
  byId("form-content").dispatchEvent(new Event("submit", { cancelable: true }));
  await settle();
  assert.deepEqual(actions.at(-1), { kind: "submit", text: "How many?" });
  await click(remove);
  assert.deepEqual(actions.at(-1), { kind: "remove", modality: "document", id: "1" });
  assert.equal(byId("form-submit").disabled, true);
});

test("form shows parsing status and keeps the previous document if parsing fails", async () => {
  let picks = 0;
  const { byId, settle } = await inputFormFixture([
    { modality: "file", label: "Report", methods: ["file"], required: true }
  ], {}, () => {
    if (++picks > 1) throw "document_invalid";
    return { name: "report.docx", document: { status: "complete", format: "docx", count: 5 } };
  });
  const field = byId("form-fields").children[0];
  const choose = field.children.find(c => c.className === "form-actions").children[0];
  const label = field.children.find(c => c.className === "form-attachment");
  choose.dispatchEvent(new Event("click"));
  await settle();
  assert.match(label.textContent, /report.docx.*Parsed locally.*5 paragraphs/);
  choose.dispatchEvent(new Event("click"));
  await settle();
  assert.match(label.textContent, /report.docx.*Parsed locally/);
  assert.match(byId("form-status").textContent, /damaged document/);
  assert.equal(byId("form-submit").disabled, false);
});

test("whole files are independent of images and cancelling replacement keeps the current file", async () => {
  const replies = [{ name: "<orders>.xlsx · 30 B" }, null, { name: "new.xlsx · 90 B" }];
  const { actions, byId, settle } = await inputFormFixture([
    { modality: "file", label: "Orders", methods: ["file"], required: true },
    { modality: "image", label: "Image", methods: ["file"], required: true },
  ], { image: "sample.png" }, (action) => action.kind === "file" ? replies.shift() : null);
  const [field, image] = byId("form-fields").children;
  const [choose, remove] = field.children.find(({ className }) => className === "form-actions").children;
  const label = (group) => group.children.find(({ className }) => className === "form-attachment").textContent;
  const click = async (control) => { control.dispatchEvent(new Event("click")); await settle(); };
  assert.equal(byId("form-submit").disabled, true);
  await click(choose);
  assert.deepEqual(actions[0], { kind: "file", modality: "file" });
  assert.equal(byId("form-submit").disabled, false);
  assert.equal(choose.textContent, "Replace file");
  await click(choose);
  assert.equal(label(field), "<orders>.xlsx · 30 B");
  await click(choose);
  assert.equal(label(field), "new.xlsx · 90 B");
  byId("form-content").dispatchEvent(new Event("submit", { cancelable: true }));
  await settle();
  assert.deepEqual(actions.at(-1), { kind: "submit", text: null });
  await click(remove);
  assert.equal(label(image), "sample.png");
  assert.equal(byId("form-submit").disabled, true);
});

test("the input form blocks submission until all required text and attachments are present", async () => {
  const { actions, byId, settle } = await inputFormFixture([
    { modality: "text", label: "Notes", required: true, methods: ["paste"] },
    { modality: "image", label: "Reference", required: true, methods: ["file"] },
    { modality: "audio", label: "Recording", required: false, methods: ["file"] },
  ], {}, (action) => action.kind === "file" ? { name: "reference.png" } : null);
  const [, imageField] = byId("form-fields").children;
  const input = byId("form-editor").children.find(({ tag }) => tag === "textarea");
  const [choose, remove] = imageField.children.find(({ className }) => className === "form-actions").children;
  const submit = byId("form-submit");
  const send = () => byId("form-content").dispatchEvent(new Event("submit", { cancelable: true }));
  const paste = (value) => input.dispatchEvent(Object.assign(new Event("paste", { cancelable: true }), {
    clipboardData: { getData: () => value },
  }));

  assert.equal(submit.disabled, true);
  assert.match(byId("form-requirements").textContent, /Notes, Reference/);
  paste(" \n ");
  send();
  assert.deepEqual(actions, []);
  paste("Draft notes");
  assert.equal(submit.disabled, true);
  assert.equal(byId("form-requirements").textContent, "Missing: Reference");
  choose.dispatchEvent(new Event("click"));
  assert.equal(submit.disabled, true);
  await settle();
  assert.equal(submit.disabled, false);
  send();
  await settle();
  assert.deepEqual(actions.at(-1), { kind: "submit", text: "Draft notes" });
  remove.dispatchEvent(new Event("click"));
  await settle();
  assert.equal(submit.disabled, true);
  send();
  assert.equal(actions.filter(({ kind }) => kind === "submit").length, 1);
});

test("the input form accepts unnamed pasted media and requires data even when every field is optional", async () => {
  const { actions, byId, settle } = await inputFormFixture([
    { modality: "image", label: "Reference", required: false, methods: ["file", "paste", "screenshot"] },
  ], { image: "" });
  const [field] = byId("form-fields").children;
  const remove = field.children.find(({ className }) => className === "form-actions").children.at(-1);
  assert.equal(byId("form-submit").disabled, false);
  remove.dispatchEvent(new Event("click"));
  await settle();
  assert.equal(byId("form-submit").disabled, true);
  assert.equal(byId("form-requirements").textContent, "Add some input to run this workflow.");
  byId("form-content").dispatchEvent(new Event("submit", { cancelable: true }));
  assert.deepEqual(actions, [{ kind: "remove", modality: "image", id: "1" }]);
});


test("a native drop preserves separate documents and their warnings alongside an image", async () => {
  const { actions, byId, settle, window } = await inputFormFixture([
    { modality: "document", label: "Report", methods: ["file"], required: true },
    { modality: "image", label: "Chart", methods: ["file"], required: false },
  ], {}, action => action.kind === "drop" ? { items: [
    { id: "first", modality: "document", name: "<report>.docx" },
    { id: "second", modality: "document", name: "budget.xlsx", document: { status: "partial", format: "xlsx", count: 1 } },
    { id: "third", modality: "image", name: "chart.png" },
  ] } : null, true);
  assert.match(byId("form-feedback").children.at(-1).textContent, /all parsed documents together/);
  const event = () => Object.assign(new Event("form-drop"), { detail: "native-token" });
  window.dispatchEvent(event());
  window.dispatchEvent(event());
  await settle();
  assert.deepEqual(actions, [{ kind: "drop", token: "native-token" }]);
  assert.equal(byId("files").children.length, 3);
  assert.equal(byId("files").children[0].children[1].textContent, "<report>.docx");
  const summaries = byId("form-fields").children[0].children.find(c => c.className === "form-attachment");
  assert.match(summaries.textContent, /^#1 · <report>.docx\n#2 · budget.xlsx/);
  assert.match(byId("form-warnings").textContent, /budget.xlsx.*XLSX/);
  assert.equal(byId("form-requirements").textContent, "");
  assert.equal(byId("form-submit").disabled, false);
  const submit = () => byId("form-content").dispatchEvent(new Event("submit", { cancelable: true }));
  submit();
  await settle();
  assert.deepEqual(actions.at(-1), { kind: "submit", text: null });
  byId("files").children[1].children.at(-1).dispatchEvent(new Event("click"));
  await settle();
  assert.deepEqual(actions.at(-1), { kind: "remove", modality: "document", id: "second" });
  assert.equal(summaries.textContent, "#1 · <report>.docx");
  assert.equal(byId("files").children.length, 2);
  assert.equal(byId("form-warnings").textContent, "");
  assert.equal(byId("form-submit").disabled, false);
  submit();
  await settle();
  assert.deepEqual(actions.at(-1), { kind: "submit", text: null });
});

test("all image controls share the required image field without replacing the question", async () => {
  for (const entry of ["file", "drop", "paste_image", "shortcut", "screenshot"]) {
    const { byId, actions, settle, window, document } = await inputFormFixture([
      { modality: "image", label: "Chart", methods: ["file", "paste", "screenshot"], required: true },
      { modality: "text", label: "Question", methods: ["paste"], required: true },
    ], {}, () => ({ name: "chart.png", modality: "image" }));
    const typed = byId("form-editor").children[0];
    typed.dispatchEvent(Object.assign(new Event("paste"), { clipboardData: { getData: () => "Which bar?" } }));
    const pick = byId("choose");
    const paste = byId("form-tools").children.find(node => node.id === "form-paste-image");
    const capture = byId("form-tools").children.find(node => node.id === "form-capture");
    assert.equal(pick.hidden, false);
    assert.ok(paste && capture);
    assert.equal(byId("form-submit").disabled, true);
    assert.deepEqual(actions, []);
    if (entry === "drop") {
      window.dispatchEvent(Object.assign(new Event("form-drop"), { detail: "native-token" }));
    } else if (entry === "shortcut") {
      const event = Object.assign(new Event("paste", { cancelable: true }), {
        clipboardData: { items: [{ type: "image/png" }], getData: () => "" },
      });
      typed.dispatchEvent(event);
      document.dispatchEvent(event);
      assert.equal(event.defaultPrevented, true);
    } else {
      ({ file: pick, paste_image: paste, screenshot: capture })[entry].dispatchEvent(new Event("click"));
    }
    await settle();
    assert.equal(typed.value, "Which bar?");
    assert.deepEqual(actions.map(action => action.kind), [entry === "shortcut" ? "paste_image" : entry]);
    assert.equal(byId("form-submit").disabled, false);
  }
});

test("the form respects controls authorized by the host and gates required text and image", async () => {
  for (const methods of [["file"], ["screenshot"], ["file", "screenshot"]]) {
    for (const method of methods) {
      const { byId, actions, settle } = await inputFormFixture([
        { modality: "image", label: "Chart", methods, required: true },
        { modality: "text", label: "Question", methods: ["typing"], required: true },
      ], {}, action => action.kind === method ? { name: "chart.png", modality: "image" } : null);
      const pick = byId("choose");
      const capture = byId("form-tools").children.find(node => node.id === "form-capture");
      assert.equal(pick.hidden, !methods.includes("file"));
      assert.equal(Boolean(capture), methods.includes("screenshot"));
      const submit = () => byId("form-content").dispatchEvent(new Event("submit", { cancelable: true }));
      const typed = byId("form-editor").children[0];
      typed.value = "Which bar is tallest?";
      typed.dispatchEvent(new Event("input"));
      assert.equal(byId("form-submit").disabled, true);
      submit();
      assert.deepEqual(actions, []);
      (method === "file" ? pick : capture).dispatchEvent(new Event("click"));
      await settle();
      assert.deepEqual(actions, [{ kind: method }]);
      assert.equal(byId("form-submit").disabled, false);
      submit();
      await settle();
      assert.deepEqual(actions.at(-1), { kind: "submit", text: typed.value });
    }
  }
});

test("multiple documents from the picker coexist with one audio and one visual input", async () => {
  for (const [first, second] of [["audio", "audio"], ["video", "video"], ["image", "video"]]) {
    const fields = ["audio", "video", "image", "document"].map(modality => ({
      modality, label: modality, methods: ["file"], required: modality === "document",
    }));
    const { actions, byId, settle } = await inputFormFixture(fields, {}, action =>
      action.kind === "file" ? { items: [
        { id: "doc1", modality: "document", name: "one.pdf" },
        { id: "doc2", modality: "document", name: "two.docx" },
        { id: "a", modality: first, name: "first" },
        { id: "b", modality: second, name: "second" },
      ] } : null);
    byId("choose").dispatchEvent(new Event("click"));
    await settle();
    assert.deepEqual(actions, [{ kind: "file" }]);
    assert.equal(byId("files").children.length, 4);
    assert.match(byId("form-requirements").textContent, /one attachment/);
    const submit = () => byId("form-content").dispatchEvent(new Event("submit", { cancelable: true }));
    submit();
    assert.equal(actions.length, 1);
    byId("files").children[3].children.at(-1).dispatchEvent(new Event("click"));
    await settle();
    assert.deepEqual(actions.at(-1), { kind: "remove", modality: second, id: "b" });
    assert.equal(byId("files").children.length, 3);
    assert.equal(byId("form-submit").disabled, false);
    submit();
    await settle();
    assert.deepEqual(actions.at(-1), { kind: "submit", text: null });
  }
});

test("failed drops keep the text and prior attachments and release the busy state", async () => {
  const { actions, byId, settle, window } = await inputFormFixture([
    { modality: "text", label: "Question", methods: ["typing"], required: true },
    { modality: "document", label: "Report", methods: ["file"], required: true },
  ], { document: "sample.pdf" }, action => {
    if (action.kind === "drop") throw "document_invalid";
  });
  const input = byId("form-editor").children[0];
  input.value = "Which pages?";
  input.dispatchEvent(new Event("input"));
  window.dispatchEvent(Object.assign(new Event("form-drop"), { detail: "native-token" }));
  assert.equal(byId("form-submit").disabled, true);
  await settle();
  assert.match(byId("form-status").textContent, /damaged document/);
  assert.equal(input.disabled, false);
  assert.equal(byId("files").children[0].children[1].textContent, "sample.pdf");
  assert.equal(byId("form-submit").disabled, false);
  byId("form-content").dispatchEvent(new Event("submit", { cancelable: true }));
  await settle();
  assert.deepEqual(actions.at(-1), { kind: "submit", text: "Which pages?" });
});

test("only file-enabled fields appear in the grid, independently of capture controls", async () => {
  const { actions, byId, settle, window } = await inputFormFixture([
    { modality: "document", label: "Report", methods: ["file"], required: true },
    { modality: "image", label: "Picture", methods: ["screenshot"], required: false },
    { modality: "audio", label: "Voice", methods: ["microphone"], required: false },
  ], { document: "report.pdf" }, action => {
    if (action.kind === "drop" || action.kind === "file") throw "workflowFormFileType";
  });
  assert.equal(byId("form-types").textContent, "Document");
  assert.ok(byId("form-tools").children.some(node => node.id === "form-capture"));
  assert.ok(byId("form-tools").children.some(node => node.className === "audio-recorder"));
  window.dispatchEvent(Object.assign(new Event("form-enter"), { detail: false }));
  assert.match(byId("drop-label").textContent, /Unsupported/);
  assert.deepEqual(actions, []);
  window.dispatchEvent(new Event("form-leave"));
  assert.match(byId("drop-label").textContent, /Release/);
  window.dispatchEvent(Object.assign(new Event("form-drop"), { detail: "blocked" }));
  await settle();
  assert.match(byId("form-status").textContent, /Unsupported.*Document/);
  assert.equal(byId("files").children.length, 1);
  byId("more").dispatchEvent(new Event("click"));
  await settle();
  assert.match(byId("form-status").textContent, /Unsupported.*Document/);
  assert.equal(byId("files").children[0].children[1].textContent, "report.pdf");
  assert.equal(byId("form-submit").disabled, false);
});

test("file-only media do not enable capture or accept clipboard images", async () => {
  const { byId, actions, document } = await inputFormFixture([
    { modality: "audio", label: "Voice", methods: ["file"], required: false },
    { modality: "image", label: "Image", methods: ["file"], required: false },
  ]);
  assert.equal(byId("form-types").textContent, "Audio · Image");
  assert.equal(byId("form-editor").children.length, 0);
  assert.equal(byId("form-tools").children.length, 0);
  document.dispatchEvent(Object.assign(new Event("paste"), {
    clipboardData: { items: [{ type: "image/png" }] },
  }));
  assert.deepEqual(actions, []);
});

test("text-only forms omit the grid and ignore file drops and composing shortcuts", async () => {
  const { actions, byId, window, document } = await inputFormFixture([
    { modality: "text", label: "Draft", methods: ["typing"], required: true },
  ]);
  assert.equal(byId("choose").hidden, true);
  window.dispatchEvent(Object.assign(new Event("form-drop"), { detail: "ignored" }));
  const input = byId("form-editor").children[0];
  input.value = "synthetic";
  input.dispatchEvent(new Event("input"));
  let submitted = false;
  byId("form-content").requestSubmit = () => { submitted = true; };
  const enter = isComposing => document.dispatchEvent(Object.assign(new Event("keydown"), {
    key: "Enter", ctrlKey: true, isComposing,
  }));
  enter(true);
  assert.equal(submitted, false);
  enter(false);
  assert.equal(submitted, true);
  assert.deepEqual(actions, []);
});

test("the workflow conversation applies the Agent's binding for an attached input file", async () => {
  const file = { id: "reference-file", revision: "saved", name: "reference.png", kind: "file" };
  const focused = { id: "focused_text", revision: "builtin", name: "Focused text", kind: "focused_text" };
  const referencePath = "C:\\Pictures\\reference.png";
  const draft = polishFixture();
  draft.nodes[0].sources = { focused: "focused_text", reference: "file" };
  let bound = false;
  const { byId, requests, settle } = await openBuiltInPolish(polishFixture(), (action) => {
    if (action === "workflow_input_entry_choose_file") return referencePath;
    if (action === "workflow_input_entries" && bound) return [focused, file];
    if (action === "workflow_generate") {
      bound = true;
      return { draft, entry_bindings: { focused: focused.id, reference: file.id }, message: "Ready" };
    }
  });
  byId("workflow-attach-input-file").dispatchEvent(new Event("click"));
  await settle();
  assert.equal(byId("workflow-attached-input-file").textContent, file.name);
  byId("workflow-request").value = "Bind the attached reference file.";
  byId("workflow-generate").dispatchEvent(new Event("click"));
  await settle();
  const generated = requests.find(({ action }) => action === "workflow_generate");
  assert.equal(generated.value.input_file, referencePath);
  assert.equal(byId("workflow-entry-bindings").children[1].children[1].value, file.id);
  assert.equal(byId("workflow-freeze").disabled, false);
  byId("workflow-freeze").dispatchEvent(new Event("click"));
  await settle();
  const frozen = requests.find(({ action }) => action === "workflow_freeze");
  assert.deepEqual({ ...frozen.value.entry_bindings }, { focused: focused.id, reference: file.id });
  assert.equal(JSON.stringify(frozen.value.workflow).includes(referencePath), false);
});

test("microphone is opt-in in Data entries and the workflow acquisition test receives only its own recording", async () => {
  const mic = {id:"microphone", revision:"builtin", name:"Microphone", kind:"microphone"};
  const draft = {version:5, name:"Voice", nodes:[{id:"input",type:"input",script:"scripts/read.js",
    modalities:["audio"],requires:["audio"],sources:{voice:"microphone"}}],routes:[],wires:[]};
  const { byId, requests, settle } = await openBuiltInPolish(null, (action, value) => {
    if (action === "workflow_input_entries") return [mic];
    if (action === "workflow_input_methods") return [{kind:"microphone",modalities:["audio"]}];
    if (action === "workflow_generate") return {draft};
    if (action === "workflow_input_probe") return {result:{status:"ready"}, preview:{audio:true}};
    if (action === "workflow_recording") {
      if (value.op === "start") return {id:"session"};
      if (value.op === "status") return {ready:true,elapsed_ms:1000,limit_ms:120000};
      if (value.op === "stop") return {audio:"synthetic-voice",elapsed_ms:1000};
      return null;
    }
  });
  const click = async el => { el.dispatchEvent(new Event("click")); await settle(); };
  const choose = id => click(byId("workflow-" + id));
  await choose("entries-open");
  await choose("entry-category-audio");
  assert.equal(byId("workflow-entry-kind").value,"microphone");
  assert.equal(byId("workflow-entry-probe").hidden,true);
  assert.ok(!requests.some(r=>r.action === "workflow_recording"));
  await click(byId("workflow-microphone").children.at(-1).children[0]);
  await choose("entries-back");
  assert.equal(requests.filter(r=>r.action === "workflow_recording").at(-1).value.op,"cancel");
  await choose("back");
  await choose("new");
  byId("workflow-request").value = "Take a voice note";
  await choose("generate");
  assert.equal(byId("workflow-launch-condition").value,"open_form");
  assert.equal(byId("workflow-entry-bindings").children[0].children[1].value,"microphone");
  const button = byId("workflow-input-microphone").children.at(-1).children[0];
  await click(button);
  await click(button);
  assert.equal(requests.find(r=>r.action === "workflow_input_probe").value.microphone, "synthetic-voice");
  assert.ok(requests.filter(r=>r.action !== "workflow_input_probe").every(r=>!JSON.stringify(r).includes("synthetic-voice")));
  await choose("input-probe");
  assert.equal(requests.filter(r=>r.action === "workflow_input_probe").at(-1).value.microphone, undefined);
});

test("document workflow displays its required modality and requests a one-off document test", async () => {
  const draft = { version: 8, name: "Document input", nodes: [{ id: "input", type: "input",
    modalities: ["document"], script: "scripts/read.js", sources: { source: "file" }, requires: ["document"] }],
    routes: [], wires: [] };
  const { byId, requests, settle } = await openBuiltInPolish(null, action => {
    if (action === "workflow_generate") return { draft };
    if (action === "workflow_debug") return null;
  });
  const click = async id => { byId("workflow-" + id).dispatchEvent(new Event("click")); await settle(); };
  await click("back");
  await click("new");
  byId("workflow-request").value = "Require a document";
  await click("generate");
  assert.equal(byId("workflow-debug-file").hidden, false);
  assert.equal(byId("workflow-debug").hidden, true);
  assert.equal(byId("workflow-launch-inputs").children[0].textContent, "Document · Required");
  byId("workflow-max-tokens").value = "12000";
  byId("workflow-max-tokens").dispatchEvent(new Event("input"));
  await click("debug-file");
  const request = requests.find(({ action }) => action === "workflow_debug").value;
  assert.equal(request.max_output_tokens, 12000);
  assert.equal(request.choose_file, true);
  assert.equal(request.workflow.nodes[0].modalities[0], "document");
  assert.equal(request.workflow.nodes[0].sources.source, "file");
});

test("version 7 previews request a one-off native file without saving a binding", async () => {
  const draft = { version: 7, name: "Read a file", nodes: [{ id: "input", type: "input", modalities: ["file"],
    script: "scripts/read.js", sources: { document: "file" }, requires: ["file"] }], routes: [], wires: [] };
  const { byId, requests, settle } = await openBuiltInPolish(null, (action) => {
    if (action === "workflow_generate") return { draft };
    if (action === "workflow_debug") return null;
  });
  const click = async (id) => { byId("workflow-" + id).dispatchEvent(new Event("click")); await settle(); };
  await click("back");
  await click("new");
  byId("workflow-launch-condition").value = "open_form";
  byId("workflow-request").value = "Read a document";
  await click("generate");
  assert.equal(byId("workflow-debug-file").hidden, false);
  assert.equal(byId("workflow-debug").hidden, true);
  assert.equal(byId("workflow-launch-inputs").children[0].textContent, "File · Required");
  await click("debug-file");
  const request = requests.find(({ action }) => action === "workflow_debug").value;
  assert.equal(request.choose_file, true);
  assert.equal(request.source, null);
  assert.equal(request.real_actions, false);
  assert.ok(requests.every(({ action }) => action !== "workflow_test_case_save"));
});

test("the editor shows screenshot controls and keeps a manual launch choice across Agent turns", async () => {
  const draft = { version: 6, name: "Capture", nodes: [{ id: "input", type: "input", mode: "interactive",
    modalities: ["image", "text"], fields: [
      { modality: "image", label: "Region", required: true, methods: ["file", "paste", "screenshot"] },
      { modality: "text", label: "Question", required: false, methods: ["typing", "paste"] },
    ] }], routes: [], wires: [] };
  const { byId, requests, settle } = await openBuiltInPolish(null, (action) => {
    if (action === "workflow_generate") return { draft, launch_condition: "open_form" };
  });
  const click = async (id) => { byId("workflow-" + id).dispatchEvent(new Event("click")); await settle(); };
  await click("back");
  await click("new");
  byId("workflow-request").value = "Take a screenshot";
  await click("generate");
  const launch = byId("workflow-launch-condition");
  assert.equal(launch.value, "open_form");
  assert.deepEqual(byId("workflow-interactive-fields").children.map(item => item.textContent),
    ["Region · Image · Required · Choose file · Paste · Take screenshot", "Question · Text · Optional · Type · Paste"]);
  launch.value = "match_input";
  launch.dispatchEvent(new Event("change"));
  byId("workflow-request").value = "Update the description";
  await click("generate");
  const sent = requests.filter(({ action }) => action === "workflow_generate").at(-1).value;
  assert.equal(sent.launch_edited, true);
  assert.equal(sent.launch_condition, "match_input");
  assert.equal(launch.value, "match_input");
});

test("the editor freezes a launch setting independently of the generated graph", async () => {
  const html = rendererSource("settings.html");
  const tools = html.match(/<aside id="workflow-tools"[^>]*>([\s\S]*?)<\/aside>/)?.[1];
  assert.match(tools, /id="workflow-launch-condition"[\s\S]*id="workflow-parameters"/);
  assert.equal([...html.matchAll(/id="workflow-launch-condition"/g)].length, 1);
  const graph = { version: 5, name: "Notes", nodes: [{ id: "input", type: "input", modalities: ["text"],
    script: "scripts/read.js", sources: { fixed: "file" }, requires: ["text"] }], routes: [], wires: [] };
  let generated = graph;
  const { byId, requests, settle } = await openBuiltInPolish(null, (action) => {
    if (action === "workflow_generate") return { draft: generated };
  });
  const choose = byId("workflow-launch-condition");
  const select = (value) => { choose.value = value; choose.dispatchEvent(new Event("change")); };
  const click = async (id) => { byId(id).dispatchEvent(new Event("click")); await settle(); };
  const latest = (action) => requests.filter((request) => request.action === "workflow_" + action).at(-1)?.value;

  assert.equal(choose.value, "match_input");
  await click("workflow-back");
  await click("workflow-new");
  assert.equal(choose.value, "match_input");
  assert.equal(byId("workflow-composer").hidden, false);
  select("open_form");
  byId("workflow-request").value = "Format my notes.";
  await click("workflow-generate");
  assert.ok(!Object.hasOwn(latest("generate").request, "launch_condition"));
  assert.equal(byId("workflow-freeze").disabled, false);
  assert.equal(byId("workflow-freeze").textContent, "Publish to list");
  assert.deepEqual(byId("workflow-launch-inputs").children.map(({ textContent }) => textContent), ["Text · Required"]);
  await click("workflow-freeze");
  assert.equal(latest("freeze").launch_condition, "open_form");
  assert.deepEqual(latest("freeze").workflow, graph);

  select("match_input");
  assert.equal(byId("workflow-generate").disabled, true);
  assert.equal(byId("workflow-freeze").disabled, false);
  assert.equal(byId("workflow-freeze").textContent, "Save settings");
  await click("workflow-freeze");
  assert.equal(latest("freeze").launch_condition, "match_input");
  assert.deepEqual(latest("freeze").workflow, graph);
  assert.equal(requests.filter(({ action }) => action === "workflow_generate").length, 1);
  await click("workflow-back");
  byId("workflow-list").children[0].children[0].dispatchEvent(new Event("click"));
  await settle();
  assert.equal(choose.value, "match_input");
  generated = { ...graph, name: "Revised notes" };
  select("open_form");
  byId("workflow-request").value = "Improve the formatting.";
  await click("workflow-generate");
  assert.equal(byId("workflow-freeze").textContent, "Publish update");
  assert.match(byId("workflow-save-state").textContent, /list still uses the published version/);
  assert.deepEqual(latest("freeze").workflow, graph);
  await click("workflow-freeze");
  assert.deepEqual(latest("freeze").workflow, generated);
});

test("leaving a changed workflow can keep editing, discard or save the launch setting", async () => {
  const { byId, requests, settle } = await openBuiltInPolish();
  const editor = byId("workflow-editor");
  const dialog = byId("workflow-leave-dialog");
  const choose = byId("workflow-launch-condition");
  const click = async (id) => { byId("workflow-" + id).dispatchEvent(new Event("click")); await settle(); };
  const edit = () => {
    choose.value = "open_form";
    choose.dispatchEvent(new Event("change"));
  };
  const reopen = async () => {
    byId("workflow-list").children[0].children[0].dispatchEvent(new Event("click"));
    await settle();
  };
  assert.equal(byId("workflow-freeze").disabled, true);
  edit();
  assert.equal(byId("workflow-save-state").textContent, "Unsaved changes");
  await click("back");
  assert.equal(dialog.open, true);
  await click("leave-continue");
  assert.equal(editor.hidden, false);
  assert.equal(choose.value, "open_form");
  await click("back");
  await click("leave-discard");
  assert.equal(editor.hidden, true);
  assert.ok(requests.every(({ action }) => action !== "workflow_freeze"));
  await reopen();
  assert.equal(choose.value, "match_input");
  edit();
  await click("back");
  await click("leave-save");
  assert.equal(editor.hidden, true);
  await reopen();
  assert.equal(choose.value, "open_form");
  assert.equal(byId("workflow-save-state").textContent, "Settings saved");
});

function renameDraft(byId, name) {
  const input = byId("workflow-rename-input");
  if (!byId("workflow-rename-dialog").open) byId("workflow-rename").dispatchEvent(new Event("click"));
  input.value = name;
  input.dispatchEvent(new Event("input"));
  byId("workflow-rename-form").dispatchEvent(new Event("submit", { cancelable: true }));
}

test("local rename validates custom drafts and keeps the published name until the user publishes", async () => {
  const builtIn = await openBuiltInPolish();
  assert.equal(builtIn.byId("workflow-rename").hidden, true);
  renameDraft(builtIn.byId, "Locked");
  assert.equal(builtIn.byId("workflow-name").textContent, "Polish text");
  const original = { ...polishFixture(), name: "Notes" };
  const { byId, requests, focused, settle } = await openBuiltInPolish(original);
  const ui = name => byId("workflow-" + name);
  const click = async name => { ui(name).dispatchEvent(new Event("click")); await settle(); };
  const listItem = () => ui("list").children[0].children[0];
  const initial = requests.length;
  await click("rename");
  assert.equal(focused(), ui("rename-input"));
  assert.equal(ui("rename-input").value, original.name);
  assert.equal(ui("rename-apply").disabled, true);
  for (const invalid of ["  ", "汉".repeat(81), "a\0b"]) {
    renameDraft(byId, invalid);
    assert.equal(ui("rename-dialog").open, true);
    assert.equal(ui("rename-error").hidden, false);
  }
  await click("rename-cancel");
  assert.equal(ui("freeze").disabled, true);
  renameDraft(byId, "汉".repeat(80));
  assert.equal(ui("rename-dialog").open, false);
  renameDraft(byId, "Notes");
  assert.equal(ui("freeze").disabled, true);
  renameDraft(byId, "  <Draft>  ");
  assert.equal(ui("name").textContent, "<Draft>");
  assert.equal(listItem().textContent, original.name);
  assert.equal(ui("freeze").dataset.i18n, "workflowPublishUpdate");
  assert.equal(requests.length, initial);
  await click("back");
  assert.equal(ui("leave-dialog").open, true);
  await click("leave-discard");
  listItem().dispatchEvent(new Event("click"));
  await settle();
  assert.equal(ui("name").textContent, original.name);
  renameDraft(byId, "Updated");
  await click("back");
  await click("leave-save");
  assert.equal(listItem().textContent, "Updated");
  const saved = requests.find(r => r.action === "workflow_freeze").value.workflow;
  assert.deepEqual(structuredClone(saved), { ...original, name: "Updated" });
  assert.ok(requests.every(r => !["workflow_generate", "workflow_debug"].includes(r.action)));
});

test("consecutive local renames retain the earlier trial and revision through a failed Agent request", async () => {
  const draft = { ...polishFixture(), name: "Notes" };
  const trial = { id: "trial", revision: "r1", report: { nodes: [] } };
  let step = 0;
  const { byId, requests, window, settle } = await openBuiltInPolish(draft, (action, value) => {
    if (action === "workflow_report_view") return { workflow: draft, record: trial };
    if (action !== "workflow_generate") return;
    if (++step === 1) return { draft, revision: "r1", trial };
    if (step === 2) throw "workflowAgentInvalid";
    return { draft: value.request.draft, revision: "r2" };
  });
  const generate = async instruction => {
    byId("workflow-request").value = instruction;
    byId("workflow-generate").dispatchEvent(new Event("click"));
    await settle();
    return requests.filter(r => r.action === "workflow_generate").at(-1).value;
  };
  await generate("Preview");
  renameDraft(byId, "Short");
  renameDraft(byId, "Daily");
  assert.equal(step, 1);
  assert.equal(byId("workflow-debug-result").children[0].textContent, window.synumiMessages.en.workflowTrialBeforeRename);
  byId("workflow-debug-result").children.at(-1).dispatchEvent(new Event("click"));
  await settle();
  assert.equal(byId("workflow-rename").hidden, true);
  byId("workflow-report-back").dispatchEvent(new Event("click"));
  assert.equal(byId("workflow-rename").hidden, false);
  assert.equal(byId("workflow-rename").disabled, false);
  for (const instruction of ["Rename to Daily and summarize", "Try again"]) {
    const sent = await generate(instruction);
    assert.equal(sent.request.instruction, instruction);
    assert.equal(sent.request.draft.name, "Daily");
    assert.deepEqual(structuredClone(sent.local_rename), { previous_name: "Notes", revision: "r1" });
  }
  assert.ok(!Object.hasOwn(await generate("Preview again"), "local_rename"));
});

test("a stopped Agent cannot overwrite a local name or consume its pending change", async () => {
  const draft = { ...polishFixture(), name: "Notes" };
  let release;
  const pending = new Promise(resolve => { release = resolve; });
  const { byId, requests, settle } = await openBuiltInPolish(draft, action =>
    action === "workflow_generate" ? pending : undefined);
  const click = async id => { byId("workflow-" + id).dispatchEvent(new Event("click")); await settle(); };
  renameDraft(byId, "Short");
  byId("workflow-request").value = "Summarize";
  await click("generate");
  assert.equal(byId("workflow-rename").disabled, true);
  await click("rename");
  assert.equal(byId("workflow-rename-dialog").open, false);
  await click("agent-cancel");
  release({ draft, revision: "late" });
  await settle();
  assert.equal(byId("workflow-name").textContent, "Short");
  byId("workflow-request").value = "Try again";
  await click("generate");
  const attempts = requests.filter(r => r.action === "workflow_generate");
  assert.equal(attempts.length, 2);
  for (const { value } of attempts) {
    assert.deepEqual(structuredClone(value.local_rename), { previous_name: "Notes", revision: null });
  }
});

test("custom workflow parameters render typed controls and retain falsy overrides", async () => {
  const custom = {
    version: 3, name: "Format notes", nodes: [], wires: [], routes: [],
    parameters: {
      count: { type: "number", label: "Maximum items", default: 10, value: 0 },
      prefix: { type: "text", label: "Prefix", default: "Note", value: "" },
      include_date: { type: "boolean", label: "Include date", default: true, value: false },
    },
  };
  const { byId, requests, settle } = await openBuiltInPolish(custom);
  const [count, prefix, date] = byId("workflow-parameter-fields").children.map((row) => row.children[1]);
  assert.deepEqual([count.type, count.value, prefix.type, prefix.value, date.checked], ["number", "0", "text", "", false]);
  count.value = "2.5";
  count.dispatchEvent(new Event("input"));
  prefix.value = "Meeting";
  prefix.dispatchEvent(new Event("input"));
  byId("workflow-freeze").dispatchEvent(new Event("click"));
  await settle();
  const { parameters } = requests.find(({ action }) => action === "workflow_freeze").value.workflow;
  assert.deepEqual([parameters.count.value, parameters.prefix.value, parameters.include_date.value], [2.5, "Meeting", false]);
});

test("the workflow recorder accepts registered shortcuts and can replace or clear the binding when frozen", async () => {
  const { byId, requests, window, settle } = await openBuiltInPolish(null, null, "Ctrl+Alt+R");
  const button = byId("workflow-record-shortcut");
  const input = byId("workflow-shortcut");
  const start = () => { button.focus(); button.dispatchEvent(new Event("click")); };
  start();
  assert.equal(pressShortcut(button, "a", { keyCode: 65 }), true);
  assert.match(byId("workflow-shortcut-help").textContent, /Use a modifier/);
  const registered = Object.assign(new Event("synumi-registered-shortcut"), { detail: "Ctrl+Alt+R" });
  window.dispatchEvent(registered);
  assert.equal(button.getAttribute("data-recording"), undefined);
  assert.equal(input.value, "Ctrl+Alt+R");
  start();
  assert.equal(pressShortcut(button, "+", { keyCode: 187, ctrlKey: true, shiftKey: true }), true);
  assert.equal(input.value, "Ctrl+Shift+=");
  start();
  assert.equal(pressShortcut(button, "Escape"), true);
  assert.equal(input.value, "Ctrl+Shift+=");
  assert.ok(requests.every(({ action }) => action !== "workflow_freeze"));
  byId("workflow-freeze").dispatchEvent(new Event("click"));
  await settle();
  assert.equal(requests.find(({ action }) => action === "workflow_freeze").value.shortcut, "Ctrl+Shift+=");
  input.value = "";
  input.dispatchEvent(new Event("input"));
  assert.equal(byId("workflow-freeze").disabled, false);
  byId("workflow-freeze").dispatchEvent(new Event("click"));
  await settle();
  assert.equal(requests.filter(({ action }) => action === "workflow_freeze").at(-1).value.shortcut, "");
  assert.equal(byId("workflow-list").children[0].children.length, 1);
});

test("Agent fallback and node fallback are visible separately from the workflow result", async () => {
  const { byId, settle, window } = await openBuiltInPolish(polishFixture(), action => {
    if (action === "workflow_generate") return {
      message: "Ready", reasoning_fallback: true,
      trial: { result: "Only the result", report: { nodes: [
        { name: "Summarize", status: "ok", elapsed_ms: 100, model_request: { reasoning_fallback: true } },
        { name: "Show", status: "ok", elapsed_ms: 1 },
      ] } },
    };
  });
  byId("workflow-request").value = "Try this draft";
  byId("workflow-generate").dispatchEvent(new Event("click"));
  await settle();
  const labels = window.synumiMessages.en;
  assert.equal(byId("workflow-dialogue").children.at(-1).textContent, "Ready\n" + labels.workflowAgentReasoningFallback);
  const result = byId("workflow-debug-result").children;
  assert.equal(result[0].textContent, "Only the result");
  const summaries = result.find(el => el.className === "workflow-steps").children.map(row => row.children[0].children[0].textContent);
  assert.ok(summaries[0].includes(labels.workflowNodeReasoningFallback));
  assert.ok(!summaries[1].includes(labels.workflowNodeReasoningFallback));
});

test("the workflow conversation explains expired login and restores the unsent request", async () => {
  const { byId, settle } = await openBuiltInPolish(polishFixture(), (action) => {
    if (action === "workflow_generate") throw "chatgptLoginExpired";
  });
  const request = byId("workflow-request");
  request.value = "Format my draft";
  byId("workflow-generate").dispatchEvent(new Event("click"));
  await settle();
  assert.equal(request.value, "Format my draft");
  const warning = byId("workflow-status").textContent;
  assert.match(warning, /ChatGPT sign-in expired/);
  assert.match(warning, /Continue with ChatGPT/);
  assert.equal(byId("workflow-dialogue").children.at(-1).textContent, warning);
});

test("the workflow editor distinguishes an unreadable first reply from a failed follow-up", async () => {
  let first = true;
  const { byId, settle, window, requests } = await openBuiltInPolish(null, (action) => {
    if (action !== "workflow_generate") return;
    if (first) throw "workflowAgentInvalid";
    return { draft: { ...polishFixture(), name: "Recovered draft" }, notice: "workflowAgentInvalid" };
  });
  const click = async id => { byId("workflow-" + id).dispatchEvent(new Event("click")); await settle(); };
  await click("back");
  await click("new");
  const request = byId("workflow-request");
  request.value = "Translate the text.";
  await click("generate");
  assert.equal(request.value, "Translate the text.");
  assert.equal(byId("workflow-status").textContent, window.synumiMessages.en.workflowAgentInvalid);
  first = false;
  await click("generate");
  const notice = window.synumiMessages.en.workflowAgentFollowupInvalid;
  assert.equal(byId("workflow-status").textContent, notice);
  assert.equal(byId("workflow-dialogue").children.at(-1).textContent, notice);
  assert.equal(byId("workflow-name").textContent, "Recovered draft");
  assert.equal(byId("workflow-freeze").disabled, false);
  assert.ok(requests.every(({ action }) => action !== "workflow_freeze"));
});

test("a successful preview without a final model message stays in the conversation", async () => {
  const { byId, requests, settle, window } = await openBuiltInPolish(polishFixture(), action => {
    if (action === "workflow_generate") return { message: "", verification: "workflowAgentPreviewPassed" };
  });
  const summary = window.synumiMessages.en.workflowAgentPreviewPassed;
  for (const instruction of ["Test these notes", "Use a shorter title"]) {
    byId("workflow-request").value = instruction;
    byId("workflow-generate").dispatchEvent(new Event("click"));
    await settle();
    assert.equal(byId("workflow-dialogue").children.at(-1).textContent, summary);
  }
  const turns = requests.filter(({ action }) => action === "workflow_generate");
  assert.equal(turns.length, 2);
  assert.equal(turns[1].value.request.recent[0].assistant, summary);
  assert.ok(requests.every(({ action }) => action !== "workflow_freeze"));
});

test("the workflow conversation keeps all turns in the editor and sends only recent turns", async () => {
  const { byId, requests, settle } = await openBuiltInPolish(polishFixture(), (action) => {
    if (action === "workflow_generate") return { message: "Ready", verification: "workflowAgentPreviewPassed" };
  });
  const input = byId("workflow-request");
  for (let turn = 0; turn < 26; turn += 1) {
    input.value = `Edit ${turn} ${"会话 ".repeat(310)}`;
    byId("workflow-generate").dispatchEvent(new Event("click"));
    await settle();
  }
  const submissions = requests.filter(({ action }) => action === "workflow_generate").map(({ value }) => value.request);
  assert.equal(submissions.length, 26);
  assert.ok(submissions.reduce((bytes, { instruction }) => bytes + Buffer.byteLength(instruction), 0) > 32768);
  assert.deepEqual(Array.from(submissions.at(-1).recent, ({ id }) => id), [22, 23, 24, 25]);
  assert.equal(byId("workflow-dialogue").children.length, 52);
  assert.match(byId("workflow-dialogue").children.at(-1).textContent, /Sample run completed/);
  assert.ok(requests.every(({ action }) => action !== "workflow_debug" && action !== "workflow_freeze"));
});

test("workflow progress follows the active request and a stopped request cannot replace the draft", async () => {
  let release;
  const pending = new Promise((resolve) => { release = resolve; });
  const { byId, requests, emit, settle } = await openBuiltInPolish(polishFixture(), (action) =>
    action === "workflow_generate" ? pending : null);
  byId("workflow-request").value = "Repair and verify";
  byId("workflow-generate").dispatchEvent(new Event("click"));
  await settle();
  const { session, request_id, request } = requests.find(({ action }) => action === "workflow_generate").value;
  emit("workflow-agent-progress", { session, request_id: "stale", key: "workflowAgentRetesting" });
  assert.doesNotMatch(byId("workflow-status").textContent, /revised draft/);
  emit("workflow-agent-progress", { session, request_id, key: "workflowAgentRetesting" });
  assert.match(byId("workflow-status").textContent, /revised draft/);
  byId("workflow-agent-cancel").dispatchEvent(new Event("click"));
  await settle();
  assert.ok(requests.some(({ action, value }) => action === "workflow_agent_cancel" && value.request_id === request_id));
  release({ message: "Late reply", draft: { ...request.draft, name: "Unexpected replacement" } });
  await settle();
  assert.equal(byId("workflow-name").textContent, "Polish text");
  assert.match(byId("workflow-status").textContent, /Stopped/);
});

test("setting the interface language saves immediately and restores the previous language on failure", async () => {
  const { byId, requests, window, document, settle } = settingsFixture();
  const language = byId("interface-language");
  await settle();
  assert.equal(language.value, "en");
  assert.equal(language.disabled, false);
  language.value = "zh-TW";
  language.dispatchEvent(new Event("change"));
  await settle();
  assert.deepEqual(requests.at(-1), { action: "language_set", value: "zh-TW" });
  assert.equal(document.documentElement.lang, "zh-TW");
  language.value = "zh-CN";
  language.dispatchEvent(new Event("change"));
  await settle();
  assert.equal(language.value, "zh-TW");
  assert.equal(document.documentElement.lang, "zh-TW");
  assert.equal(byId("interface-language-status").textContent, window.synumiMessages["zh-TW"].saveFailed);
});

test("theme changes save separately and restore the saved choice on failure", async () => {
  const { byId, document, requests, settle, themeOptions } = settingsFixture({ savedTheme: "dark" });
  const theme = byId("interface-theme");
  assert.equal(theme.disabled, true);
  await settle();
  assert.equal(theme.querySelector("input:checked").value, "dark");
  const choose = (value) => {
    for (const option of themeOptions) option.checked = option.value === value;
    const target = theme.querySelector("input:checked");
    theme.dispatchEvent(Object.defineProperty(new Event("change"), "target", { value: target }));
  };
  choose("system");
  assert.equal(theme.disabled, true);
  await settle();
  assert.equal(theme.disabled, false);
  assert.deepEqual(requests.filter(({ action }) => action.endsWith("_save") || action.endsWith("_set")),
    [{ action: "theme_set", value: "system" }]);
  assert.equal(theme.querySelector("input:checked").value, "system");
  assert.equal(document.documentElement.lang, "en");

  choose("light");
  await settle();
  assert.equal(theme.querySelector("input:checked").value, "system");
  assert.equal(byId("interface-theme-status").textContent, "Could not save your preferences.");
});
