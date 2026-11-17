"use strict";

const fs = require("node:fs/promises");
const path = require("node:path");
const { randomUUID } = require("node:crypto");
const { workerCommand } = require("./backend-client");
const { runJsonProcess } = require("../../shared/json-process");

const API_PROVIDERS = new Set(["openai_api", "openrouter", "openai_compatible", "anthropic"]);
const BASE_URLS = { openai_api: "https://api.openai.com/v1", openrouter: "https://openrouter.ai/api/v1",
  anthropic: "https://api.anthropic.com/v1" };
const FIELDS = new Set(["provider", "model", "base_url", "model_reasoning_effort", "timeout_seconds",
  "max_output_tokens", "response_format", "api_key_env"]);
const fail = () => new Error("model_settings_invalid");

function endpoint(settings) {
  const value = settings.base_url || BASE_URLS[settings.provider] || "";
  if (!API_PROVIDERS.has(settings.provider)) return "";
  if (typeof value !== "string" || value.length > 4096 || /[\s\u0000-\u001f]/.test(value)) throw fail();
  const url = new URL(value);
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  if ((url.protocol !== "https:" && !(url.protocol === "http:" && local)) || url.username || url.password ||
      url.search || url.hash || /\/(responses|chat\/completions|messages)\/?$/.test(url.pathname)) throw fail();
  const result = value.replace(/\/+$/, "");
  if (["openai_api", "openrouter"].includes(settings.provider) && result !== BASE_URLS[settings.provider]) throw fail();
  return result;
}

async function atomicWrite(filename, bytes, previous) {
  const temporary = `${filename}.${randomUUID()}.tmp`;
  try {
    await fs.writeFile(temporary, bytes, { flag: "wx", mode: 0o600 });
    let current;
    try { current = await fs.readFile(filename); } catch (error) { if (error.code !== "ENOENT") throw error; }
    if (previous === undefined ? current !== undefined : !current?.equals(previous)) throw fail();
    await fs.rename(temporary, filename);
  } finally { await fs.unlink(temporary).catch(() => {}); }
}

class ModelSettings {
  constructor({ directory, safeStorage, run = runJsonProcess, platform = process.platform }) {
    Object.assign(this, { directory, safeStorage, run, platform });
    this.filename = path.join(directory, "provider-keys.bin");
  }

  encryption() {
    if (!this.safeStorage?.isEncryptionAvailable() || this.platform === "linux" &&
        this.safeStorage.getSelectedStorageBackend?.() === "basic_text") throw new Error("model_auth_required");
  }

  async vault() {
    let bytes;
    try { bytes = await fs.readFile(this.filename); }
    catch (error) { if (error.code === "ENOENT") return { entries: [], bytes: undefined }; throw fail(); }
    this.encryption();
    if (bytes.length > 1024 * 1024) throw fail();
    const data = JSON.parse(this.safeStorage.decryptString(bytes));
    if (!data || !Array.isArray(data.entries) || data.entries.length > 1000) throw fail();
    return { entries: data.entries, bytes };
  }

  async operation(config, action, payload) {
    const command = workerCommand(config, this.platform);
    const result = await this.run(command.executable, [...command.args, "--settings-action", action], payload,
      { cwd: command.cwd, timeout: 15000 });
    if (result.status !== "ok") throw fail();
    return result;
  }

  async read(config) {
    const result = await this.operation(config, "get", {});
    const raw = result.settings;
    if (!raw || typeof raw !== "object" || Array.isArray(raw)) throw fail();
    const settings = {};
    for (const [key, value] of Object.entries(raw)) {
      if (!FIELDS.has(key) && key !== "credential_id") continue;
      if (!["string", "number"].includes(typeof value) || typeof value === "string" && value.length > 4096) throw fail();
      settings[key] = value;
    }
    if (!["openai_chatgpt", ...API_PROVIDERS].includes(settings.provider) ||
        typeof result.revision !== "string" || !/^[0-9a-f]{64}$/.test(result.revision)) throw fail();
    let hasKey = false;
    if (settings.credential_id && API_PROVIDERS.has(settings.provider)) {
      const { entries } = await this.vault();
      hasKey = entries.some((entry) => entry.id === settings.credential_id &&
        entry.provider === settings.provider && entry.base_url === endpoint(settings));
    }
    return { settings, revision: result.revision, has_api_key: hasKey,
      ...(result.provider_removed === true ? { provider_removed: true } : {}) };
  }

  async authorization(expected) {
    if (!API_PROVIDERS.has(expected.provider)) throw new Error("model_auth_required");
    // No saved key: the isolated worker may use the selected provider's explicit
    // environment variable. No credential from another provider is substituted.
    if (!expected.credential_id) return undefined;
    const { entries } = await this.vault();
    const entry = entries.find((item) => item.id === expected.credential_id && item.provider === expected.provider &&
      item.base_url === expected.base_url);
    if (!entry || typeof entry.key !== "string") throw new Error("model_auth_required");
    return { provider: expected.provider, model: expected.model, base_url: expected.base_url,
      credential_id: expected.credential_id, api_key: entry.key };
  }

  async save(config, value) {
    if (this.busy) throw fail();
    this.busy = true;
    try {
      if (!value || typeof value !== "object" || Object.keys(value).some((key) => !["revision", "settings", "api_key"].includes(key)) ||
          !value.settings || Array.isArray(value.settings) || typeof value.settings !== "object" ||
          Object.keys(value.settings).some((key) => !FIELDS.has(key)) ||
          !["openai_chatgpt", ...API_PROVIDERS].includes(value.settings.provider)) throw fail();
      const key = value.api_key === undefined ? "" : value.api_key;
      if (typeof key !== "string" || key.length > 32768 || /[\s\u0000-\u001f]/.test(key)) throw fail();
      const current = await this.read(config);
      if (current.revision !== value.revision) throw fail();
      const settings = { ...value.settings };
      const api = API_PROVIDERS.has(settings.provider);
      if (!api && key) throw fail();
      if (api) {
        settings.base_url = endpoint(settings);
        if (current.settings.provider === settings.provider && endpoint(current.settings) === settings.base_url &&
            current.settings.credential_id) settings.credential_id = current.settings.credential_id;
      }
      await this.operation(config, "validate", { revision: value.revision, settings });
      if (key) {
        this.encryption();
        const vault = await this.vault();
        settings.credential_id = randomUUID();
        const entries = [...vault.entries, { id: settings.credential_id, provider: settings.provider,
          base_url: settings.base_url, key }];
        const encoded = JSON.stringify({ entries });
        if (entries.length > 1000 || Buffer.byteLength(encoded) > 1024 * 1024 - 4096) throw fail();
        await atomicWrite(this.filename, this.safeStorage.encryptString(encoded), vault.bytes);
        // Keys are immutable and only the ID in a successfully saved model file
        // authorizes use. A failed file save leaves an unreachable encrypted entry.
      }
      await this.operation(config, "save", { revision: value.revision, settings });
      return await this.read(config);
    } finally { this.busy = false; }
  }
}

module.exports = { ModelSettings, API_PROVIDERS, BASE_URLS, endpoint };
