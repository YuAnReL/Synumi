"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const { setImmediate: settle } = require("node:timers/promises");

const source = fs.readFileSync(path.join(__dirname, "../renderer/screenshot.js"), "utf8");

async function fixture({ form = true, capture = () => ({ image: "AA==" }) } = {}) {
  const calls = [], strokes = [];
  const ctx = {
    clearRect() { strokes.length = 0; }, save() {}, restore() {}, translate() {}, drawImage() {},
    beginPath() {}, moveTo() {}, lineTo() {}, stroke() { strokes.push("line"); }, rect() {},
  };
  class Element extends EventTarget {
    style = {};
    dataset = {};
    classList = { toggle() {} };
    setPointerCapture() {}
    setAttribute() {}
    getContext() { return ctx; }
    toBlob(done) { done(new Blob([strokes.join(",")])); }
    getBoundingClientRect() {
      if (this === node("editor-tools")) return { width: 460, height: 44 };
      if (this === node("capture-region")) return { left: 0, top: 0, width: 1000, height: 800 };
      const style = node("capture-outline").style;
      const left = parseFloat(style.left) * 10, top = parseFloat(style.top) * 8;
      const width = parseFloat(style.width) * 10, height = parseFloat(style.height) * 8;
      return { left, top, width, height, right: left + width, bottom: top + height };
    }
  }
  const nodes = new Map();
  function node(id) {
    if (!nodes.has(id)) nodes.set(id, new Element());
    return nodes.get(id);
  }
  const buttons = ["pen", "crop"].map(tool => {
    node(tool).dataset.tool = tool;
    return node(tool);
  });
  node("editor-tools").querySelectorAll = () => buttons;
  const document = new EventTarget();
  document.getElementById = node;
  const window = Object.assign(new EventTarget(), {
    innerWidth: 1000, innerHeight: 800, synumiLocale: { text: key => key, use() {} },
    __TAURI__: { core: { async invoke(name, { action } = {}) {
      if (name === "screenshot_state") return { use_in_form: form };
      calls.push(JSON.parse(JSON.stringify(action)));
      if (action.kind === "capture") return capture();
    } } },
  });
  vm.runInNewContext(source, {
    window, document, atob, btoa, Blob, ResizeObserver: class { observe() {} },
    createImageBitmap: async () => ({ width: 1000, height: 800, close() {} }),
  });
  await settle();
  const region = node("capture-region"), canvas = node("editor-canvas"), tools = node("editor-tools");
  function drag(target, x, y, endX, endY) {
    for (const [type, clientX, clientY] of [["pointerdown", x, y], ["pointerup", endX, endY]]) {
      target.dispatchEvent(Object.assign(new Event(type), { pointerId: 1, button: 0, isPrimary: true, clientX, clientY }));
    }
  }
  const click = id => node(id).dispatchEvent(new Event("click"));
  const doubleClick = () => canvas.dispatchEvent(new Event("dblclick"));
  return { calls, region, canvas, tools, node, drag, click, doubleClick, document };
}

test("release captures once, keeps a scaled crop in place and double-click returns only the edited pixels", async () => {
  const { calls, region, canvas, tools, drag, click, doubleClick } = await fixture();
  drag(region, 750, 600, 250, 200);
  await settle();
  assert.deepEqual(calls, [{ kind: "capture", region: [0.25, 0.25, 0.75, 0.75] }]);
  assert.equal(tools.hidden, false);
  assert.equal(tools.style.top, "608px");
  click("pen");
  drag(canvas, 320, 300, 400, 350);
  click("crop");
  drag(canvas, 300, 250, 550, 450);
  assert.deepEqual([canvas.width, canvas.height], [500, 400]);
  assert.equal(tools.style.top, "458px");
  click("editor-undo");
  assert.deepEqual([canvas.width, canvas.height], [1000, 800]);
  assert.equal(tools.style.top, "608px");
  click("pen");
  drag(canvas, 410, 340, 411, 340);
  drag(canvas, 410, 340, 410, 340);
  doubleClick();
  doubleClick();
  await settle();
  assert.deepEqual(calls.slice(1), [{ kind: "use_image", image: btoa("line") }]);
});

test("a fast double-click waits for the frame and Escape cancels a pending return", async () => {
  for (const cancel of [false, true]) {
    const frame = Promise.withResolvers();
    const { drag, region, doubleClick, calls, document } = await fixture({ capture: () => frame.promise });
    drag(region, 250, 200, 750, 600);
    doubleClick();
    assert.equal(calls.length, 1);
    if (cancel) document.dispatchEvent(Object.assign(new Event("keydown"), { key: "Escape" }));
    frame.resolve({ image: "AA==" });
    await settle();
    assert.deepEqual(calls.map(c => c.kind), ["capture", cancel ? "cancel" : "use_image"]);
  }
});

test("standalone capture stays on screen at the lower edge and never returns an image to a form", async () => {
  const { drag, region, tools, calls, doubleClick, click, node } = await fixture({ form: false });
  drag(region, 10, 695, 10, 799);
  assert.equal(calls.length, 0);
  drag(region, 10, 696, 90, 799);
  await settle();
  assert.equal(tools.style.left, "8px");
  assert.equal(tools.style.top, "644px");
  assert.equal(node("editor-use").hidden, true);
  doubleClick();
  click("editor-reselect");
  await settle();
  assert.deepEqual(calls.map(c => c.kind), ["capture", "reselect"]);
  assert.equal(tools.hidden, true);
  drag(region, 250, 200, 750, 600);
  await settle();
  click("editor-copy");
  await settle();
  assert.deepEqual(calls.map(c => c.kind), ["capture", "reselect", "capture", "copy"]);
});

test("a failed capture drops queued delivery and allows a clean retry", async () => {
  let denied = true;
  const { drag, region, calls, doubleClick, click, node } = await fixture({
    capture: () => denied ? { error: "workflowScreenshotPermission", permissions: true } : { image: "AA==" },
  });
  drag(region, 250, 200, 750, 600);
  doubleClick();
  await settle();
  assert.equal(node("editor-permissions").hidden, false);
  assert.equal(node("editor-tools").hidden, true);
  denied = false;
  click("editor-retry");
  await settle();
  drag(region, 250, 200, 750, 600);
  await settle();
  assert.equal(node("editor-permissions").hidden, true);
  assert.deepEqual(calls.map(c => c.kind), ["capture", "reselect", "capture"]);
  click("editor-use");
  await settle();
  assert.equal(calls.at(-1).kind, "use_image");
});
