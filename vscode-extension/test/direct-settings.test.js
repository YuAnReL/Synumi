"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const Module = require("node:module");
const os = require("node:os");
const path = require("node:path");
const { test } = require("node:test");

for (const scenario of ["custom runtime", "previous adapter with backup", "previous adapter without backup"]) {
test(`direct mode preserves executable backup for ${scenario}`, { timeout: 10000 }, async (t) => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), "word-refiner-settings-"));
  await fs.mkdir(path.join(root, "hooks"));
  await fs.writeFile(path.join(root, "hooks", "word_refiner.py"), "");
  await fs.writeFile(path.join(root, "hooks", "codex_adapter.py"), "");
  const commands = new Map();
  const state = new Map();
  const messages = [];
  let executable = scenario === "custom runtime" ? "/previous/codex" : path.join(root, "codex_adapter.py");
  if (scenario === "previous adapter with backup") {
    state.set("previousCliExecutable", { hadValue: true, value: "/previous/codex" });
  }
  const vscode = {
    ConfigurationTarget: { Global: 1 },
    workspace: {
      workspaceFolders: [{ uri: { scheme: "file", fsPath: root } }],
      onDidChangeWorkspaceFolders() { return { dispose() {} }; },
      getConfiguration() {
        return {
          get() { return executable; },
          inspect() { return { globalValue: executable }; },
          async update(key, value, target) {
            assert.equal(key, "cliExecutable");
            assert.equal(target, 1);
            executable = value;
          },
        };
      },
    },
    commands: { registerCommand(name, handler) { commands.set(name, handler); return { dispose() {} }; } },
    window: {
      showInformationMessage(message) { messages.push(message); },
      showErrorMessage(message) { assert.fail(message); },
    },
  };
  const filename = path.resolve(__dirname, "../extension.js");
  const extension = new Module(filename);
  extension.filename = filename;
  extension.paths = Module._nodeModulePaths(path.dirname(filename));
  const originalRequire = extension.require.bind(extension);
  extension.require = (name) => name === "vscode" ? vscode : originalRequire(name);
  extension._compile(await fs.readFile(filename, "utf8"), filename);
  const api = extension.exports;
  t.after(async () => { await api.deactivate(); await fs.rm(root, { recursive: true, force: true }); });
  api.activate({ subscriptions: [], globalState: {
    async update(key, value) { state.set(key, value); },
    get(key) { return state.get(key); },
  } });
  await commands.get("wordRefinerReview.enableDirect")();
  assert.equal(executable, path.join(root, "hooks", "codex_adapter.py"));
  await fs.access(path.join(root, "data", "review-server.json"));
  await commands.get("wordRefinerReview.enableDirect")();
  await commands.get("wordRefinerReview.disableDirect")();
  assert.equal(executable, scenario === "previous adapter without backup" ? undefined : "/previous/codex", "Enabling and moving the adapter must not overwrite the saved previous setting");
  assert.ok(messages.some((message) => message.includes("development-only")));
});
}
