"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const { createHash } = require("node:crypto");
const { ModelSettings } = require("../model-settings");
const { createRefiner, validateConfig } = require("../backend-client");

async function fixture(t) {
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), "word-refiner-model-settings-"));
  t.after(() => fs.rm(directory, { recursive: true, force: true }));
  const config = { shortcut: "Control+Alt+R", runtime: "native", python: "python3", root: directory,
    settings: path.join(directory, "provider.json"), distribution: "" };
  await fs.writeFile(config.settings, JSON.stringify({ provider: "openai_compatible", model: "synthetic-model", base_url: "https://one.example.invalid/v1" }));
  const runtime = { failSave: false, providerRemoved: false, requests: [] };
  const storage = { isEncryptionAvailable: () => true, getSelectedStorageBackend: () => "test-encrypted",
    encryptString: (value) => Buffer.from("encrypted:" + Buffer.from(value).toString("base64")),
    decryptString: (value) => Buffer.from(value.toString().slice(10), "base64").toString() };
  const run = async (_exe, args, input) => {
    runtime.requests.push({ args, input });
    const action = args.at(-1), bytes = await fs.readFile(config.settings);
    const revision = createHash("sha256").update(bytes).digest("hex");
    if (action === "get") return { status: "ok", revision, settings: JSON.parse(bytes), provider_removed: runtime.providerRemoved };
    if (input.revision !== revision || action === "save" && runtime.failSave) return { status: "error" };
    if (action === "save") await fs.writeFile(config.settings, JSON.stringify(input.settings));
    return { status: "ok" };
  };
  const store = new ModelSettings({ directory, safeStorage: storage, run, platform: "linux" });
  return { directory, config, store, storage, runtime };
}

test("provider migration reaches settings and Codex cannot be saved", async (t) => {
  const { config, store, runtime } = await fixture(t);
  runtime.providerRemoved = true;
  const draft = await store.read(config);
  assert.equal(draft.provider_removed, true);
  await assert.rejects(store.save(config, { revision: draft.revision, settings: { provider: "codex" } }));
  assert.deepEqual(runtime.requests.map((request) => request.args.at(-1)), ["get"]);
});

test("API keys remain encrypted and private, with immutable binding to the saved provider and URL", async (t) => {
  const { store, config, runtime } = await fixture(t);
  const original = JSON.parse(await fs.readFile(config.settings));
  await fs.writeFile(config.settings, JSON.stringify({ ...original, api_key: "private-worker-field", debug: "private-debug-field" }));
  const initial = await store.read(config);
  assert.equal(JSON.stringify(initial).includes("private-worker-field"), false);
  assert.equal(JSON.stringify(initial).includes("private-debug-field"), false);
  const result = await store.save(config, { revision: initial.revision, settings: initial.settings, api_key: "synthetic-secret-key" });
  assert.equal(result.has_api_key, true);
  assert.equal(JSON.stringify(result).includes("synthetic-secret-key"), false);
  assert.equal((await fs.readFile(store.filename)).includes(Buffer.from("synthetic-secret-key")), false);
  assert.equal((await fs.readFile(config.settings)).includes(Buffer.from("synthetic-secret-key")), false);
  assert.equal(JSON.stringify(runtime.requests).includes("synthetic-secret-key"), false, "No key goes through a settings worker.");
  const authorization = await store.authorization({ ...result.settings, base_url: result.settings.base_url });
  assert.equal(authorization.api_key, "synthetic-secret-key");
  await assert.rejects(store.authorization({ ...result.settings, base_url: "https://other.example.invalid/v1" }), /model_auth_required/);
  await assert.rejects(store.authorization({ ...result.settings, provider: "anthropic" }), /model_auth_required/);
  const edited = await store.save(config, { revision: result.revision,
    settings: { provider: result.settings.provider, model: "another-model", base_url: result.settings.base_url }, api_key: "" });
  assert.equal(edited.settings.credential_id, result.settings.credential_id, "Blank keeps the same endpoint's saved key.");
  const changed = await store.save(config, { revision: edited.revision,
    settings: { provider: edited.settings.provider, model: edited.settings.model, base_url: "https://two.example.invalid/v1" }, api_key: "" });
  assert.equal(changed.has_api_key, false);
  assert.equal(changed.settings.credential_id, undefined, "Changing endpoints must not carry a key over.");
  assert.equal(await store.authorization({ ...changed.settings, credential_id: "" }), undefined);
});

test("failed or stale saves cannot replace active credentials, and unavailable encryption never writes a key", async (t) => {
  const { store, config, storage, runtime } = await fixture(t);
  const initial = await store.read(config);
  const saved = await store.save(config, { revision: initial.revision, settings: initial.settings, api_key: "synthetic-original-key" });
  const settings = { provider: saved.settings.provider, model: saved.settings.model, base_url: saved.settings.base_url };
  runtime.failSave = true;
  await assert.rejects(store.save(config, { revision: saved.revision, settings, api_key: "synthetic-unsaved-key" }));
  assert.equal((await store.authorization(saved.settings)).api_key, "synthetic-original-key");
  assert.equal((await store.read(config)).revision, saved.revision);
  runtime.failSave = false;
  await assert.rejects(store.save(config, { revision: "old", settings, api_key: "synthetic-stale-key" }));
  storage.getSelectedStorageBackend = () => "basic_text";
  await assert.rejects(store.save(config, { revision: saved.revision, settings, api_key: "synthetic-plaintext-key" }));
  assert.equal((await fs.readFile(config.settings)).includes(Buffer.from("synthetic-plaintext-key")), false);
});

test("API provider credentials and explicit refinement options travel only on private draft stdin", async () => {
  const preferences = { translate: true, target_language: "zh-CN", style: "professional" };
  const config = { shortcut: "Control+Alt+R", runtime: "native", python: "python3", root: "/tmp/backend",
    settings: "/tmp/provider.json", distribution: "", refinement: preferences };
  validateConfig(config, "linux");
  const calls = [], authorization = { provider: "anthropic", model: "chosen-model", base_url: "https://claude.example.invalid/v1",
    credential_id: "selected-key", api_key: "synthetic-private-key" };
  const refine = createRefiner(config, { platform: "linux", run: async (...args) => {
    calls.push(args);
    if (args[1].includes("-c")) return { python_version: [3, 12, 0] };
    if (args[1].includes("--check")) return { status: "ready", ...authorization, api_key: undefined };
    return { refinement: { status: "success", original_text: "Synthetic draft", refined_text: "合成草稿" } };
  }, getAuthorization: async (request) => {
    assert.equal(request.provider, "anthropic"); assert.equal(request.credential_id, "selected-key");
    return authorization;
  } });
  assert.equal((await refine("Synthetic draft")).refined_text, "合成草稿");
  assert.deepEqual(calls.at(-1)[2], { text: "Synthetic draft", authorization, refinement: preferences });
  assert.equal(JSON.stringify(calls.map((call) => call[1])).includes("synthetic-private-key"), false);
  assert.equal(JSON.stringify(calls.slice(0, 2)).includes("synthetic-private-key"), false);
  for (const refinement of [{ translate: "yes" }, { target_language: "arbitrary instructions" }, { style: "invent" }, { command: "run" }]) {
    assert.throws(() => validateConfig({ ...config, refinement }, "linux"), /invalid_configuration/);
  }
});

test("incomplete API preflight metadata blocks authentication and draft transport", async () => {
  const config = { shortcut: "Control+Alt+R", runtime: "native", python: "python3", root: "/tmp/backend",
    settings: "/tmp/provider.json", distribution: "" };
  for (const missing of ["model", "base_url", "credential_id"]) {
    const ready = { status: "ready", provider: "openai_compatible", model: "synthetic-model",
      base_url: "https://example.invalid/v1", credential_id: "" };
    delete ready[missing];
    let calls = 0;
    const result = await createRefiner(config, { platform: "linux", run: async (_exe, args, input) => {
      calls++; assert.deepEqual(input, {});
      return args.includes("-c") ? { python_version: [3, 12, 0] } : ready;
    }, getAuthorization: async () => assert.fail("Do not retrieve a key for incomplete metadata") })("private draft");
    assert.equal(result.reason, "model_settings_invalid"); assert.equal(calls, 2);
  }
});
