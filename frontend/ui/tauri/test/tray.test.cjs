"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const test = require("node:test");
const vm = require("node:vm");
const path = require("node:path");

const source = fs.readFileSync(path.join(__dirname, "../renderer/tray.js"), "utf8");
const markup = fs.readFileSync(path.join(__dirname, "../renderer/tray.html"), "utf8");

test("the tray uses the saved language without changing keyboard navigation", async () => {
  const document = new EventTarget();
  const window = new EventTarget();
  const buttons = [...markup.matchAll(/<button[^>]+data-action="([^"]+)"/g)].map(([, action]) => {
    const button = new EventTarget();
    button.dataset = { action };
    button.focus = () => { document.activeElement = button; };
    return button;
  });
  assert.deepEqual(buttons.map((button) => button.dataset.action), ["settings", "help", "quit"]);
  const actions = [];
  window.synumiLocale = { use: (language) => { document.language = language; } };
  window.__TAURI__ = { core: { invoke: async (_command, { action }) => {
    if (action === "language") return "zh-TW";
    actions.push(action);
  } } };
  document.hasFocus = () => true;
  document.querySelector = () => ({ querySelectorAll: () => buttons });
  vm.runInNewContext(source, { document, window });
  await Promise.resolve();
  assert.equal(document.language, "zh-TW");

  window.dispatchEvent(new Event("focus"));
  assert.equal(document.activeElement, undefined);

  function press(key) {
    const event = new Event("keydown", { cancelable: true });
    event.key = key;
    document.dispatchEvent(event);
    assert.ok(event.defaultPrevented);
  }

  press("ArrowUp");
  assert.equal(document.activeElement, buttons.at(-1));
  press("ArrowDown");
  assert.equal(document.activeElement, buttons[0]);
  document.activeElement = undefined;
  press("ArrowDown");
  assert.equal(document.activeElement, buttons[0]);
  press("End");
  assert.equal(document.activeElement, buttons.at(-1));
  press("Home");
  document.activeElement.dispatchEvent(new Event("click"));
  press("ArrowDown");
  document.activeElement.dispatchEvent(new Event("click"));
  press("Escape");
  assert.deepEqual(actions, ["settings", "help", "dismiss"]);
});
