use crate::{
    account_http::{self, Request, AUTH_ERROR},
    credentials::{self, Vault},
    desktop,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    future::Future,
    io::{self, Write},
    net::Ipv4Addr,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use synumi_refinement::DEFAULT_CHATGPT_MODEL;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};
use url::{form_urlencoded, Url};
use uuid::Uuid;

const ISSUER: &str = "https://auth.openai.com";
const RESOURCE: &str = "https://api.openai.com/v1";
const SHARING: &str = "chatgpt.tokens.use.direct";
const SCOPE: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const MAX_PROFILES: usize = 50;
const MAX_CALLBACK: usize = 16384;
const CALLBACK_PATH: &str = "/auth/callback";
const CALLBACK_TIMEOUT: Duration = Duration::from_secs(300);
pub(crate) const CHATGPT_LOGIN_EXPIRED: &str = "chatgptLoginExpired";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default, Deserialize, Serialize)]
struct Profiles {
    active: Option<String>,
    profiles: Vec<Profile>,
}

#[derive(Default, Deserialize, Serialize)]
struct Profile {
    id: String,
    client_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    issuer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    access_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    id_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expires_at: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scopes: Vec<String>,
}

impl Profile {
    fn connected(&self) -> bool {
        self.access_token
            .as_ref()
            .is_some_and(|token| !token.is_empty())
    }

    fn sharing(&self) -> bool {
        self.connected() && self.scopes.iter().any(|scope| scope == SHARING)
    }

    fn set_credentials(&mut self, tokens: &Value) -> Result<()> {
        let access = token(tokens, "access_token")?;
        let refresh = token(tokens, "refresh_token")?;
        if !tokens["token_type"]
            .as_str()
            .is_some_and(|value| value.eq_ignore_ascii_case("bearer"))
        {
            return Err(AUTH_ERROR);
        }
        let duration = tokens["expires_in"]
            .as_f64()
            .filter(|value| *value > 0.0 && *value <= 86400.0)
            .ok_or(AUTH_ERROR)?;
        if let Some(scopes) = tokens["scope"].as_str() {
            self.scopes = scopes.split_whitespace().map(str::to_owned).collect();
        }
        self.access_token = Some(access.into());
        self.refresh_token = Some(refresh.into());
        if let Some(id) = tokens["id_token"].as_str().filter(|id| !id.is_empty()) {
            self.id_token = Some(id.into());
        }
        self.expires_at = Some(now_millis() + duration * 1000.0);
        Ok(())
    }

    async fn refresh(&mut self, io: &impl AccountIo) -> Result<()> {
        let refresh = self.refresh_token.as_deref().ok_or(AUTH_ERROR)?;
        let tokens = exchange(
            io,
            &[
                ("grant_type", "refresh_token"),
                ("client_id", &self.client_id),
                ("refresh_token", refresh),
            ],
        )
        .await?;
        if !tokens["id_token"].is_null() {
            let identity = identify(io, token(&tokens, "id_token")?, &self.client_id, None).await?;
            if !identity.matches(self) {
                return Err(AUTH_ERROR);
            }
        }
        self.set_credentials(&tokens)
    }

    fn clear_credentials(&mut self) {
        self.access_token = None;
        self.refresh_token = None;
        self.id_token = None;
        self.expires_at = None;
        self.scopes.clear();
    }
}

fn token<'a>(tokens: &'a Value, name: &str) -> Result<&'a str> {
    tokens[name]
        .as_str()
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 32768
                && value.bytes().all(|byte| byte.is_ascii_graphic())
        })
        .ok_or(AUTH_ERROR)
}

impl Profiles {
    fn active(&self) -> Option<usize> {
        let id = self.active.as_deref()?;
        self.profiles.iter().position(|profile| profile.id == id)
    }

    fn status(&self) -> Value {
        let active = self.active().map(|index| &self.profiles[index]);
        let profiles: Vec<_> = self.profiles.iter().enumerate().map(|(index, profile)| {
            let label = if profile.email.is_empty() { "ChatGPT connection" } else { &profile.email };
            json!({"id":profile.id,"label":format!("{}. {label}", index + 1),"connected":profile.connected()})
        }).collect();
        json!({"active":self.active,"connected":active.is_some_and(Profile::connected),
            "sharing":active.is_some_and(Profile::sharing),"profiles":profiles})
    }
}

pub struct Account {
    directory: PathBuf,
    legacy: PathBuf,
}

trait AccountIo: Sync {
    fn browser(&self, url: Url) -> impl Future<Output = Result<()>> + Send;
    fn request(&self, url: Url, request: Request) -> impl Future<Output = Result<Value>> + Send;
}

struct SystemAccountIo;

impl AccountIo for SystemAccountIo {
    async fn browser(&self, url: Url) -> Result<()> {
        tokio::task::spawn_blocking(move || desktop::open_browser(&url))
            .await
            .map_err(|_| AUTH_ERROR)?
    }

    async fn request(&self, url: Url, request: Request) -> Result<Value> {
        account_http::request(url, request).await
    }
}

impl Account {
    pub fn new(directory: PathBuf, legacy: PathBuf) -> Self {
        Self { directory, legacy }
    }

    fn vault(&self) -> Result<Vault<Profiles>> {
        let vault =
            Vault::<Profiles>::load(self.directory.join("chatgpt-accounts.bin"), &self.legacy)?;
        if vault.data.profiles.len() > MAX_PROFILES {
            return Err(AUTH_ERROR);
        }
        Ok(vault)
    }

    pub async fn settings(&self, action: &str, value: Value) -> Result<Value> {
        let io = SystemAccountIo;
        match action {
            "account_status" => Ok(self.vault()?.data.status()),
            "account_models" => Ok(json!(self.model_catalog(&io).await?)),
            "account_signin" => {
                self.sign_in(value.as_str().filter(|id| !id.is_empty()), &io)
                    .await
            }
            "account_select" => self.select(value.as_str().ok_or(AUTH_ERROR)?),
            "account_signout" => self.sign_out(&io).await,
            "account_usage" => {
                io.browser(address("https://chatgpt.com/?settings=usage"))
                    .await?;
                Ok(json!({}))
            }
            _ => Err(AUTH_ERROR),
        }
    }

    fn select(&self, id: &str) -> Result<Value> {
        let mut vault = self.vault()?;
        if !vault.data.profiles.iter().any(|profile| profile.id == id) {
            return Err(AUTH_ERROR);
        }
        vault.data.active = Some(id.into());
        vault.save()?;
        Ok(vault.data.status())
    }

    async fn sign_in(&self, id: Option<&str>, io: &impl AccountIo) -> Result<Value> {
        let mut vault = self.vault()?;
        let prior = id
            .map(|id| {
                vault
                    .data
                    .profiles
                    .iter()
                    .position(|profile| profile.id == id)
                    .ok_or(AUTH_ERROR)
            })
            .transpose()?;
        if prior.is_none() && vault.data.profiles.len() >= MAX_PROFILES {
            return Err(AUTH_ERROR);
        }
        let origin = self.host_id()?;
        let state = URL_SAFE_NO_PAD.encode(credentials::random::<32>()?);
        let nonce = URL_SAFE_NO_PAD.encode(credentials::random::<32>()?);
        let verifier = URL_SAFE_NO_PAD.encode(credentials::random::<48>()?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| "Could not start the local ChatGPT sign-in callback.")?;
        let callback_host = listener.local_addr().map_err(|_| AUTH_ERROR)?.to_string();
        let redirect_uri = format!("http://{callback_host}{CALLBACK_PATH}");
        let previous = prior.map(|index| vault.data.profiles[index].client_id.as_str());
        let mut authorization = address("https://auth.openai.com/api/accounts/authorize");
        authorization.query_pairs_mut().extend_pairs([
            ("client_id", previous.unwrap_or("dynamic_agent_client")),
            ("ext_agent_host_id", &origin),
            ("response_type", "code"),
            ("redirect_uri", &redirect_uri),
            ("scope", SCOPE),
            ("resource", RESOURCE),
            ("state", &state),
            ("nonce", &nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        if previous.is_none() {
            authorization
                .query_pairs_mut()
                .append_pair("agent_name_hint", "Word Refiner");
        }
        let (_, callback) = tokio::try_join!(
            io.browser(authorization),
            wait_for_callback(listener, callback_host, state)
        )?;
        let client_id = callback
            .client_id
            .as_deref()
            .or(previous)
            .filter(|client| {
                !client.is_empty()
                    && *client != "dynamic_agent_client"
                    && client.len() <= 256
                    && previous.is_none_or(|prior| prior == *client)
            })
            .ok_or(AUTH_ERROR)?
            .to_owned();
        // Keep the issued registration even if the one-time code cannot be exchanged.
        let index = if let Some(index) = prior {
            index
        } else {
            let index = vault.data.profiles.len();
            vault.data.profiles.push(Profile {
                id: Uuid::new_v4().to_string(),
                client_id: client_id.clone(),
                ..Profile::default()
            });
            vault.save()?;
            index
        };
        let tokens = exchange(
            io,
            &[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("code", &callback.code),
                ("code_verifier", &verifier),
                ("redirect_uri", &redirect_uri),
            ],
        )
        .await?;
        let identity = identify(io, token(&tokens, "id_token")?, &client_id, Some(&nonce)).await?;
        let profile = &mut vault.data.profiles[index];
        if profile.subject.is_some() && !identity.matches(profile) {
            return Err(AUTH_ERROR);
        }
        profile.set_credentials(&tokens)?;
        profile.issuer = Some(ISSUER.into());
        profile.subject = Some(identity.subject);
        profile.email = identity.email;
        vault.data.active = Some(profile.id.clone());
        vault.save()?;
        Ok(vault.data.status())
    }

    fn host_id(&self) -> Result<String> {
        let path = self.directory.join("chatgpt-host.json");
        match fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
        {
            Ok(mut file) => write!(
                file,
                "{}",
                json!({"id":format!("urn:uuid:{}", Uuid::new_v4())})
            )
            .map_err(|_| AUTH_ERROR)?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(AUTH_ERROR),
        }
        let bytes = credentials::read_file(&path, 4096)
            .map_err(|_| AUTH_ERROR)?
            .ok_or(AUTH_ERROR)?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| AUTH_ERROR)?;
        let id = value["id"].as_str().ok_or(AUTH_ERROR)?;
        Uuid::parse_str(id.strip_prefix("urn:uuid:").ok_or(AUTH_ERROR)?).map_err(|_| AUTH_ERROR)?;
        Ok(id.into())
    }

    pub async fn authorization(&self, model: &str) -> Result<String> {
        self.authorize(model, &SystemAccountIo).await
    }

    async fn authorize(&self, model: &str, io: &impl AccountIo) -> Result<String> {
        let access = self.access_token(io).await?;
        // The built-in default can be requested when the catalog is down.
        // The provider still enforces this token's model access on refinement.
        if model != DEFAULT_CHATGPT_MODEL
            && !listed_models(io, &access).await?.iter().any(|id| id == model)
        {
            return Err("The selected ChatGPT model is unavailable to this connection.");
        }
        Ok(access)
    }

    async fn model_catalog(&self, io: &impl AccountIo) -> Result<Vec<String>> {
        let access = self.access_token(io).await?;
        listed_models(io, &access).await
    }

    async fn access_token(&self, io: &impl AccountIo) -> Result<String> {
        let mut vault = self.vault()?;
        let index = vault
            .data
            .active()
            .ok_or("Connect a ChatGPT account in the Dashboard first.")?;
        let profile = &mut vault.data.profiles[index];
        if !profile.sharing() {
            return Err("Allow ChatGPT plan usage in the Dashboard to refine drafts.");
        }
        let expires_at = profile.expires_at;
        if expires_at.is_none_or(|expiry| expiry <= now_millis() + 60000.0) {
            profile.refresh(io).await.map_err(|error| {
                if expires_at.is_some_and(|expiry| expiry <= now_millis()) {
                    CHATGPT_LOGIN_EXPIRED
                } else {
                    error
                }
            })?;
            vault.save()?;
        }
        let profile = &vault.data.profiles[index];
        if !profile.sharing() {
            return Err(AUTH_ERROR);
        }
        profile.access_token.clone().ok_or(AUTH_ERROR)
    }

    async fn sign_out(&self, io: &impl AccountIo) -> Result<Value> {
        let mut vault = self.vault()?;
        let mut revoked = true;
        if let Some(index) = vault.data.active() {
            let profile = &mut vault.data.profiles[index];
            if let Some(refresh) = &profile.refresh_token {
                let result = async {
                    let metadata = discovery(io).await?;
                    let endpoint = issuer_url(&metadata["revocation_endpoint"])?;
                    io.request(
                        endpoint,
                        Request::Form(form(&[
                            ("token", refresh),
                            ("token_type_hint", "refresh_token"),
                            ("client_id", &profile.client_id),
                        ])),
                    )
                    .await
                }
                .await;
                revoked = result.is_ok();
            }
            profile.clear_credentials();
            vault.save()?;
        }
        let mut status = vault.data.status();
        status["revoked"] = json!(revoked);
        Ok(status)
    }
}

async fn listed_models(io: &impl AccountIo, access: &str) -> Result<Vec<String>> {
    let catalog = io
        .request(
            address("https://api.openai.com/v1/models"),
            Request::Bearer(access.to_owned()),
        )
        .await?;
    let mut seen = HashSet::new();
    Ok(catalog["models"]
        .as_array()
        .ok_or(AUTH_ERROR)?
        .iter()
        .filter(|entry| entry["visibility"] == "list")
        .filter_map(|entry| entry["slug"].as_str())
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 256
                && !id.chars().any(|c| c.is_whitespace() || c.is_control())
                && seen.insert(*id)
        })
        .map(str::to_owned)
        .collect())
}

fn now_millis() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.0
}
fn address(url: &str) -> Url {
    Url::parse(url).expect("built-in URL")
}

fn form(pairs: &[(&str, &str)]) -> String {
    form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs.iter().copied())
        .finish()
}

async fn exchange(io: &impl AccountIo, pairs: &[(&str, &str)]) -> Result<Value> {
    let mut pairs = pairs.to_vec();
    pairs.push(("resource", RESOURCE));
    io.request(
        address("https://auth.openai.com/api/accounts/oauth/token"),
        Request::Form(form(&pairs)),
    )
    .await
}

fn issuer_url(value: &Value) -> Result<Url> {
    let url = Url::parse(value.as_str().ok_or(AUTH_ERROR)?).map_err(|_| AUTH_ERROR)?;
    if url.origin() != address(ISSUER).origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(AUTH_ERROR);
    }
    Ok(url)
}

async fn discovery(io: &impl AccountIo) -> Result<Value> {
    let data = io
        .request(
            address("https://auth.openai.com/.well-known/openid-configuration"),
            Request::Get,
        )
        .await?;
    if data["issuer"] != ISSUER {
        return Err(AUTH_ERROR);
    }
    issuer_url(&data["jwks_uri"])?;
    issuer_url(&data["revocation_endpoint"])?;
    Ok(data)
}

struct Identity {
    subject: String,
    email: String,
}

impl Identity {
    fn matches(&self, profile: &Profile) -> bool {
        profile.subject.as_deref() == Some(&self.subject)
            && profile.issuer.as_deref() == Some(ISSUER)
    }
}

async fn identify(
    io: &impl AccountIo,
    token: &str,
    client: &str,
    nonce: Option<&str>,
) -> Result<Identity> {
    let metadata = discovery(io).await?;
    let keys = io
        .request(issuer_url(&metadata["jwks_uri"])?, Request::Get)
        .await?;
    validate_identity(token, &keys, client, nonce)
}

fn b64(value: &str) -> Result<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(value).map_err(|_| AUTH_ERROR)
}

fn validate_identity(
    token: &str,
    keys: &Value,
    client: &str,
    nonce: Option<&str>,
) -> Result<Identity> {
    if token.len() > 32768 {
        return Err(AUTH_ERROR);
    }
    let (signed, signature) = token.rsplit_once('.').ok_or(AUTH_ERROR)?;
    let (header, claims) = signed.split_once('.').ok_or(AUTH_ERROR)?;
    let header: Value = serde_json::from_slice(&b64(header)?).map_err(|_| AUTH_ERROR)?;
    if header["alg"] != "RS256" || header.get("crit").is_some() {
        return Err(AUTH_ERROR);
    }
    let kid = header["kid"].as_str().ok_or(AUTH_ERROR)?;
    let key = keys["keys"]
        .as_array()
        .and_then(|items| {
            items.iter().find(|item| {
                item["kid"] == kid
                    && item["kty"] == "RSA"
                    && (item["use"].is_null() || item["use"] == "sig")
                    && (item["alg"].is_null() || item["alg"] == "RS256")
            })
        })
        .ok_or(AUTH_ERROR)?;
    let modulus = b64(key["n"].as_str().ok_or(AUTH_ERROR)?)?;
    let exponent = b64(key["e"].as_str().ok_or(AUTH_ERROR)?)?;
    if !credentials::verify_rs256(&modulus, &exponent, signed.as_bytes(), &b64(signature)?) {
        return Err(AUTH_ERROR);
    }
    let claims: Value = serde_json::from_slice(&b64(claims)?).map_err(|_| AUTH_ERROR)?;
    let audience = &claims["aud"];
    let (matches, multiple) = match audience {
        Value::String(value) => (value == client, false),
        Value::Array(entries) => (
            entries.iter().all(Value::is_string) && entries.iter().any(|value| value == client),
            entries.len() > 1,
        ),
        _ => (false, false),
    };
    let now = now_millis() / 1000.0;
    if claims["iss"] != ISSUER
        || !matches
        || ((multiple || !claims["azp"].is_null()) && claims["azp"] != client)
        || !claims["exp"].as_f64().is_some_and(|value| value > now)
        || (claims.get("nbf").is_some()
            && !claims["nbf"]
                .as_f64()
                .is_some_and(|value| value <= now + 60.0))
        || nonce.is_some_and(|nonce| claims["nonce"] != nonce)
    {
        return Err(AUTH_ERROR);
    }
    let subject = claims["sub"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or(AUTH_ERROR)?
        .into();
    Ok(Identity {
        subject,
        email: claims["email"].as_str().unwrap_or_default().into(),
    })
}

struct Callback {
    code: String,
    client_id: Option<String>,
}

fn callback_data(request: &str, host: &str, expected: &str) -> Option<Result<Callback>> {
    let mut lines = request.split("\r\n");
    let mut first = lines.next()?.split(' ');
    if first.next()? != "GET" {
        return None;
    }
    let (path, query) = first.next()?.split_once('?')?;
    if path != CALLBACK_PATH
        || !matches!(first.next()?, "HTTP/1.1" | "HTTP/1.0")
        || first.next().is_some()
    {
        return None;
    }
    let mut hosts = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("Host").then(|| value.trim())
        });
    if hosts.next() != Some(host) || hosts.next().is_some() {
        return None;
    }
    let (mut state, mut code, mut client, mut error) = (None, None, None, None);
    for (key, value) in form_urlencoded::parse(query.as_bytes()) {
        let target = match key.as_ref() {
            "state" => &mut state,
            "code" => &mut code,
            "client_id" => &mut client,
            "error" => &mut error,
            _ => continue,
        };
        if target.replace(value.into_owned()).is_some() {
            return None;
        }
    }
    if state.as_deref() != Some(expected) {
        return None;
    }
    if error.is_some() {
        return Some(Err("ChatGPT authorization was declined or interrupted."));
    }
    Some(
        code.filter(|code| !code.is_empty())
            .map(|code| Callback {
                code,
                client_id: client,
            })
            .ok_or(AUTH_ERROR),
    )
}

async fn read_callback(mut stream: TcpStream, host: &str, state: &str) -> Option<Result<Callback>> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 2048];
    let request = loop {
        let read = stream.read(&mut buffer).await.ok()?;
        if read == 0 || bytes.len() + read > MAX_CALLBACK {
            break None;
        }
        bytes.extend_from_slice(&buffer[..read]);
        if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break std::str::from_utf8(&bytes[..index])
                .ok()
                .and_then(|request| callback_data(request, host, state));
        }
    };
    let (status, message) = match &request {
        Some(Ok(_)) => ("200 OK", "Authorization received. Return to Synumi."),
        _ => (
            "400 Bad Request",
            "Authorization did not complete. Return to Synumi.",
        ),
    };
    let headers = format!("HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{message}", message.len());
    let _ = stream.write_all(headers.as_bytes()).await;
    request
}

async fn wait_for_callback(listener: TcpListener, host: String, state: String) -> Result<Callback> {
    timeout(CALLBACK_TIMEOUT, async {
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                ready = connections.join_next(), if !connections.is_empty() => {
                    if let Some(Ok(Ok(Some(reply)))) = ready { return reply; }
                }
                connection = listener.accept(), if connections.len() < 8 => {
                    let (stream, _) = connection.map_err(|_| AUTH_ERROR)?;
                    let (host, state) = (host.clone(), state.clone());
                    connections.spawn(async move { timeout(Duration::from_secs(10), read_callback(stream, &host, &state)).await });
                }
            }
        }
    }).await.map_err(|_| "ChatGPT sign-in timed out. Start again from the Dashboard.")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeAccount {
        login: Mutex<std::collections::HashMap<String, String>>,
        jwks: Mutex<Value>,
        omit_sharing: bool,
        catalog_unavailable: bool,
        refresh_unavailable: bool,
    }

    impl AccountIo for FakeAccount {
        async fn browser(&self, url: Url) -> Result<()> {
            assert_eq!(url.origin(), address(ISSUER).origin());
            assert_eq!(url.path(), "/api/accounts/authorize");
            let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
            assert_eq!(query["code_challenge_method"], "S256");
            let mut callback = Url::parse(&query["redirect_uri"]).unwrap();
            assert_eq!(callback.host_str(), Some("127.0.0.1"));
            assert_eq!(callback.path(), CALLBACK_PATH);
            callback
                .query_pairs_mut()
                .extend_pairs([("state", "other-state"), ("code", "invalid")]);
            assert!(send_callback(&callback).await.starts_with("HTTP/1.1 400"));
            callback.set_query(None);
            callback.query_pairs_mut().extend_pairs([
                ("state", query["state"].as_str()),
                ("code", "synthetic-code"),
                ("client_id", "example-client"),
            ]);
            *self.login.lock().unwrap() = query;
            assert!(send_callback(&callback).await.starts_with("HTTP/1.1 200"));
            Ok(())
        }

        async fn request(&self, url: Url, request: Request) -> Result<Value> {
            match url.path() {
                "/api/accounts/oauth/token" => {
                    let Request::Form(body) = request else {
                        panic!("expected OAuth form")
                    };
                    let params: std::collections::HashMap<_, _> =
                        form_urlencoded::parse(body.as_bytes()).collect();
                    assert_eq!(params["client_id"], "example-client");
                    assert_eq!(params["resource"], RESOURCE);
                    if params["grant_type"] == "refresh_token" {
                        assert_eq!(params["refresh_token"], "synthetic-refresh");
                        if self.refresh_unavailable {
                            return Err("Synthetic refresh failure");
                        }
                        return Ok(
                            json!({"access_token":"rotated-access","refresh_token":"rotated-refresh","token_type":"Bearer","expires_in":3600}),
                        );
                    }
                    assert_eq!(params["code"], "synthetic-code");
                    let login = self.login.lock().unwrap();
                    assert_eq!(login["redirect_uri"], params["redirect_uri"]);
                    assert_eq!(
                        login["code_challenge"],
                        URL_SAFE_NO_PAD.encode(Sha256::digest(params["code_verifier"].as_bytes()))
                    );
                    let id = self.identity(&login["nonce"]);
                    Ok(
                        json!({"access_token":"synthetic-access","refresh_token":"synthetic-refresh","id_token":id,
                        "token_type":"Bearer","scope":if self.omit_sharing { "openid email" } else { SCOPE },"expires_in":1}),
                    )
                }
                "/.well-known/openid-configuration" => {
                    Ok(json!({"issuer":ISSUER,"jwks_uri":format!("{ISSUER}/keys"),
                    "revocation_endpoint":format!("{ISSUER}/revoke")}))
                }
                "/keys" => Ok(self.jwks.lock().unwrap().clone()),
                "/v1/models" => {
                    assert!(matches!(request, Request::Bearer(token) if token == "rotated-access"));
                    if self.catalog_unavailable {
                        return Err("Synthetic catalog failure");
                    }
                    Ok(json!({"models":[
                        {"visibility":"list","slug":"synthetic-model","private":"synthetic-metadata"},
                        {"visibility":"list","slug":"another-model"},
                        {"visibility":"list","slug":"synthetic-model"},
                        {"visibility":"hidden","slug":"hidden-model"},
                        {"visibility":"list","slug":"bad model"},
                        {"visibility":"list","slug":42},
                        {"slug":"unknown-visibility"}
                    ]}))
                }
                "/revoke" => {
                    assert!(
                        matches!(request, Request::Form(body) if body.contains("token=rotated-refresh"))
                    );
                    Ok(Value::Null)
                }
                _ => panic!("unexpected fake endpoint"),
            }
        }
    }

    impl FakeAccount {
        fn identity(&self, nonce: &str) -> String {
            let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","kid":"synthetic"}"#);
            let claims = json!({"iss":ISSUER,"sub":"local-test-account","aud":"example-client","exp":now_millis()/1000.0+3600.0,"nonce":nonce});
            let input = format!("{header}.{}", URL_SAFE_NO_PAD.encode(claims.to_string()));
            let (modulus, exponent, signature) = credentials::sign_rs256_for_test(input.as_bytes());
            *self.jwks.lock().unwrap() = json!({"keys":[{"kid":"synthetic","kty":"RSA","n":URL_SAFE_NO_PAD.encode(modulus),"e":URL_SAFE_NO_PAD.encode(exponent)}]});
            format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature))
        }
    }

    async fn send_callback(url: &Url) -> String {
        let host = format!("127.0.0.1:{}", url.port().unwrap());
        let mut stream = TcpStream::connect(&host).await.unwrap();
        let request = format!(
            "GET {} HTTP/1.1\r\nHost: {host}\r\n\r\n",
            &url[url::Position::BeforePath..]
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await.unwrap();
        reply
    }

    #[tokio::test]
    async fn sign_in_validates_identity_refreshes_the_selected_account_and_revokes_on_sign_out() {
        let directory = std::env::temp_dir().join(format!("wr-account-{}", Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let account = Account::new(directory.clone(), directory.clone());
        let fake = FakeAccount::default();
        assert!(account.model_catalog(&fake).await.is_err());
        let state = account.sign_in(None, &fake).await.unwrap();
        assert_eq!(state["sharing"], true);
        assert!(!state.to_string().contains("synthetic-access"));
        let models = account.model_catalog(&fake).await.unwrap();
        assert_eq!(models, ["synthetic-model", "another-model"]);
        let authorization = account.authorize("synthetic-model", &fake).await.unwrap();
        assert_eq!(authorization, "rotated-access");
        assert!(account.authorize("hidden-model", &fake).await.is_err());

        let catalog_down = FakeAccount {
            catalog_unavailable: true,
            ..Default::default()
        };
        assert!(account.model_catalog(&catalog_down).await.is_err());
        assert_eq!(
            account.authorize(DEFAULT_CHATGPT_MODEL, &catalog_down).await.unwrap(),
            "rotated-access"
        );
        assert!(account.authorize("synthetic-model", &catalog_down).await.is_err());

        assert_eq!(account.sign_out(&fake).await.unwrap()["connected"], false);
        assert!(account.model_catalog(&fake).await.is_err());
        assert!(account.authorize(DEFAULT_CHATGPT_MODEL, &fake).await.is_err());
        #[cfg(windows)]
        assert!(!fs::read(directory.join("chatgpt-accounts.bin"))
            .unwrap()
            .windows(16)
            .any(|bytes| bytes == b"synthetic-access"));

        let identity_only = FakeAccount {
            omit_sharing: true,
            ..Default::default()
        };
        assert_eq!(
            account.sign_in(None, &identity_only).await.unwrap()["sharing"],
            false
        );
        assert!(account
            .authorize(DEFAULT_CHATGPT_MODEL, &identity_only)
            .await
            .is_err());
        assert!(account.model_catalog(&identity_only).await.is_err());

        #[cfg(windows)]
        fs::remove_file(directory.join("chatgpt-accounts.bin")).unwrap();
        fs::remove_file(directory.join("chatgpt-host.json")).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[tokio::test]
    async fn failed_refresh_reports_expiry_only_after_the_chatgpt_login_expires() {
        let directory = std::env::temp_dir().join(format!("wr-account-expiry-{}", Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let account = Account::new(directory.clone(), directory.clone());
        let mut vault = account.vault().unwrap();
        vault.data.active = Some("example".into());
        vault.data.profiles.push(Profile {
            id: "example".into(),
            client_id: "example-client".into(),
            access_token: Some("synthetic-access".into()),
            refresh_token: Some("synthetic-refresh".into()),
            expires_at: Some(now_millis() + 40000.0),
            scopes: vec![SHARING.into()],
            ..Profile::default()
        });
        vault.save().unwrap();
        let offline = FakeAccount { refresh_unavailable: true, ..Default::default() };
        assert_eq!(
            account.authorize(DEFAULT_CHATGPT_MODEL, &offline).await,
            Err("Synthetic refresh failure")
        );

        vault.data.profiles[0].expires_at = Some(now_millis() - 60000.0);
        vault.save().unwrap();
        assert_eq!(
            account.authorize(DEFAULT_CHATGPT_MODEL, &offline).await,
            Err(CHATGPT_LOGIN_EXPIRED)
        );
        assert_eq!(account.model_catalog(&offline).await, Err(CHATGPT_LOGIN_EXPIRED));

        let online = FakeAccount::default();
        assert_eq!(account.authorize(DEFAULT_CHATGPT_MODEL, &online).await.unwrap(), "rotated-access");
        #[cfg(windows)]
        fs::remove_file(directory.join("chatgpt-accounts.bin")).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn callback_rejects_duplicate_parameters_and_wrong_host() {
        let request = "GET /auth/callback?state=right&code=first&code=second HTTP/1.1\r\nHost: 127.0.0.1:42201";
        assert!(callback_data(request, "127.0.0.1:42201", "right").is_none());
        let request = "GET /auth/callback?state=right&code=first HTTP/1.1\r\nHost: 127.0.0.1:42202";
        assert!(callback_data(request, "127.0.0.1:42201", "right").is_none());
    }

    #[test]
    fn token_requires_matching_client_and_nonce_and_a_valid_signature() {
        let fake = FakeAccount::default();
        let mut token = fake.identity("expected");
        let jwks = fake.jwks.lock().unwrap();
        assert!(validate_identity(&token, &jwks, "example-client", Some("expected")).is_ok());
        assert!(validate_identity(&token, &jwks, "other-client", Some("expected")).is_err());
        assert!(validate_identity(&token, &jwks, "example-client", Some("other")).is_err());
        let (signed, signature) = token.rsplit_once('.').unwrap();
        let prefix = signed.to_owned();
        let mut bytes = b64(signature).unwrap();
        bytes[0] ^= 1;
        token = format!("{prefix}.{}", URL_SAFE_NO_PAD.encode(bytes));
        assert!(validate_identity(&token, &jwks, "example-client", Some("expected")).is_err());
    }
}
