use crate::{credentials::Vault, worker::Workers};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use url::{Host, Url};
use uuid::Uuid;

const INVALID: &str =
    "Could not update the provider. Check the fields, then reopen Settings if the file changed.";
const KEY_UNAVAILABLE: &str = "The selected saved API key is unavailable.";
const MAX_KEYS: usize = 1000;
const FIELDS: &[&str] = &[
    "provider",
    "model",
    "base_url",
    "model_reasoning_effort",
    "timeout_seconds",
    "max_output_tokens",
    "response_format",
    "api_key_env",
];
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default, Deserialize, Serialize)]
struct KeyList {
    entries: Vec<SavedKey>,
}

#[derive(Deserialize, Serialize)]
struct SavedKey {
    id: String,
    provider: String,
    base_url: String,
    key: String,
}

impl SavedKey {
    fn matches(&self, provider: &str, endpoint: &str, id: &str) -> bool {
        self.provider == provider && self.base_url == endpoint && self.id == id
    }
}

pub struct ModelSettings {
    directory: PathBuf,
    legacy: PathBuf,
}

pub fn api_provider(provider: &str) -> bool {
    matches!(
        provider,
        "openai_api" | "openrouter" | "openai_compatible" | "anthropic"
    )
}

fn endpoint(settings: &Value) -> Result<&str> {
    let provider = settings["provider"].as_str().ok_or(INVALID)?;
    let default = match provider {
        "openai_api" => "https://api.openai.com/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        "anthropic" => "https://api.anthropic.com/v1",
        "openai_compatible" => "",
        _ => return Ok(""),
    };
    let value = settings["base_url"]
        .as_str()
        .filter(|value| !value.is_empty())
        .unwrap_or(default);
    if value.len() > 4096
        || value
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(INVALID);
    }
    let url = Url::parse(value).map_err(|_| INVALID)?;
    let loopback = match url.host().ok_or(INVALID)? {
        Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"),
        Host::Ipv4(address) => address.is_loopback(),
        Host::Ipv6(address) => address.is_loopback(),
    };
    let value = value.trim_end_matches('/');
    if !(url.scheme() == "https" || url.scheme() == "http" && loopback)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || ["/responses", "/chat/completions", "/messages"]
            .iter()
            .any(|suffix| value.ends_with(suffix))
        || (matches!(provider, "openai_api" | "openrouter") && value != default)
    {
        return Err(INVALID);
    }
    Ok(value)
}

impl ModelSettings {
    pub fn new(directory: PathBuf, legacy: PathBuf) -> Self {
        Self { directory, legacy }
    }

    fn vault(&self) -> Result<Vault<KeyList>> {
        let vault = Vault::<KeyList>::load(self.directory.join("provider-keys.bin"), &self.legacy)?;
        if vault.data.entries.len() > MAX_KEYS {
            return Err(INVALID);
        }
        Ok(vault)
    }

    pub async fn read(&self, workers: &Workers) -> Result<Value> {
        let read = workers.provider_settings("get", json!({})).await?;
        self.public_view(read)
    }

    fn public_view(&self, read: Value) -> Result<Value> {
        let mut fields = read["settings"].as_object().ok_or(INVALID)?.clone();
        fields.retain(|key, _| FIELDS.contains(&key.as_str()) || key == "credential_id");
        if fields.values().any(|value| {
            !(value.is_number() || value.as_str().is_some_and(|text| text.len() <= 4096))
        }) {
            return Err(INVALID);
        }
        let settings = Value::Object(fields);
        let provider = settings["provider"]
            .as_str()
            .filter(|provider| *provider == "openai_chatgpt" || api_provider(provider))
            .ok_or(INVALID)?;
        let has_key = match settings["credential_id"]
            .as_str()
            .filter(|id| !id.is_empty())
        {
            Some(id) if api_provider(provider) => {
                let base = endpoint(&settings)?;
                self.vault()?
                    .data
                    .entries
                    .iter()
                    .any(|key| key.matches(provider, base, id))
            }
            _ => false,
        };
        let revision = read["revision"]
            .as_str()
            .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or(INVALID)?;
        let mut view = json!({"settings":settings,"revision":revision,"has_api_key":has_key});
        if read["provider_removed"] == true {
            view["provider_removed"] = json!(true);
        }
        Ok(view)
    }

    pub async fn save(&self, workers: &Workers, value: Value) -> Result<Value> {
        let mut fields = value["settings"].as_object().ok_or(INVALID)?.clone();
        if value.as_object().is_none_or(|object| {
            object
                .keys()
                .any(|key| !matches!(key.as_str(), "revision" | "settings" | "api_key"))
        }) || fields.keys().any(|key| !FIELDS.contains(&key.as_str()))
        {
            return Err(INVALID);
        }
        let revision = value["revision"].as_str().ok_or(INVALID)?;
        let key = match value.get("api_key") {
            Some(value) => value.as_str().ok_or(INVALID)?,
            None => "",
        };
        if key.len() > 32768
            || key
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(INVALID);
        }
        let provider = fields
            .get("provider")
            .and_then(Value::as_str)
            .filter(|provider| *provider == "openai_chatgpt" || api_provider(provider))
            .ok_or(INVALID)?
            .to_owned();
        let current = self.read(workers).await?;
        if current["revision"] != revision || (!api_provider(&provider) && !key.is_empty()) {
            return Err(INVALID);
        }
        let mut base = String::new();
        if api_provider(&provider) {
            base = endpoint(&Value::Object(fields.clone()))?.to_owned();
            fields.insert("base_url".into(), json!(base));
            let old = &current["settings"];
            if old["provider"] == provider && endpoint(old)? == base {
                if let Some(id) = old.get("credential_id") {
                    fields.insert("credential_id".into(), id.clone());
                }
            }
        }
        workers
            .provider_settings("validate", json!({"revision":revision,"settings":fields}))
            .await?;
        if !key.is_empty() {
            let mut vault = self.vault()?;
            if vault.data.entries.len() >= MAX_KEYS {
                return Err(INVALID);
            }
            let id = Uuid::new_v4().to_string();
            fields.insert("credential_id".into(), json!(id));
            vault.data.entries.push(SavedKey {
                id,
                provider,
                base_url: base,
                key: key.into(),
            });
            vault.save()?;
        }
        let saved = workers
            .provider_settings("save", json!({"revision":revision,"settings":fields}))
            .await?;
        self.public_view(saved)
    }

    pub fn authorization(&self, setup: &Value) -> Result<Value> {
        let provider = setup["provider"]
            .as_str()
            .filter(|provider| api_provider(provider))
            .ok_or(KEY_UNAVAILABLE)?;
        let id = setup["credential_id"].as_str().ok_or(KEY_UNAVAILABLE)?;
        if id.is_empty() {
            return Ok(Value::Null);
        }
        let base = setup["base_url"].as_str().ok_or(KEY_UNAVAILABLE)?;
        let model = setup["model"].as_str().ok_or(KEY_UNAVAILABLE)?;
        let vault = self.vault()?;
        let key = vault
            .data
            .entries
            .iter()
            .find(|key| key.matches(provider, base, id))
            .ok_or(KEY_UNAVAILABLE)?;
        Ok(
            json!({"provider":provider,"base_url":base,"model":model,"credential_id":id,"api_key":key.key}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_key_cannot_leak_to_another_provider_or_endpoint() {
        let directory = std::env::temp_dir().join(format!("wr-model-{}", Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let settings = ModelSettings::new(directory.clone(), directory.clone());
        assert!(endpoint(
            &json!({"provider":"openai_api","base_url":"https://example.invalid/v1"})
        )
        .is_err());
        assert!(endpoint(
            &json!({"provider":"openai_compatible","base_url":"http://192.168.1.1/v1"})
        )
        .is_err());
        let mut vault = settings.vault().unwrap();
        vault.data.entries.push(SavedKey {
            id: "saved".into(),
            provider: "openai_compatible".into(),
            base_url: "https://one.example.invalid/v1".into(),
            key: "synthetic-private-key".into(),
        });
        vault.save().unwrap();
        let mut request = json!({"provider":"openai_compatible","model":"synthetic", "base_url":"https://one.example.invalid/v1", "credential_id":"saved"});
        assert_eq!(
            settings.authorization(&request).unwrap()["api_key"],
            "synthetic-private-key"
        );
        let view = settings
            .public_view(json!({"revision":"0".repeat(64), "settings":request}))
            .unwrap();
        assert_eq!(view["has_api_key"], true);
        assert!(!view.to_string().contains("synthetic-private-key"));
        request["base_url"] = json!("https://other.example.invalid/v1");
        assert!(settings.authorization(&request).is_err());
        std::fs::remove_file(directory.join("provider-keys.bin")).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}
