"use strict";

// Owned temporary settings, synthetic text and a loopback fake API only.
const { app, safeStorage } = require("electron");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises"), syncFs = require("node:fs");
const os = require("node:os"), path = require("node:path"), http = require("node:http");
const { execFile } = require("node:child_process"), { promisify } = require("node:util");
const { ModelSettings } = require("./model-settings");
const { createRefiner } = require("./backend-client");
const execute = promisify(execFile);
const directory = syncFs.mkdtempSync(path.join(os.tmpdir(), "word-refiner-provider-test-"));
app.setPath("userData", directory);
let server;

app.whenReady().then(async () => {
  assert.equal(process.platform, "win32");
  assert.ok(process.env.WORD_REFINER_TEST_PYTHON, "Supply an installed Python executable to this test process.");
  const config = { shortcut: "Control+Alt+R", runtime: "native", python: process.env.WORD_REFINER_TEST_PYTHON,
    root: path.resolve(__dirname, "../../.."), settings: path.join(directory, "provider.json"), distribution: "",
    refinement: { translate: true, target_language: "zh-CN", style: "professional" } };
  await fs.writeFile(config.settings, JSON.stringify({ provider: "openai_chatgpt", model: "gpt-6-luna", model_reasoning_effort: "none" }));
  const store = new ModelSettings({ directory, safeStorage });
  const initial = await store.read(config);
  assert.equal(initial.settings.provider, "openai_chatgpt");
  let requests = 0;
  server = http.createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const payload = JSON.parse(Buffer.concat(chunks));
    assert.equal(request.url, "/v1/chat/completions");
    assert.equal(request.headers.authorization, "Bearer synthetic-native-test-key");
    assert.match(payload.messages[0].content, /Translate all ordinary prose into Simplified Chinese/);
    assert.match(payload.messages[0].content, /professional tone/);
    assert.equal(payload.tools, undefined);
    const text = JSON.parse(payload.messages[1].content).draft.replace("Please check", "请检查").replace(/\.$/, "。");
    requests++;
    response.writeHead(200, { "Content-Type": "application/json" });
    response.end(JSON.stringify({ choices: [{ finish_reason: "stop", message: { role: "assistant", content: JSON.stringify({ refined_text: text }) } }] }));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const model = { provider: "openai_compatible", model: "synthetic-model", base_url: `http://127.0.0.1:${server.address().port}/v1`, timeout_seconds: 5 };
  const saved = await store.save(config, { revision: initial.revision, settings: model, api_key: "synthetic-native-test-key" });
  assert.equal(saved.has_api_key, true);
  assert.equal(JSON.stringify(saved).includes("synthetic-native-test-key"), false);
  assert.equal((await fs.readFile(store.filename)).includes(Buffer.from("synthetic-native-test-key")), false);
  const result = await createRefiner(config, { getAuthorization: (value) => store.authorization(value) })("Please check `x = 1`.");
  assert.deepEqual(result, { status: "success", refined_text: "请检查 `x = 1`。" });
  assert.equal(requests, 1);
  if (process.env.WORD_REFINER_TEST_WSL) {
    const distribution = process.env.WORD_REFINER_TEST_WSL;
    const settingsFile = path.join(directory, "wsl-provider.json");
    await fs.writeFile(settingsFile, JSON.stringify({ provider: "openai_chatgpt", model: "gpt-6-luna" }));
    const linux = async (value) => (await execute("wsl.exe", ["--distribution", distribution, "--exec", "wslpath", "-u", value], { windowsHide: true })).stdout.trim();
    const remote = { ...config, runtime: "wsl", python: "python3", root: await linux(config.root),
      settings: await linux(settingsFile), distribution };
    const first = await store.read(remote);
    const next = await store.save(remote, { revision: first.revision,
      settings: { provider: "openai_chatgpt", model: "synthetic-wsl-model", model_reasoning_effort: "none" }, api_key: "" });
    assert.equal(next.settings.model, "synthetic-wsl-model");
    assert.equal(JSON.parse(await fs.readFile(settingsFile)).model, "synthetic-wsl-model");
    process.stdout.write("Owned WSL model settings read/validate/atomic-save bridge passed.\n");
  }
  await new Promise((resolve) => server.close(resolve)); server = undefined;
  process.stdout.write("Windows provider smoke passed: actual OS encryption, private native worker, isolated loopback API, translation/style instructions, protected literals and one synthetic request.\n");
  app.quit();
}).catch((error) => {
  process.stderr.write(`Owned provider smoke failed: ${error.stack}\n`);
  server?.close(); app.exit(1);
});
app.on("will-quit", () => {
  try { syncFs.rmSync(directory, { recursive: true, force: true }); }
  catch { /* Chromium may hold its temporary profile until process exit. */ }
});
