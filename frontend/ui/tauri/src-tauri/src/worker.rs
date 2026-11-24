use crate::{account::Account, desktop, model_settings::ModelSettings, review::valid_draft};
use serde_json::{json, Value};
use std::{
    env,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
    time::Duration,
};
use synomi_refinement::Client;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

const MAX_JSON: u64 = 2 * 1024 * 1024;
const CONNECTOR_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_CHECKPOINTS: usize = 32;

#[derive(Clone, Copy, Debug)]
pub enum Failure {
    Setup,
    Capture,
    Verify,
    Model,
    ApplyUnknown,
}

impl Failure {
    pub fn message_key(self) -> &'static str {
        match self {
            Self::Setup => "workerSetup",
            Self::Capture => "captureFailed",
            Self::Verify => "verifyFailed",
            Self::Model => "refinementFailed",
            Self::ApplyUnknown => "applyUnknown",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Setup => "Open Settings to configure the provider and credentials.",
            Self::Capture => "Could not read a supported, focused input. Focus the draft and try again.",
            Self::Verify => "The original input could not be verified. Review the current draft again.",
            Self::Model => "Could not refine the draft. Check the preview's API settings and connection.",
            Self::ApplyUnknown => "Could not confirm the update. Check the original input before continuing. Synumi did not send it.",
        }
    }
}

#[derive(Clone)]
pub struct Snapshot {
    raw: Value,
    pub text: String,
    pub copy_only: bool,
    pub hwnd: isize,
    pub bounds: Option<(f64, f64, f64)>,
}

pub struct Workers {
    root: PathBuf,
    client: Client,
    powershell: PathBuf,
    account: Account,
    model_settings: ModelSettings,
    settings_lock: tokio::sync::Mutex<()>,
    checkpoints: Mutex<Vec<Value>>,
}

impl Workers {
    pub fn new(directory: PathBuf, legacy: PathBuf) -> Result<Self, Failure> {
        let root = env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_owned))
            .filter(|root| has_workers(root))
            .or_else(|| env::current_dir().ok().filter(|root| has_workers(root)))
            .ok_or(Failure::Setup)?;
        let powershell = env::var_os("SystemRoot")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or(Failure::Setup)?
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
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
            root,
            client: Client::new().map_err(|_| Failure::Setup)?,
            powershell,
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
        let _guard = self
            .settings_lock
            .try_lock()
            .map_err(|_| "Another settings action is in progress.")?;
        match action {
            "model_get" => self.model_settings.read(),
            "model_save" => self.model_settings.save(value),
            _ => self.account.settings(action, value).await,
        }
    }

    pub async fn startup(&self, enabled: Option<bool>) -> Result<Value, &'static str> {
        let executable = env::current_exe().map_err(|_| "The app path is unavailable.")?;
        if !executable.parent().is_some_and(has_workers)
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

    async fn composer(&self, input: Value) -> Result<Value, ProcessError> {
        let mut command = Command::new(&self.powershell);
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(
                self.root
                    .join("frontend/platforms/windows/focused-input.ps1"),
            );
        json_process(command, input, CONNECTOR_TIMEOUT).await
    }

    pub async fn capture(&self, companion: Option<Value>) -> Result<Snapshot, Failure> {
        let checkpoints = self.checkpoints.lock().unwrap().clone();
        let result = self
            .composer(
                json!({"operation":"capture", "companion":companion, "checkpoints":checkpoints}),
            )
            .await
            .map_err(|_| Failure::Capture)?;
        if result["status"] != "ok" {
            return Err(Failure::Capture);
        }
        let raw = result["snapshot"].clone();
        if raw["process_id"].as_u64() == Some(std::process::id().into()) {
            return Err(Failure::Capture);
        }
        let text = raw["text"]
            .as_str()
            .filter(|text| valid_draft(text))
            .ok_or(Failure::Capture)?
            .to_owned();
        let hwnd = raw["window_handle"]
            .as_str()
            .and_then(|handle| handle.parse::<isize>().ok())
            .filter(|handle| *handle != 0)
            .ok_or(Failure::Capture)?;
        let bounds = &raw["bounds"];
        let (x, y, width) = (
            bounds["x"].as_f64(),
            bounds["y"].as_f64(),
            bounds["width"].as_f64(),
        );
        let bounds = match (x, y, width) {
            (Some(x), Some(y), Some(width))
                if x.is_finite() && y.is_finite() && width.is_finite() && width > 0.0 =>
            {
                Some((x, y, width))
            }
            _ => None,
        };
        Ok(Snapshot {
            copy_only: raw["writer"] == "preview",
            raw,
            text,
            hwnd,
            bounds,
        })
    }

    pub async fn verify(
        &self,
        snapshot: &Snapshot,
        companion: Option<Value>,
    ) -> Result<(), Failure> {
        let result = self
            .composer(json!({"operation":"verify", "snapshot":snapshot.raw, "companion":companion}))
            .await
            .map_err(|_| Failure::Verify)?;
        if result["status"] == "ok" && result["applied"] == false && result["submitted"] == false {
            Ok(())
        } else {
            Err(Failure::Verify)
        }
    }

    pub async fn apply(
        &self,
        snapshot: &Snapshot,
        text: &str,
        companion: Option<Value>,
    ) -> Result<(), Failure> {
        if snapshot.copy_only {
            return Err(Failure::Verify);
        }
        let result = self.composer(json!({"operation":"apply", "snapshot":snapshot.raw, "text":text, "companion":companion})).await
            .map_err(|_| Failure::ApplyUnknown)?;
        if result["status"] == "ok" && result["applied"] == true && result["submitted"] == false {
            let checkpoint = &result["checkpoint"];
            if let Some(key) = checkpoint["key"].as_str() {
                let mut checkpoints = self.checkpoints.lock().unwrap();
                checkpoints.retain(|entry| entry["key"].as_str() != Some(key));
                checkpoints.insert(0, checkpoint.clone());
                checkpoints.truncate(MAX_CHECKPOINTS);
            }
            Ok(())
        } else if result["status"] == "error"
            && result["error"] == "stale_draft"
            && result["submitted"] == false
        {
            Err(Failure::Verify)
        } else {
            Err(Failure::ApplyUnknown)
        }
    }

    pub async fn refine(&self, text: &str, options: Value) -> Result<String, Failure> {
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
            .refine(&settings, secret.as_deref(), text, &options)
            .await
            .map_err(|_| Failure::Model)?;
        if !valid_draft(&result) {
            return Err(Failure::Model);
        }
        Ok(result)
    }
}

pub fn has_workers(root: &Path) -> bool {
    root.join("frontend/platforms/windows/focused-input.ps1")
        .is_file()
}

enum ProcessError {
    Launch,
    Reply,
}

// Child output is bounded and stays private. Dropping the call kills its child.
async fn json_process(
    mut command: Command,
    input: Value,
    budget: Duration,
) -> Result<Value, ProcessError> {
    let bytes = serde_json::to_vec(&input).map_err(|_| ProcessError::Reply)?;
    if bytes.len() as u64 > MAX_JSON {
        return Err(ProcessError::Reply);
    }
    let mut child = command
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| ProcessError::Launch)?;
    let mut input = child.stdin.take().ok_or(ProcessError::Reply)?;
    let mut output = child
        .stdout
        .take()
        .ok_or(ProcessError::Reply)?
        .take(MAX_JSON + 1);
    let result = timeout(budget, async {
        let write = async move { input.write_all(&bytes).await };
        let read = async move {
            let mut bytes = Vec::new();
            output.read_to_end(&mut bytes).await?;
            if bytes.len() as u64 > MAX_JSON {
                return Err(std::io::Error::other("output limit exceeded"));
            }
            Ok(bytes)
        };
        tokio::try_join!(write, read, child.wait())
    })
    .await
    .map_err(|_| ProcessError::Reply)?
    .map_err(|_| ProcessError::Reply)?;
    let (_, output, exit) = result;
    let output = output.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&output);
    let value: Value = serde_json::from_slice(output).map_err(|_| ProcessError::Reply)?;
    if !value.is_object() || (!exit.success() && value["status"] != "error") {
        return Err(ProcessError::Reply);
    }
    Ok(value)
}
