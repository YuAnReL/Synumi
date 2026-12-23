use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use url::{Host, Url};
use uuid::Uuid;

const MAX_BYTES: u64 = 65_536;
const FIELDS: &[&str] = &[
    "provider",
    "model",
    "openrouter_image_model",
    "model_reasoning_effort",
    "workflow_agent_reasoning_effort",
    "timeout_seconds",
    "base_url",
    "api_key_env",
    "credential_id",
    "response_format",
    "max_output_tokens",
];
pub const DEFAULT_CHATGPT_MODEL: &str = "gpt-6-luna";

pub fn api_provider(provider: &str) -> bool {
    matches!(
        provider,
        "openai_api" | "openrouter" | "openai_compatible" | "anthropic"
    )
}

pub fn endpoint(settings: &Value) -> Option<&str> {
    validate_base_url(settings).ok()
}

#[derive(Debug, PartialEq, Eq)]
pub enum BaseUrlError {
    Required,
    Invalid,
    HttpsRequired,
    ExtraParts,
    EndpointPath,
    FixedProvider,
}

pub fn validate_base_url(settings: &Value) -> Result<&str, BaseUrlError> {
    use BaseUrlError::*;

    let provider = settings["provider"].as_str().ok_or(Invalid)?;
    let default = match provider {
        "openai_api" => "https://api.openai.com/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        "anthropic" => "https://api.anthropic.com/v1",
        "openai_compatible" => "",
        _ => return Err(Invalid),
    };
    let value = match settings.get("base_url") {
        Some(value) => value.as_str().ok_or(Invalid)?,
        None => default,
    };
    if value.is_empty() {
        return Err(Required);
    }
    if value.len() > 4096 || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Invalid);
    }
    let (_, authority) = value.split_once("://").ok_or(Invalid)?;
    let authority = authority.split('/').next().ok_or(Invalid)?;
    if authority.is_empty() || value.contains('\\') {
        return Err(Invalid);
    }
    if authority.contains('@') {
        return Err(ExtraParts);
    }
    let url = Url::parse(value).map_err(|_| Invalid)?;
    let loopback = match url.host().ok_or(Invalid)? {
        Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"),
        Host::Ipv4(address) => address.is_loopback(),
        Host::Ipv6(address) => address.is_loopback(),
    };
    if !(url.scheme() == "https" || url.scheme() == "http" && loopback) {
        return Err(HttpsRequired);
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(ExtraParts);
    }
    let value = value.trim_end_matches('/');
    if ["/responses", "/chat/completions", "/messages"]
        .iter()
        .any(|suffix| value.ends_with(suffix))
    {
        return Err(EndpointPath);
    }
    if matches!(provider, "openai_api" | "openrouter") && value != default {
        return Err(FixedProvider);
    }
    Ok(value)
}

pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 32768 && key.bytes().all(|byte| byte.is_ascii_graphic())
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "u64")]
pub struct OutputTokenLimit(u64);

impl Default for OutputTokenLimit {
    fn default() -> Self {
        Self(32_768)
    }
}

impl TryFrom<u64> for OutputTokenLimit {
    type Error = &'static str;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        (256..=65_536).contains(&value).then_some(Self(value))
            .ok_or("Invalid output token limit")
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "String")]
pub struct ReasoningEffort(String);

impl TryFrom<String> for ReasoningEffort {
    type Error = &'static str;

    fn try_from(level: String) -> Result<Self, Self::Error> {
        match level.as_str() {
            "default" | "inherit" | "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" => Ok(Self(level)),
            _ => Err("Invalid reasoning effort"),
        }
    }
}

impl ReasoningEffort {
    pub fn supported(&self, provider: &str, model: &str) -> bool {
        let level = self.0.as_str();
        match provider {
            _ if level == "inherit" => true,
            "openrouter" if model.split(':').next() == Some("z-ai/glm-5.3-flash") =>
                matches!(level, "default" | "low" | "high" | "max"),
            "anthropic" => matches!(level, "default" | "low" | "medium" | "high" | "xhigh" | "max")
                && !(level == "xhigh" && model.contains("-4-6")),
            _ => true,
        }
    }
}

pub type NodeEfforts = std::collections::BTreeMap<String, ReasoningEffort>;

#[derive(Clone)]
pub struct Settings {
    pub provider: String,
    pub model: String,
    pub openrouter_image_model: Option<String>,
    pub base_url: String,
    pub credential_id: String,
    pub(crate) effort: Option<String>,
    pub(crate) workflow_agent_effort: Option<ReasoningEffort>,
    pub(crate) node_efforts: NodeEfforts,
    pub(crate) timeout: u64,
    pub(crate) max_tokens: u64,
    pub(crate) context_window: Option<usize>,
    pub(crate) format: String,
    pub(crate) key_env: String,
}

fn optional_string<'a>(settings: &'a Value, field: &str, default: &'a str) -> Option<&'a str> {
    settings.get(field).map_or(Some(default), Value::as_str)
}

fn integer(settings: &Value, field: &str, default: u64, min: u64, max: u64) -> Option<u64> {
    let value = settings.get(field).map_or(Some(default), Value::as_u64)?;
    (min..=max).contains(&value).then_some(value)
}

impl Settings {
    pub fn with_node_efforts(mut self, efforts: &NodeEfforts) -> Self {
        self.node_efforts.clone_from(efforts);
        self
    }

    pub(crate) fn apply_effort(&mut self, level: Option<&ReasoningEffort>) {
        match level.map(|level| level.0.as_str()) {
            Some("inherit") => {}
            None | Some("default") => self.effort = None,
            Some(level) => self.effort = Some(level.to_owned()),
        }
    }

    pub fn with_output_limit(mut self, limit: OutputTokenLimit) -> Self {
        self.max_tokens = limit.0;
        self
    }

    pub fn parse(settings: &Value) -> Option<Self> {
        let provider = settings["provider"].as_str()?;
        let account = provider == "openai_chatgpt";
        if !account && !api_provider(provider) {
            return None;
        }
        let default_model = if account { DEFAULT_CHATGPT_MODEL } else { "" };
        let model = optional_string(settings, "model", default_model)?;
        if model.trim().is_empty() {
            return None;
        }
        let valid_id = |id: &str| !id.is_empty() && id.chars().count() <= 256
            && !id.chars().any(|c| c.is_whitespace() || c.is_control());
        let openrouter_image_model = match settings.get("openrouter_image_model") {
            None => None, // Existing single-model profiles keep their original capabilities.
            Some(value) if provider == "openrouter" && valid_id(model) =>
                Some(value.as_str().filter(|id| valid_id(id))?.to_owned()),
            Some(_) => return None,
        };
        let effort = match settings.get("model_reasoning_effort") {
            Some(value) => {
                let effort = value.as_str()?;
                if !matches!(
                    effort,
                    "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"
                ) {
                    return None;
                }
                Some(effort.into())
            }
            None => None,
        };
        let workflow_agent_effort = match settings.get("workflow_agent_reasoning_effort") {
            None => None,
            Some(value) => {
                let level = ReasoningEffort::try_from(value.as_str()?.to_owned()).ok()?;
                if !level.supported(provider, model) {
                    return None;
                }
                Some(level)
            }
        };
        let timeout = integer(settings, "timeout_seconds", 60, 1, 120)?;
        let context_window = settings.get("context_window_tokens")
            .and_then(Value::as_u64)
            .filter(|value| (8192..=2_000_000).contains(value))
            .map(|value| value as usize);
        let mut result = Self {
            provider: provider.into(),
            model: model.into(),
            openrouter_image_model,
            base_url: String::new(),
            credential_id: String::new(),
            effort,
            workflow_agent_effort,
            node_efforts: NodeEfforts::new(),
            timeout,
            max_tokens: OutputTokenLimit::default().0,
            context_window,
            format: "prompt".into(),
            key_env: String::new(),
        };
        if account {
            return Some(result);
        }
        for field in ["model", "api_key_env", "credential_id"] {
            if let Some(value) = settings.get(field) {
                let value = value.as_str()?;
                if value.trim().is_empty()
                    || value.chars().count() > 256
                    || value.chars().any(|c| c < ' ')
                {
                    return None;
                }
            }
        }
        let key_env = optional_string(
            settings,
            "api_key_env",
            match provider {
                "openai_api" => "OPENAI_API_KEY",
                "openrouter" => "OPENROUTER_API_KEY",
                "anthropic" => "ANTHROPIC_API_KEY",
                _ => "WORD_REFINER_API_KEY",
            },
        )?;
        let mut name = key_env.bytes();
        if !name
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
            || !name.all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return None;
        }
        let format = optional_string(settings, "response_format", "prompt")?;
        if !matches!(format, "prompt" | "json_object" | "json_schema") {
            return None;
        }
        result.base_url = endpoint(settings)?.into();
        result.credential_id = optional_string(settings, "credential_id", "")?.into();
        if let Some(value) = settings.get("max_output_tokens") {
            result = result.with_output_limit(OutputTokenLimit::try_from(value.as_u64()?).ok()?);
        }
        result.format = format.into();
        result.key_env = key_env.into();
        Some(result)
    }
}

pub struct SettingsFile {
    path: PathBuf,
    original: Vec<u8>,
    fields: Map<String, Value>,
    revision: String,
    retired: bool,
}

fn invalid() -> io::Error {
    io::Error::other("Invalid or stale provider settings")
}

fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid());
    }
    Ok(bytes)
}

fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(data)?;
    file.sync_all()
}

impl SettingsFile {
    pub fn load(path: &Path) -> io::Result<Self> {
        let original = read_bytes(path)?;
        let value: Value = serde_json::from_slice(&original).map_err(|_| invalid())?;
        let fields = value.as_object().ok_or_else(invalid)?;
        let retired = value.get("provider").is_none() || value["provider"] == "codex";
        if !retired && Settings::parse(&value).is_none() {
            return Err(invalid());
        }
        let mut revision = String::with_capacity(64);
        for byte in Sha256::digest(&original) {
            write!(revision, "{byte:02x}").unwrap();
        }
        Ok(Self {
            path: path.into(),
            revision,
            original,
            fields: fields.clone(),
            retired,
        })
    }

    pub fn settings(&self) -> Option<Settings> {
        Settings::parse(&Value::Object(self.fields.clone()))
    }

    pub fn view(&self) -> Value {
        if self.retired {
            return json!({"revision": self.revision, "provider_removed": true,
                "settings": {"provider": "openai_chatgpt", "model": DEFAULT_CHATGPT_MODEL}});
        }
        let settings: Map<_, _> = self
            .fields
            .iter()
            .filter(|(key, _)| FIELDS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        json!({"revision": self.revision, "settings": settings})
    }

    pub fn updated(&self, revision: &str, fields: &Map<String, Value>) -> io::Result<Vec<u8>> {
        if revision != self.revision || fields.keys().any(|key| !FIELDS.contains(&key.as_str())) {
            return Err(invalid());
        }
        let mut updated = self.fields.clone();
        updated.retain(|key, _| !FIELDS.contains(&key.as_str()) && key != "codex_path");
        updated.extend(fields.clone());
        let value = Value::Object(updated);
        Settings::parse(&value).ok_or_else(invalid)?;
        let mut bytes = serde_json::to_vec_pretty(&value).map_err(|_| invalid())?;
        bytes.push(b'\n');
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid());
        }
        Ok(bytes)
    }

    pub fn save(&self, revision: &str, fields: &Map<String, Value>) -> io::Result<()> {
        let bytes = self.updated(revision, fields)?;
        let name = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(invalid)?;
        let temporary = self
            .path
            .with_file_name(format!("{name}.{}.tmp", Uuid::new_v4()));
        let result = (|| {
            write_new(&temporary, &bytes)?;
            if read_bytes(&self.path)? != self.original {
                return Err(invalid());
            }
            let backup = self.path.with_file_name(format!(
                "{name}.before-model-settings.{}.json",
                Uuid::new_v4()
            ));
            write_new(&backup, &self.original)?;
            if read_bytes(&self.path)? != self.original {
                return Err(invalid());
            }
            fs::rename(&temporary, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_fixed_destinations_and_loopback_without_normalizing_key_bindings() {
        use BaseUrlError::*;

        for (url, expected) in [
            (
                "https://custom.invalid/v1/",
                Ok("https://custom.invalid/v1"),
            ),
            ("http://127.0.0.1:8000/v1", Ok("http://127.0.0.1:8000/v1")),
            ("http://[::1]:8000/v1", Ok("http://[::1]:8000/v1")),
            ("", Err(Required)),
            ("custom.invalid/v1", Err(Invalid)),
            ("http://192.168.1.1/v1", Err(HttpsRequired)),
            ("https://@custom.invalid/v1", Err(ExtraParts)),
            ("https://custom.invalid/v1?query", Err(ExtraParts)),
            ("https://custom.invalid/v1#fragment", Err(ExtraParts)),
            (
                "https://custom.invalid/v1/chat/completions/",
                Err(EndpointPath),
            ),
            ("https://custom.invalid/v1/messages", Err(EndpointPath)),
        ] {
            let settings = json!({"provider":"openai_compatible","model":"demo","base_url":url});
            assert_eq!(validate_base_url(&settings), expected, "{url}");
            assert_eq!(
                Settings::parse(&settings).is_some(),
                expected.is_ok(),
                "{url}"
            );
        }
        let value =
            json!({"provider":"openai_api","model":"demo","base_url":"https://custom.invalid/v1"});
        assert_eq!(validate_base_url(&value), Err(FixedProvider));
        assert!(Settings::parse(&value).is_none());
    }

    #[test]
    fn saves_existing_file_atomically_and_rejects_external_changes() {
        let directory = std::env::temp_dir().join(format!("synumi-provider-{}", Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("provider.json");
        let initial = br#"{"model":"legacy","codex_path":"old","unrelated":true}"#;
        fs::write(&path, initial).unwrap();
        let before = SettingsFile::load(&path).unwrap();
        assert_eq!(before.view()["provider_removed"], true);
        assert!(before.settings().is_none());
        let new_fields = json!({"provider":"openai_api","model":"demo"});
        let new_fields = new_fields.as_object().unwrap();
        assert!(before.save("obsolete", new_fields).is_err());
        before
            .save(before.view()["revision"].as_str().unwrap(), new_fields)
            .unwrap();
        assert!(before
            .save(before.view()["revision"].as_str().unwrap(), new_fields)
            .is_err());
        let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["unrelated"], true);
        assert!(saved.get("codex_path").is_none());
        let files: Vec<_> = directory
            .read_dir()
            .unwrap()
            .map(|file| file.unwrap().path())
            .collect();
        let backup = files.iter().find(|file| file.as_path() != path).unwrap();
        assert_eq!(fs::read(backup).unwrap(), initial);
        for file in files {
            fs::remove_file(file).unwrap();
        }
        fs::remove_dir(directory).unwrap();
    }
}
