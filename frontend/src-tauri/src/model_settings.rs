use crate::credentials::Vault;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use synumi_refinement::{
    api_provider, endpoint, valid_key, validate_base_url, BaseUrlError, Settings, SettingsFile,
    DEFAULT_CHATGPT_MODEL,
};
use uuid::Uuid;

const INVALID: &str = "providerFieldsInvalid";
const READ_FAILED: &str = "providerFileReadFailed";
const WRITE_FAILED: &str = "providerFileWriteFailed";
const FILE_CHANGED: &str = "providerFileChanged";
const KEY_INVALID: &str = "providerKeyInvalid";
const KEY_UNAVAILABLE: &str = "The selected saved API key is unavailable.";
const MAX_KEYS: usize = 1000;
pub(crate) const DEFAULT_OPENROUTER_MODEL: &str = "openai/gpt-6-luna";
const FIELDS: &[&str] = &[
    "provider",
    "model",
    "openrouter_image_model",
    "base_url",
    "model_reasoning_effort",
    "workflow_agent_reasoning_effort",
    "timeout_seconds",
    "max_output_tokens",
    "response_format",
    "api_key_env",
];
type Result<T> = std::result::Result<T, &'static str>;

fn base_url_message(error: BaseUrlError) -> &'static str {
    match error {
        BaseUrlError::Required => "baseUrlRequired",
        BaseUrlError::Invalid => "baseUrlInvalid",
        BaseUrlError::HttpsRequired => "baseUrlHttpsRequired",
        BaseUrlError::ExtraParts => "baseUrlExtraParts",
        BaseUrlError::EndpointPath => "baseUrlEndpointPath",
        BaseUrlError::FixedProvider => "baseUrlFixedProvider",
    }
}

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
    file: PathBuf,
}

impl ModelSettings {
    pub fn new(directory: PathBuf, legacy: PathBuf, file: PathBuf) -> Self {
        Self {
            directory,
            legacy,
            file,
        }
    }

    fn vault(&self) -> Result<Vault<KeyList>> {
        let vault = Vault::<KeyList>::load(self.directory.join("provider-keys.bin"), &self.legacy)?;
        if vault.data.entries.len() > MAX_KEYS {
            return Err(INVALID);
        }
        Ok(vault)
    }

    fn file(&self) -> Result<SettingsFile> {
        SettingsFile::load(&self.file).map_err(|_| READ_FAILED)
    }

    pub fn configured(&self) -> Result<Settings> {
        self.file()?.settings().ok_or(INVALID)
    }

    // Use only the provider settings allowlist. An API key stays in the vault.
    pub fn workflow_defaults(&self) -> Result<Value> {
        let file = self.file()?;
        file.settings().ok_or(INVALID)?;
        let mut settings = file.view()["settings"].take();
        if let Some(fields) = settings.as_object_mut() {
            fields.remove("workflow_agent_reasoning_effort");
        }
        if settings["provider"] == "openrouter" && settings.get("openrouter_image_model").is_none() {
            settings["openrouter_image_model"] = json!(DEFAULT_OPENROUTER_MODEL);
        }
        Ok(settings)
    }

    pub fn configured_at_revision(&self, revision: &str) -> Result<Settings> {
        let file = self.file()?;
        if file.view()["revision"] != revision {
            return Err(FILE_CHANGED);
        }
        file.settings().ok_or(INVALID)
    }

    pub fn read(&self) -> Result<Value> {
        self.public_view(self.file()?.view())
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
                let base = endpoint(&settings).ok_or(INVALID)?;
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
        let mut view = json!({
            "settings": settings,
            "revision": revision,
            "has_api_key": has_key,
            "default_chatgpt_model": DEFAULT_CHATGPT_MODEL,
            "default_openrouter_model": DEFAULT_OPENROUTER_MODEL,
        });
        if read["provider_removed"] == true {
            view["provider_removed"] = json!(true);
        }
        Ok(view)
    }

    pub fn save(&self, value: Value) -> Result<Value> {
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
            Some(value) => value.as_str().ok_or(KEY_INVALID)?,
            None => "",
        };
        if !key.is_empty() && !valid_key(key) {
            return Err(KEY_INVALID);
        }
        let provider = fields
            .get("provider")
            .and_then(Value::as_str)
            .filter(|provider| *provider == "openai_chatgpt" || api_provider(provider))
            .ok_or(INVALID)?
            .to_owned();
        let file = self.file()?;
        let current = file.view();
        if current["revision"] != revision {
            return Err(FILE_CHANGED);
        }
        if !api_provider(&provider) && !key.is_empty() {
            return Err(KEY_INVALID);
        }
        let mut saved_key = None;
        if api_provider(&provider) {
            if fields.get("base_url").is_some_and(|value| value == "")
                && provider != "openai_compatible"
            {
                fields.remove("base_url");
            }
            let base = validate_base_url(&Value::Object(fields.clone()))
                .map_err(base_url_message)?
                .to_owned();
            fields.insert("base_url".into(), json!(base));
            let old = &current["settings"];
            if key.is_empty() {
                if old["provider"] == provider && endpoint(old) == Some(base.as_str()) {
                    if let Some(id) = old.get("credential_id") {
                        fields.insert("credential_id".into(), id.clone());
                    }
                }
            } else {
                let id = Uuid::new_v4().to_string();
                fields.insert("credential_id".into(), json!(id));
                saved_key = Some(SavedKey {
                    id,
                    provider,
                    base_url: base,
                    key: key.into(),
                });
            }
        }
        file.updated(revision, &fields).map_err(|_| INVALID)?;
        if let Some(key) = saved_key {
            let mut vault = self.vault()?;
            if vault.data.entries.len() >= MAX_KEYS {
                return Err(INVALID);
            }
            vault.data.entries.push(key);
            vault.save()?;
            if file.save(revision, &fields).is_err() {
                // SettingsFile only returns an error before replacing provider.json.
                vault.data.entries.pop();
                let _ = vault.save();
                return Err(WRITE_FAILED);
            }
        } else {
            file.save(revision, &fields).map_err(|_| WRITE_FAILED)?;
        }
        self.read()
    }

    pub fn authorization(&self, settings: &Settings) -> Result<Option<String>> {
        if settings.credential_id.is_empty() {
            return Ok(None);
        }
        let vault = self.vault()?;
        let key = vault
            .data
            .entries
            .into_iter()
            .find(|key| {
                key.matches(
                    &settings.provider,
                    &settings.base_url,
                    &settings.credential_id,
                )
            })
            .ok_or(KEY_UNAVAILABLE)?;
        Ok(Some(key.key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn save_distinguishes_base_url_validation_from_file_errors() {
        let directory = std::env::temp_dir().join(format!("wr-model-{}", Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let file = directory.join("provider.json");
        let original = br#"{"provider":"openai_chatgpt"}"#;
        fs::write(&file, original).unwrap();
        let settings = ModelSettings::new(directory.clone(), directory.clone(), file.clone());
        let mut request = json!({
            "revision": settings.read().unwrap()["revision"],
            "settings": {"provider": "openai_compatible", "model": "synthetic"},
            "api_key": "synthetic-api-key"
        });
        let revision = request["revision"].as_str().unwrap().to_owned();
        assert!(settings.configured_at_revision(&revision).is_ok());
        for (url, error) in [
            ("http://192.168.1.1/v1", "baseUrlHttpsRequired"),
            (
                "https://example.invalid/v1/chat/completions",
                "baseUrlEndpointPath",
            ),
            ("https://example.invalid/v1?test=1", "baseUrlExtraParts"),
        ] {
            request["settings"]["base_url"] = json!(url);
            assert_eq!(settings.save(request.clone()), Err(error));
        }
        assert_eq!(fs::read(&file).unwrap(), original);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);

        request["settings"]["base_url"] = json!("https://example.invalid/v1");
        request["api_key"] = json!("");
        // Allow reading and writing, but prevent Windows from replacing the open file.
        #[cfg(windows)]
        {
            let locked = fs::OpenOptions::new()
                .read(true)
                .share_mode(3)
                .open(&file)
                .unwrap();
            assert_eq!(settings.save(request.clone()), Err(WRITE_FAILED));
            drop(locked);
        }
        assert_eq!(fs::read(&file).unwrap(), original);

        fs::write(&file, br#"{"provider":"openai_chatgpt","model":"other"}"#).unwrap();
        assert_eq!(
            settings.configured_at_revision(&revision).err(),
            Some(FILE_CHANGED)
        );
        assert_eq!(settings.save(request), Err(FILE_CHANGED));
        fs::write(&file, b"invalid JSON").unwrap();
        assert_eq!(settings.read(), Err(READ_FAILED));
        for entry in fs::read_dir(&directory).unwrap() {
            fs::remove_file(entry.unwrap().path()).unwrap();
        }
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn a_saved_key_cannot_leak_to_another_provider_or_endpoint() {
        let directory = std::env::temp_dir().join(format!("wr-model-{}", Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let settings = ModelSettings::new(
            directory.clone(),
            directory.clone(),
            directory.join("provider.json"),
        );
        assert!(endpoint(
            &json!({"provider":"openai_api","base_url":"https://example.invalid/v1"})
        )
        .is_none());
        assert!(endpoint(
            &json!({"provider":"openai_compatible","base_url":"http://192.168.1.1/v1"})
        )
        .is_none());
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
            settings
                .authorization(&Settings::parse(&request).unwrap())
                .unwrap()
                .unwrap(),
            "synthetic-private-key"
        );
        let view = settings
            .public_view(json!({"revision":"0".repeat(64), "settings":request}))
            .unwrap();
        assert_eq!(view["has_api_key"], true);
        assert_eq!(view["default_chatgpt_model"], DEFAULT_CHATGPT_MODEL);
        assert!(!view.to_string().contains("synthetic-private-key"));
        request["base_url"] = json!("https://other.example.invalid/v1");
        assert!(settings
            .authorization(&Settings::parse(&request).unwrap())
            .is_err());
        #[cfg(windows)]
        std::fs::remove_file(directory.join("provider-keys.bin")).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}
