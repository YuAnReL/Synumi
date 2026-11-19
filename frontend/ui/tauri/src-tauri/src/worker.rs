use crate::review::valid_draft;
use serde_json::{json, Value};
use std::{env, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

const MAX_JSON: u64 = 2 * 1024 * 1024;
const CONNECTOR_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug)]
pub enum Failure {
    Setup,
    Capture,
    Verify,
    Model,
    ApplyUnknown,
}

impl Failure {
    pub fn message(self) -> &'static str {
        match self {
            Self::Setup => "Set up the preview with a native Python and an API provider settings file before using the shortcut.",
            Self::Capture => "Could not read a supported, focused input. Focus the draft and try again.",
            Self::Verify => "The original input could not be verified. Review the current draft again.",
            Self::Model => "Could not refine the draft. Check the preview's API settings and connection.",
            Self::ApplyUnknown => "Could not confirm the update. Check the original input before continuing. Word Refiner did not send it.",
        }
    }
}

#[derive(Clone)]
pub struct Snapshot {
    raw: Value,
    pub text: String,
    pub hwnd: isize,
    pub bounds: Option<(f64, f64, f64)>,
}

pub struct Workers {
    root: PathBuf,
    python: PathBuf,
    settings: PathBuf,
    powershell: PathBuf,
}

impl Workers {
    pub fn from_env() -> Result<Self, Failure> {
        let absolute_file = |key| {
            env::var_os(key)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute() && path.is_file())
                .ok_or(Failure::Setup)
        };
        let root = env::current_dir().map_err(|_| Failure::Setup)?;
        if !root.join("backend/api/refine_draft.py").is_file()
            || !root
                .join("frontend/platforms/windows/focused-input.ps1")
                .is_file()
        {
            return Err(Failure::Setup);
        }
        let powershell = env::var_os("SystemRoot")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or(Failure::Setup)?
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        Ok(Self {
            root,
            python: absolute_file("WORD_REFINER_TAURI_PYTHON")?,
            settings: absolute_file("WORD_REFINER_TAURI_SETTINGS")?,
            powershell,
        })
    }

    async fn composer(&self, input: Value) -> Result<Value, ()> {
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
        let result = self
            .composer(json!({"operation":"capture", "companion":companion}))
            .await
            .map_err(|()| Failure::Capture)?;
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
            .map_err(|()| Failure::Verify)?;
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
        let result = self.composer(json!({"operation":"apply", "snapshot":snapshot.raw, "text":text, "companion":companion})).await
            .map_err(|()| Failure::ApplyUnknown)?;
        if result["status"] == "ok" && result["applied"] == true && result["submitted"] == false {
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

    fn python(&self) -> Command {
        let mut command = Command::new(&self.python);
        command
            .current_dir(&self.root)
            .args(["-m", "backend.api.refine_draft", "--settings"])
            .arg(&self.settings);
        command
    }

    pub async fn refine(&self, text: &str) -> Result<String, Failure> {
        let mut check = self.python();
        check.arg("--check");
        let setup = json_process(check, json!({}), CONNECTOR_TIMEOUT)
            .await
            .map_err(|()| Failure::Setup)?;
        if setup["status"] != "ready"
            || !matches!(
                setup["provider"].as_str(),
                Some("openai_api" | "openrouter" | "openai_compatible" | "anthropic")
            )
            || setup["credential_id"] != ""
        {
            return Err(Failure::Setup);
        }
        let reply = json_process(
            self.python(),
            json!({"text":text}),
            Duration::from_secs(125),
        )
        .await
        .map_err(|()| Failure::Model)?;
        let result = &reply["refinement"];
        if result["status"] != "success" || result["original_text"] != text {
            return Err(Failure::Model);
        }
        result["refined_text"]
            .as_str()
            .filter(|text| valid_draft(text))
            .map(str::to_owned)
            .ok_or(Failure::Model)
    }
}

// Child output is bounded and stays private. Dropping the call kills its child.
async fn json_process(mut command: Command, input: Value, budget: Duration) -> Result<Value, ()> {
    let bytes = serde_json::to_vec(&input).map_err(|_| ())?;
    if bytes.len() as u64 > MAX_JSON {
        return Err(());
    }
    let mut child = command
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| ())?;
    let mut input = child.stdin.take().ok_or(())?;
    let mut output = child.stdout.take().ok_or(())?.take(MAX_JSON + 1);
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
    .map_err(|_| ())?
    .map_err(|_| ())?;
    let (_, output, exit) = result;
    let output = output.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&output);
    let value: Value = serde_json::from_slice(output).map_err(|_| ())?;
    if !value.is_object() || (!exit.success() && value["status"] != "error") {
        return Err(());
    }
    Ok(value)
}
