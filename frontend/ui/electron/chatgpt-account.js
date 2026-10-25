"use strict";

// OAuth credentials stay in the main process and OS-protected local storage.
const fs = require("node:fs/promises");
const path = require("node:path");
const http = require("node:http");
const { randomBytes, randomUUID, createHash, createPublicKey, verify } = require("node:crypto");

const ISSUER = "https://auth.openai.com";
const RESOURCE = "https://api.openai.com/v1";
const SCOPE = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const fail = (reason = "model_auth_required") => new Error(reason);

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

async function request(fetch, url, options = {}, signal) {
  const bounded = AbortSignal.any([AbortSignal.timeout(30000), ...(signal ? [signal] : [])]);
  try {
    const response = await fetch(url, { ...options, signal: bounded, redirect: "error" });
    if (!response.ok) {
      await response.body?.cancel();
      throw fail(response.status === 429 ? "model_rate_limited" : "model_auth_required");
    }
    if (!response.body) return null;
    const reader = response.body.getReader(), parts = []; let size = 0;
    try {
      while (true) {
        const { value, done } = await reader.read();
        if (done) break;
        size += value.length;
        if (size > 1024 * 1024) throw fail();
        parts.push(Buffer.from(value));
      }
    } finally { await reader.cancel().catch(() => {}); }
    const text = Buffer.concat(parts).toString("utf8");
    return text ? JSON.parse(text) : null;
  } catch (error) {
    throw fail(error.message === "model_rate_limited" ? error.message : "model_auth_required");
  }
}

function validateIdentity(token, keys, clientId, nonce, now = Date.now()) {
  try {
    if (typeof token !== "string" || token.length > 32768) throw fail();
    const parts = token.split(".");
    if (parts.length !== 3) throw fail();
    const header = JSON.parse(Buffer.from(parts[0], "base64url").toString("utf8"));
    if (header.alg !== "RS256" || typeof header.kid !== "string" || header.crit) throw fail();
    const jwk = keys?.keys?.find((key) => key.kid === header.kid && key.kty === "RSA" &&
      (!key.use || key.use === "sig") && (!key.alg || key.alg === "RS256"));
    if (!jwk || !verify("RSA-SHA256", Buffer.from(parts.slice(0, 2).join(".")),
      createPublicKey({ key: jwk, format: "jwk" }), Buffer.from(parts[2], "base64url"))) throw fail();
    const claims = JSON.parse(Buffer.from(parts[1], "base64url").toString("utf8"));
    const audience = Array.isArray(claims.aud) ? claims.aud : [claims.aud];
    if (claims.iss !== ISSUER || !audience.includes(clientId) ||
        (audience.length > 1 && claims.azp !== clientId) || (claims.azp && claims.azp !== clientId) ||
        typeof claims.exp !== "number" || !Number.isFinite(claims.exp) || claims.exp * 1000 <= now ||
        (claims.nbf !== undefined && (!Number.isFinite(claims.nbf) || claims.nbf * 1000 > now + 60000)) ||
        (nonce !== undefined && claims.nonce !== nonce) || typeof claims.sub !== "string" || !claims.sub) throw fail();
    return { issuer: claims.iss, subject: claims.sub, email: typeof claims.email === "string" ? claims.email : "" };
  } catch { throw fail(); }
}

async function callbackListener(state, signal, timeout = 300000) {
  let finish, timer, uri;
  const result = new Promise((resolve, reject) => { finish = (error, value) => error ? reject(error) : resolve(value); });
  // Opening the browser may itself fail before the callback is awaited.
  void result.catch(() => {});
  const server = http.createServer({ maxHeaderSize: 16384 }, (req, res) => {
    res.setHeader("Content-Type", "text/plain; charset=utf-8");
    res.setHeader("Content-Security-Policy", "default-src 'none'; frame-ancestors 'none'");
    res.setHeader("Cache-Control", "no-store");
    res.setHeader("Connection", "close");
    let url;
    try { url = new URL(req.url, uri); } catch { res.writeHead(400); res.end(); return; }
    if (req.method !== "GET" || req.headers.host !== new URL(uri).host || url.pathname !== "/auth/callback" ||
        req.url.length > 16384 || url.searchParams.getAll("state").length !== 1 ||
        url.searchParams.get("state") !== state) {
      res.writeHead(400); res.end("Invalid authorization callback."); return;
    }
    const parameters = url.searchParams;
    if (["code", "client_id", "error"].some((key) => parameters.getAll(key).length > 1)) {
      res.writeHead(400); res.end("Invalid authorization callback."); return;
    }
    res.end("Authorization received. Return to Word Refiner.");
    cleanup();
    finish(parameters.has("error") ? fail() : null, parameters);
  });
  server.requestTimeout = 10000; server.headersTimeout = 10000;
  const cancel = () => { cleanup(); finish(fail()); };
  function cleanup() { clearTimeout(timer); signal?.removeEventListener("abort", cancel); server.close(); }
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  server.on("error", cancel);
  uri = `http://127.0.0.1:${server.address().port}/auth/callback`;
  timer = setTimeout(cancel, timeout);
  signal?.addEventListener("abort", cancel, { once: true });
  if (signal?.aborted) cancel();
  return { uri, result, cancel };
}

class ChatgptAccount {
  constructor({ directory, safeStorage, fetch, openExternal, now = Date.now, loginTimeout = 300000, platform = process.platform }) {
    Object.assign(this, { directory, safeStorage, fetch, openExternal, now, loginTimeout, platform });
    this.filename = path.join(directory, "chatgpt-accounts.bin");
    this.data = { active: null, profiles: [] }; this.catalog = null;
  }

  async load() {
    if (this.unavailable) throw fail();
    if (!this.loading) this.loading = (async () => {
      await fs.mkdir(this.directory, { recursive: true });
      try {
        this.bytes = await fs.readFile(this.filename);
        this.requireEncryption();
        if (this.bytes.length > 1024 * 1024) throw fail();
        const data = JSON.parse(this.safeStorage.decryptString(this.bytes));
        if (!data || !Array.isArray(data.profiles) || data.profiles.length > 50) throw fail();
        this.data = data;
      } catch (error) { if (error.code !== "ENOENT") throw fail(); }
    })();
    await this.loading;
  }

  requireEncryption() {
    if (!this.safeStorage?.isEncryptionAvailable() || this.platform === "linux" &&
        this.safeStorage.getSelectedStorageBackend?.() === "basic_text") throw fail();
  }

  async save() {
    try {
      this.requireEncryption();
      const bytes = this.safeStorage.encryptString(JSON.stringify(this.data));
      await atomicWrite(this.filename, bytes, this.bytes); this.bytes = bytes;
    } catch {
      // Failed persistence must not leave usable unsaved credentials in memory.
      this.unavailable = true; throw fail();
    }
  }

  async hostId() {
    const filename = path.join(this.directory, "chatgpt-host.json");
    try { await fs.writeFile(filename, JSON.stringify({ id: "urn:uuid:" + randomUUID() }), { flag: "wx", mode: 0o600 }); }
    catch (error) { if (error.code !== "EEXIST") throw error; }
    const { id } = JSON.parse(await fs.readFile(filename, "utf8"));
    if (typeof id !== "string" || !/^urn:uuid:[0-9a-f-]{36}$/.test(id)) throw fail();
    return id;
  }

  active() { return this.data.profiles.find((profile) => profile.id === this.data.active); }
  async status() {
    await this.load();
    const active = this.active();
    return { active: this.data.active, connected: Boolean(active?.access_token),
      sharing: Boolean(active?.access_token && active.scopes?.includes("chatgpt.tokens.use.direct")),
      profiles: this.data.profiles.map((profile, index) => ({ id: profile.id,
        label: `${index + 1}. ${profile.email || "ChatGPT connection"}`, connected: Boolean(profile.access_token) })) };
  }

  async exclusive(action) {
    if (this.busy) throw fail();
    this.busy = true;
    try { await this.load(); return await action(); }
    catch (error) { throw fail(["model_rate_limited", "model_access_denied"].includes(error.message)
      ? error.message : "model_auth_required"); }
    finally { this.busy = false; }
  }

  async discovery(signal) {
    const metadata = await request(this.fetch, ISSUER + "/.well-known/openid-configuration", {}, signal);
    if (metadata?.issuer !== ISSUER) throw fail();
    for (const field of ["jwks_uri", "revocation_endpoint"]) {
      if (typeof metadata[field] !== "string" || new URL(metadata[field]).origin !== ISSUER) throw fail();
    }
    return metadata;
  }

  async identity(token, clientId, nonce, signal) {
    const metadata = await this.discovery(signal);
    const keys = await request(this.fetch, metadata.jwks_uri, {}, signal);
    return validateIdentity(token, keys, clientId, nonce, this.now());
  }

  tokenRequest(parameters, signal) {
    return request(this.fetch, ISSUER + "/api/accounts/oauth/token", { method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({ ...parameters, resource: RESOURCE }).toString() }, signal);
  }

  credentials(tokens, old = {}) {
    if (!tokens || typeof tokens.access_token !== "string" || !tokens.access_token ||
        typeof tokens.refresh_token !== "string" || !tokens.refresh_token ||
        tokens.token_type?.toLowerCase() !== "bearer" || !Number.isFinite(tokens.expires_in) ||
        tokens.expires_in <= 0 || tokens.expires_in > 86400) throw fail();
    const scopes = typeof tokens.scope === "string" ? tokens.scope.split(/\s+/).filter(Boolean) : old.scopes || [];
    return { access_token: tokens.access_token, refresh_token: tokens.refresh_token,
      id_token: tokens.id_token || old.id_token, scopes, expires_at: this.now() + tokens.expires_in * 1000 };
  }

  signIn(profileId) {
    return this.exclusive(async () => {
      this.requireEncryption();
      const old = profileId ? this.data.profiles.find((profile) => profile.id === profileId) : null;
      if (profileId && !old) throw fail();
      if (!old && this.data.profiles.length >= 50) throw fail();
      const host = await this.hostId(), state = randomBytes(32).toString("base64url"), nonce = randomBytes(32).toString("base64url");
      const verifier = randomBytes(48).toString("base64url");
      const controller = new AbortController(); this.login = controller;
      const listener = await callbackListener(state, controller.signal, this.loginTimeout);
      try {
        const url = new URL(ISSUER + "/api/accounts/authorize");
        const parameters = { client_id: old?.client_id || "dynamic_agent_client", ext_agent_host_id: host,
          response_type: "code", redirect_uri: listener.uri, scope: SCOPE, resource: RESOURCE, state, nonce,
          code_challenge_method: "S256", code_challenge: createHash("sha256").update(verifier).digest("base64url") };
        if (!old) parameters.agent_name_hint = "Word Refiner";
        if (old?.id_token) parameters.id_token_hint = old.id_token;
        if (old?.email) parameters.login_hint = old.email;
        url.search = new URLSearchParams(parameters).toString();
        await this.openExternal(url.href);
        const callback = await listener.result;
        const clientId = callback.get("client_id") || old?.client_id;
        if (!clientId || clientId === "dynamic_agent_client" || clientId.length > 256 ||
            (old && clientId !== old.client_id) || !callback.get("code")) throw fail();
        // Retain registration even if code exchange fails. Active credentials
        // are replaced only after the new identity has been verified.
        const profile = old || { id: randomUUID(), client_id: clientId };
        if (!old) { this.data.profiles.push(profile); await this.save(); }
        const tokens = await this.tokenRequest({ grant_type: "authorization_code", client_id: clientId,
          code: callback.get("code"), code_verifier: verifier, redirect_uri: listener.uri }, controller.signal);
        const identity = await this.identity(tokens?.id_token, clientId, nonce, controller.signal);
        if (old?.subject && (identity.subject !== old.subject || identity.issuer !== old.issuer)) throw fail();
        const credentials = this.credentials(tokens);
        Object.assign(profile, identity, credentials);
        this.data.active = profile.id; await this.save(); this.catalog = null;
        return this.status();
      } finally { listener.cancel(); this.login = null; }
    });
  }

  select(profileId) {
    return this.exclusive(async () => {
      if (!this.data.profiles.some((profile) => profile.id === profileId)) throw fail();
      this.data.active = profileId; await this.save(); this.catalog = null; return this.status();
    });
  }

  authorization({ model, signal } = {}) {
    return this.exclusive(async () => {
      const profile = this.active();
      if (!profile?.access_token || !profile.scopes?.includes("chatgpt.tokens.use.direct")) throw fail();
      if (profile.expires_at <= this.now() + 60000) {
        const tokens = await this.tokenRequest({ grant_type: "refresh_token", client_id: profile.client_id,
          refresh_token: profile.refresh_token }, signal);
        const credentials = this.credentials(tokens, profile);
        if (tokens.id_token) {
          const identity = await this.identity(tokens.id_token, profile.client_id, undefined, signal);
          if (identity.subject !== profile.subject || identity.issuer !== profile.issuer) throw fail();
        }
        Object.assign(profile, credentials); await this.save(); this.catalog = null;
      }
      if (!profile.scopes.includes("chatgpt.tokens.use.direct")) throw fail();
      if (!this.catalog || this.catalog.expires <= this.now()) {
        const data = await request(this.fetch, RESOURCE + "/models", {
          headers: { Authorization: "Bearer " + profile.access_token } }, signal);
        if (!Array.isArray(data?.models)) throw fail();
        this.catalog = { expires: this.now() + 300000,
          models: data.models.filter((item) => item.visibility === "list").map((item) => item.slug) };
      }
      if (model && !this.catalog.models.includes(model)) throw fail("model_access_denied");
      if (signal?.aborted) throw fail();
      return { access_token: profile.access_token };
    });
  }

  signOut() {
    return this.exclusive(async () => {
      const profile = this.active(); let revoked = true;
      if (profile?.refresh_token) {
        try {
          const metadata = await this.discovery();
          await request(this.fetch, metadata.revocation_endpoint, { method: "POST",
            headers: { "Content-Type": "application/x-www-form-urlencoded" },
            body: new URLSearchParams({ token: profile.refresh_token, token_type_hint: "refresh_token",
              client_id: profile.client_id }).toString() });
        } catch { revoked = false; }
      }
      if (profile) {
        for (const field of ["access_token", "refresh_token", "id_token", "expires_at", "scopes"]) delete profile[field];
        await this.save(); this.catalog = null;
      }
      return { ...await this.status(), revoked };
    });
  }

  cancel() { this.login?.abort(); }
}

module.exports = { ChatgptAccount, validateIdentity, callbackListener };
