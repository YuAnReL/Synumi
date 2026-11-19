"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");

const bridge = fs.readFileSync(path.join(__dirname, "../tauri-bridge.js"), "utf8");

test("the renderer can read states and send explicit review decisions through a limited IPC bridge", async () => {
  let notify, state = { phase: "paused" }, subscribed = false, release;
  const requests = [];
  const window = { __TAURI__: {
    core: { invoke: async (command, value) => {
      assert.equal(subscribed, true);
      requests.push([command, value && JSON.parse(JSON.stringify(value))]);
      return state;
    } },
    event: { listen: (name, handler) => {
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
  await window.companion.decide(17, "apply", "Final wording");
  await window.companion.dismiss();
  assert.deepEqual(requests, [["review_state", undefined], ["review_state", undefined],
    ["review_edit", { id: 17, text: "An edited suggestion" }],
    ["review_decision", { id: 17, action: "apply", text: "Final wording" }], ["review_dismiss", undefined]]);
  assert.equal((await window.companion.model("save")).ok, false);
  assert.equal((await window.companion.account("signin")).ok, false);
  assert.equal(requests.length, 5);
});
