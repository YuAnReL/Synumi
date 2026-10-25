"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const { generateKeyPairSync, sign, randomBytes, createCipheriv, createDecipheriv } = require("node:crypto");
const { ChatgptAccount, validateIdentity, callbackListener } = require("../chatgpt-account");

const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const jwk = { ...publicKey.export({ format: "jwk" }), kid: "synthetic-key", use: "sig", alg: "RS256" };
function jwt(claims, header = {}) {
  const content = [JSON.stringify({ alg: "RS256", kid: jwk.kid, ...header }), JSON.stringify(claims)]
    .map((value) => Buffer.from(value).toString("base64url")).join(".");
  return content + "." + sign("RSA-SHA256", Buffer.from(content), privateKey).toString("base64url");
}

async function fixture(t) {
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), "word-refiner-chatgpt-"));
  t.after(() => fs.rm(directory, { recursive: true, force: true }));
  const secret = randomBytes(32);
  const safeStorage = {
    isEncryptionAvailable: () => true,
    encryptString(text) {
      const iv = randomBytes(12), cipher = createCipheriv("aes-256-gcm", secret, iv);
      const bytes = Buffer.concat([cipher.update(text, "utf8"), cipher.final()]);
      return Buffer.concat([iv, cipher.getAuthTag(), bytes]);
    },
    decryptString(bytes) {
      const decipher = createDecipheriv("aes-256-gcm", secret, bytes.subarray(0, 12));
      decipher.setAuthTag(bytes.subarray(12, 28));
      return Buffer.concat([decipher.update(bytes.subarray(28)), decipher.final()]).toString("utf8");
    },
  };
  const f = { directory, safeStorage, now: Date.now(), calls: [], opened: [], sequence: 0,
    scope: "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct" };
  f.fetch = async (url, options) => {
    f.calls.push({ url, options });
    assert.equal(options.redirect, "error");
    if (url.endsWith("/.well-known/openid-configuration")) return Response.json({ issuer: "https://auth.openai.com",
      jwks_uri: "https://auth.openai.com/keys", revocation_endpoint: "https://auth.openai.com/revoke" });
    if (url.endsWith("/keys")) return Response.json({ keys: [jwk] });
    if (url.endsWith("/revoke")) return f.revokeFailure ? new Response("private credential", { status: 500 }) : new Response("");
    if (url.endsWith("/models")) return Response.json({ models: [
      { slug: "gpt-6-luna", visibility: "list", display_name: "GPT-6 Luna" },
      { slug: "private-hidden-model", visibility: "hidden" },
    ] });
    assert.equal(url, "https://auth.openai.com/api/accounts/oauth/token");
    const parameters = new URLSearchParams(options.body);
    assert.equal(parameters.get("resource"), "https://api.openai.com/v1");
    assert.notEqual(parameters.get("client_id"), "dynamic_agent_client");
    if (f.exchangeFailure) return new Response("private credential", { status: 400 });
    const sequence = ++f.sequence;
    const tokens = { access_token: "synthetic-access-" + sequence, refresh_token: "synthetic-refresh-" + sequence,
      token_type: "Bearer", scope: f.scope, expires_in: 3600 };
    if (parameters.get("grant_type") === "authorization_code") {
      assert.equal(parameters.get("redirect_uri"), f.parameters.get("redirect_uri"));
      tokens.id_token = jwt({ iss: "https://auth.openai.com", sub: f.subject || "synthetic-user",
        aud: parameters.get("client_id"), exp: Math.floor(f.now / 1000) + 3600,
        nonce: f.badNonce ? "wrong" : f.parameters.get("nonce"), email: "<img src=x>@example.invalid" });
    }
    return Response.json(tokens);
  };
  f.openExternal = async (url) => {
    f.opened.push(url);
    f.parameters = new URL(url).searchParams;
    const callback = new URL(f.parameters.get("redirect_uri"));
    assert.equal(callback.hostname, "127.0.0.1");
    assert.equal(callback.pathname, "/auth/callback");
    callback.searchParams.set("state", f.parameters.get("state"));
    callback.searchParams.set("code", "synthetic-code");
    if (!f.missingClient) callback.searchParams.set("client_id", f.callbackClient ||
      (f.parameters.get("client_id") === "dynamic_agent_client" ? "oaiapp_synthetic_" + (f.opened.length) : f.parameters.get("client_id")));
    assert.equal((await fetch(callback)).status, 200);
  };
  f.create = (overrides = {}) => new ChatgptAccount({ directory, safeStorage, fetch: f.fetch,
    openExternal: f.openExternal, now: () => f.now, ...overrides });
  f.account = f.create();
  return f;
}

test("dynamic registration verifies identity, persists encrypted credentials, and discovers the selected account's models", async (t) => {
  const f = await fixture(t);
  assert.equal((await f.account.status()).connected, false);
  const status = await f.account.signIn();
  assert.equal(f.parameters.get("client_id"), "dynamic_agent_client");
  assert.equal(f.parameters.get("agent_name_hint"), "Word Refiner");
  assert.equal(f.parameters.get("code_challenge_method"), "S256");
  assert.ok(f.parameters.get("scope").includes("chatgpt.tokens.use.direct"));
  assert.equal(status.sharing, true);
  assert.equal(status.profiles.length, 1);
  assert.equal(JSON.stringify(status).includes("synthetic-access"), false);
  assert.equal((await fs.readFile(f.account.filename)).includes(Buffer.from("synthetic-access")), false);
  assert.deepEqual(await f.account.authorization({ model: "gpt-6-luna" }), { access_token: "synthetic-access-1" });
  await assert.rejects(f.account.authorization({ model: "private-hidden-model" }), /model_access_denied/);
  assert.equal(f.calls.filter((call) => call.url.endsWith("/models")).length, 1);
  assert.equal((await f.create().status()).sharing, true);
  assert.equal(f.calls.some((call) => call.url.endsWith("/responses")), false);
});

test("identity validation rejects invalid signatures, issuer, audience, nonce, algorithm, and expired claims", () => {
  const now = Date.now(), claims = { iss: "https://auth.openai.com", sub: "synthetic-user", aud: "oaiapp_test",
    nonce: "synthetic-nonce", exp: Math.floor(now / 1000) + 60 };
  const verify = (token) => validateIdentity(token, { keys: [jwk] }, "oaiapp_test", "synthetic-nonce", now);
  assert.equal(verify(jwt(claims)).subject, claims.sub);
  for (const override of [{ iss: "https://invalid.example" }, { aud: "another-client" }, { nonce: "wrong" },
    { exp: 1 }, { sub: "" }, { aud: ["oaiapp_test", "another"], azp: "another" }]) {
    assert.throws(() => verify(jwt({ ...claims, ...override })), /model_auth_required/);
  }
  assert.throws(() => verify(jwt(claims, { alg: "none" })), /model_auth_required/);
  assert.throws(() => validateIdentity(jwt(claims), { keys: [] }, "oaiapp_test", claims.nonce, now), /model_auth_required/);
  const token = jwt(claims).split("."); token[1] = Buffer.from(JSON.stringify({ ...claims, sub: "tampered" })).toString("base64url");
  assert.throws(() => verify(token.join(".")), /model_auth_required/);
});

test("callback validates state, rejects duplicates, and cancellation closes a bounded loopback listener", async () => {
  const abort = new AbortController(), listener = await callbackListener("synthetic-state", abort.signal, 1000);
  assert.equal((await fetch(listener.uri + "?code=synthetic&state=wrong")).status, 400);
  assert.equal((await fetch(listener.uri + "?code=synthetic&state=synthetic-state&state=synthetic-state")).status, 400);
  assert.equal((await fetch(listener.uri + "?error=access_denied&state=synthetic-state")).status, 200);
  await assert.rejects(listener.result, /model_auth_required/);
  const pending = await callbackListener("another-state", abort.signal, 1000);
  abort.abort();
  await assert.rejects(pending.result, /model_auth_required/);
});

test("missing registration IDs and unverified or changed identities never replace the active account", async (t) => {
  const f = await fixture(t);
  f.missingClient = true;
  await assert.rejects(f.account.signIn(), /model_auth_required/);
  assert.equal((await f.account.status()).connected, false);
  f.missingClient = false;
  const first = await f.account.signIn();
  f.subject = "another-user";
  await assert.rejects(f.account.signIn(first.active), /model_auth_required/);
  assert.equal((await f.account.authorization()).access_token, "synthetic-access-1");
  f.subject = undefined; f.callbackClient = "oaiapp_wrong";
  const exchanges = f.calls.filter((call) => call.url.endsWith("/oauth/token")).length;
  await assert.rejects(f.account.signIn(first.active), /model_auth_required/);
  assert.equal(f.calls.filter((call) => call.url.endsWith("/oauth/token")).length, exchanges);
  f.callbackClient = undefined; f.badNonce = true;
  await assert.rejects(f.account.signIn(), /model_auth_required/);
  assert.equal((await f.account.status()).active, first.active);
});

test("registration survives failed code exchange and reconnect reuses its issued ID and stable host", async (t) => {
  const f = await fixture(t); f.exchangeFailure = true;
  await assert.rejects(f.account.signIn(), /model_auth_required/);
  const profiles = (await f.account.status()).profiles;
  assert.equal(profiles.length, 1);
  const host = f.parameters.get("ext_agent_host_id");
  f.exchangeFailure = false;
  const status = await f.account.signIn(profiles[0].id);
  assert.equal(status.sharing, true);
  assert.equal(f.parameters.has("agent_name_hint"), false);
  assert.notEqual(f.parameters.get("client_id"), "dynamic_agent_client");
  assert.equal(f.parameters.get("ext_agent_host_id"), host);
});

test("identity-only permission cannot authorize inference, and new account registrations remain separate", async (t) => {
  const f = await fixture(t); f.scope = "openid profile email";
  const first = await f.account.signIn();
  assert.equal(first.connected, true); assert.equal(first.sharing, false);
  await assert.rejects(f.account.authorization(), /model_auth_required/);
  assert.equal(f.calls.some((call) => call.url.endsWith("/models")), false);
  f.scope += " chatgpt.tokens.use.direct";
  const second = await f.account.signIn();
  assert.notEqual(first.active, second.active);
  assert.equal(second.profiles.length, 2);
  assert.equal((await f.account.select(first.active)).sharing, false);
  assert.equal((await f.account.select(second.active)).sharing, true);
});

test("refresh rotates tokens before expiry and logout revokes only the selected session while retaining registration", async (t) => {
  const f = await fixture(t);
  const first = await f.account.signIn(), host = f.parameters.get("ext_agent_host_id");
  f.now += 3550000;
  assert.equal((await f.account.authorization({ model: "gpt-6-luna" })).access_token, "synthetic-access-2");
  const refresh = f.calls.filter((call) => call.url.endsWith("/oauth/token")).at(-1);
  assert.equal(new URLSearchParams(refresh.options.body).get("grant_type"), "refresh_token");
  assert.equal(new URLSearchParams(refresh.options.body).get("refresh_token"), "synthetic-refresh-1");
  assert.equal(new URLSearchParams(refresh.options.body).has("scope"), false);
  const status = await f.account.signOut();
  assert.equal(status.revoked, true); assert.equal(status.connected, false);
  const revoke = new URLSearchParams(f.calls.find((call) => call.url.endsWith("/revoke")).options.body);
  assert.equal(revoke.get("token"), "synthetic-refresh-2");
  assert.equal(status.profiles.length, 1);
  await f.account.signIn(first.active);
  assert.equal(f.parameters.get("ext_agent_host_id"), host);
  assert.equal(f.parameters.has("id_token_hint"), false);
});

test("failed revocation is reported and unusable OS storage never silently saves plaintext", async (t) => {
  const f = await fixture(t);
  await f.account.signIn(); f.revokeFailure = true;
  const status = await f.account.signOut();
  assert.equal(status.revoked, false); assert.equal(status.connected, false);
  for (const storage of [{ isEncryptionAvailable: () => false },
    { isEncryptionAvailable: () => true, getSelectedStorageBackend: () => "basic_text" }]) {
    const other = f.create({ directory: path.join(f.directory, "no-store-" + Math.random()), safeStorage: storage, platform: "linux" });
    await assert.rejects(other.signIn(), /model_auth_required/);
    await assert.rejects(fs.access(other.filename), { code: "ENOENT" });
  }
});

test("a concurrent credential-file edit makes the connection unusable rather than replacing user data", async (t) => {
  const f = await fixture(t);
  const status = await f.account.signIn();
  const external = Buffer.from("synthetic external edit");
  await fs.writeFile(f.account.filename, external);
  await assert.rejects(f.account.select(status.active), /model_auth_required/);
  await assert.rejects(f.account.authorization(), /model_auth_required/);
  assert.deepEqual(await fs.readFile(f.account.filename), external);
});
