use crate::{
    account::Account,
    desktop,
    draft_range::{self, Checkpoint},
    model_settings::ModelSettings,
    review::valid_draft,
};
use serde_json::{json, Value};
use std::{
    env,
    ops::Range,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use synumi_refinement::{api_provider, Client, Error as ProviderError};
use synumi_windows_input::{Capture, Connector, Error as InputError, Identity};

const MAX_CHECKPOINTS: usize = 32;
const CONNECTION_TEST_DRAFT: &str = "This is a connection test.";

fn connection_error(error: ProviderError) -> &'static str {
    match error {
        ProviderError::Authorization => "providerConnectionAuthorization",
        ProviderError::AccessDenied => "providerConnectionAccessDenied",
        ProviderError::BadRequest => "providerConnectionBadRequest",
        ProviderError::NotFound => "providerConnectionNotFound",
        ProviderError::RateLimited => "providerConnectionRateLimited",
        ProviderError::ServiceUnavailable => "providerConnectionUnavailable",
        ProviderError::Timeout => "providerConnectionTimeout",
        ProviderError::Output => "providerConnectionOutput",
        ProviderError::InvalidDraft | ProviderError::Request => "providerConnectionFailed",
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Failure {
    Setup,
    Capture,
    CaptureProtected,
    ClipboardUnavailable,
    ClipboardEmpty,
    ClipboardTooLarge,
    Verify,
    Model,
    ApplyUnknown,
}

impl Failure {
    pub fn message_key(self) -> &'static str {
        match self {
            Self::Setup => "workerSetup",
            Self::Capture | Self::CaptureProtected => "captureFailed",
            Self::ClipboardUnavailable => "clipboardUnavailable",
            Self::ClipboardEmpty => "clipboardEmpty",
            Self::ClipboardTooLarge => "clipboardTooLarge",
            Self::Verify => "verifyFailed",
            Self::Model => "refinementFailed",
            Self::ApplyUnknown => "applyUnknown",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Setup => "Open Settings to configure the provider and credentials.",
            Self::Capture | Self::CaptureProtected => "Could not read the input. Copy the draft and press the refinement shortcut again.",
            Self::ClipboardUnavailable => "Could not read the clipboard. Copy the draft and try again.",
            Self::ClipboardEmpty => "Copy some text, then choose Refine clipboard again.",
            Self::ClipboardTooLarge => "The clipboard text exceeds 128 KiB. Copy a shorter draft.",
            Self::Verify => "The original input could not be verified. Review the current draft again.",
            Self::Model => "Could not refine the draft. Check the preview's API settings and connection.",
            Self::ApplyUnknown => "Could not confirm the update. Check the original input before continuing. Synumi did not send it.",
        }
    }
}

#[derive(Clone)]
pub struct Snapshot {
    capture: Arc<Capture>,
    range: Range<usize>,
    pub text: String,
    pub copy_only: bool,
    pub hwnd: isize,
    pub bounds: Option<(f64, f64, f64)>,
}

pub struct Workers {
    connector: Connector,
    client: Client,
    account: Account,
    model_settings: ModelSettings,
    settings_lock: tokio::sync::Mutex<()>,
    checkpoints: Mutex<Vec<(Identity, Checkpoint)>>,
}

impl Workers {
    pub fn new(directory: PathBuf, legacy: PathBuf) -> Result<Self, Failure> {
        let settings = match env::var_os("WORD_REFINER_TAURI_SETTINGS") {
            Some(file) => {
                let file = PathBuf::from(file);
                if !file.is_absolute() || !file.is_file() {
                    return Err(Failure::Setup);
                }
                file
            }
            None => directory.join("provider.json"),
        };
        Ok(Self {
            connector: Connector::new().map_err(|_| Failure::Setup)?,
            client: Client::new().map_err(|_| Failure::Setup)?,
            account: Account::new(directory.clone(), legacy.clone()),
            model_settings: ModelSettings::new(directory, legacy, settings),
            settings_lock: tokio::sync::Mutex::new(()),
            checkpoints: Mutex::new(Vec::new()),
        })
    }

    pub async fn desktop_settings(
        &self,
        action: &str,
        value: Value,
    ) -> Result<Value, &'static str> {
        let guard = self
            .settings_lock
            .try_lock()
            .map_err(|_| "Another settings action is in progress.")?;
        match action {
            "model_get" => self.model_settings.read(),
            "model_save" => self.model_settings.save(value),
            "model_test" => {
                let revision = value.as_str().ok_or("providerConnectionChanged")?;
                let settings = self
                    .model_settings
                    .configured_at_revision(revision)
                    .map_err(|_| "providerConnectionChanged")?;
                if !api_provider(&settings.provider) {
                    return Err("providerConnectionFailed");
                }
                let secret = self
                    .model_settings
                    .authorization(&settings)
                    .map_err(|_| "providerConnectionAuthorization")?;
                drop(guard);
                let tested = self
                    .client
                    .refine(
                        &settings,
                        secret.as_deref(),
                        CONNECTION_TEST_DRAFT,
                        &Value::Null,
                    )
                    .await;
                self.model_settings
                    .configured_at_revision(revision)
                    .map_err(|_| "providerConnectionChanged")?;
                tested.map_err(connection_error)?;
                Ok(Value::Null)
            }
            _ => self.account.settings(action, value).await,
        }
    }

    pub async fn startup(&self, enabled: Option<bool>) -> Result<Value, &'static str> {
        let executable = env::current_exe().map_err(|_| "The app path is unavailable.")?;
        if cfg!(debug_assertions)
            || env::var_os("WORD_REFINER_TAURI_SETTINGS").is_some()
            || env::var_os("WORD_REFINER_TAURI_DATA").is_some()
        {
            return if enabled.is_none() {
                Ok(json!({"available":false,"enabled":false}))
            } else {
                Err("Startup needs a standalone build with permanent provider settings.")
            };
        }
        desktop::startup(&executable, enabled)
    }

    pub async fn capture(&self, original: isize) -> Result<Option<Snapshot>, Failure> {
        let capture = match self.connector.capture(original).await {
            Ok(capture) => capture,
            Err(InputError::Stale) => return Ok(None),
            Err(InputError::Protected) => return Err(Failure::CaptureProtected),
            Err(_) => return Err(Failure::Capture),
        };
        let range = {
            let checkpoints = self.checkpoints.lock().unwrap();
            let checkpoint = checkpoints
                .iter()
                .find(|(identity, _)| *identity == capture.identity)
                .map(|(_, checkpoint)| checkpoint);
            draft_range::select(&capture.text, capture.selection.as_ref(), checkpoint)
                .filter(|range| draft_range::preserves_literals(&capture.text, range))
        };
        let Some(range) = range else {
            return Ok(None);
        };
        let Some(text) = capture
            .text
            .get(range.clone())
            .filter(|text| valid_draft(text))
        else {
            return Ok(None);
        };
        Ok(Some(Snapshot {
            text: text.to_owned(),
            copy_only: capture.copy_only(),
            hwnd: capture.hwnd(),
            bounds: Some(capture.bounds),
            capture: Arc::new(capture),
            range,
        }))
    }

    pub async fn verify(
        &self,
        snapshot: &Snapshot,
        companion: Option<isize>,
    ) -> Result<(), Failure> {
        self.connector
            .verify(Arc::clone(&snapshot.capture), companion)
            .await
            .map_err(|_| Failure::Verify)
    }

    pub async fn apply(
        &self,
        snapshot: &Snapshot,
        text: &str,
        companion: Option<isize>,
    ) -> Result<(), Failure> {
        if snapshot.copy_only {
            return Err(Failure::Verify);
        }
        let applied = self
            .connector
            .apply(
                Arc::clone(&snapshot.capture),
                snapshot.range.clone(),
                text.to_owned(),
                companion,
            )
            .await
            .map_err(|error| match error {
                InputError::WriteUnknown => Failure::ApplyUnknown,
                _ => Failure::Verify,
            })?;
        if let Some(prefix) = applied.prefix {
            let identity = &snapshot.capture.identity;
            let mut checkpoints = self.checkpoints.lock().unwrap();
            checkpoints.retain(|(previous, _)| previous != identity);
            checkpoints.insert(
                0,
                (
                    identity.clone(),
                    Checkpoint::new(snapshot.range.start, &prefix),
                ),
            );
            checkpoints.truncate(MAX_CHECKPOINTS);
        }
        Ok(())
    }

    pub async fn refine(
        &self,
        text: &str,
        options: Value,
        on_preview: impl FnMut(String) + Send,
    ) -> Result<String, Failure> {
        let (settings, secret) = {
            let _guard = self.settings_lock.try_lock().map_err(|_| Failure::Setup)?;
            let settings = self
                .model_settings
                .configured()
                .map_err(|_| Failure::Setup)?;
            let secret = if settings.provider == "openai_chatgpt" {
                let authorization = self
                    .account
                    .authorization(&settings.model)
                    .await
                    .map_err(|_| Failure::Setup)?;
                Some(
                    authorization["access_token"]
                        .as_str()
                        .ok_or(Failure::Setup)?
                        .to_owned(),
                )
            } else {
                self.model_settings
                    .authorization(&settings)
                    .map_err(|_| Failure::Setup)?
            };
            (settings, secret)
        };
        let result = self
            .client
            .refine_streaming(&settings, secret.as_deref(), text, &options, on_preview)
            .await
            .map_err(|_| Failure::Model)?;
        if !valid_draft(&result) {
            return Err(Failure::Model);
        }
        Ok(result)
    }
}
