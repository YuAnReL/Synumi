use crate::worker::Workers;
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use synumi_refinement::normalize_custom_style;
use tauri::{AppHandle, Manager, Theme, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
use tokio::sync::Notify;

pub const WINDOW: &str = "settings";
#[cfg(windows)]
pub const DEFAULT_SHORTCUT: &str = "Ctrl+Alt+R";
#[cfg(target_os = "macos")]
pub const DEFAULT_SHORTCUT: &str = "Super+Alt+R";

pub struct Settings {
    file: PathBuf,
    preferences: Mutex<Preferences>,
    save: tokio::sync::Mutex<()>,
    login: Mutex<Option<Arc<Notify>>>,
}

struct Preferences {
    shortcut: String,
    registered: Option<Shortcut>,
    refinement: Value,
    ui_language: String,
    ui_theme: &'static str,
}

pub fn initialize(app: &AppHandle) -> io::Result<(Settings, PathBuf, PathBuf)> {
    let directory = match env::var_os("WORD_REFINER_TAURI_DATA").map(PathBuf::from) {
        Some(directory) if directory.is_absolute() => directory,
        Some(_) => return Err(io::Error::other("Settings directory must be absolute")),
        None => app.path().app_config_dir().map_err(io::Error::other)?,
    };
    let legacy = app
        .path()
        .config_dir()
        .map_err(io::Error::other)?
        .join("Word Refiner");
    fs::create_dir_all(&directory)?;
    let file = directory.join("preferences.json");
    let migrate = cfg!(windows) && env::var_os("WORD_REFINER_TAURI_DATA").is_none();
    let legacy_preferences = if migrate {
        read(&legacy.join("companion.json")).unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let current = read(&file);
    let existing = current.as_ref().unwrap_or(&legacy_preferences);
    let shortcut = shortcut(existing["shortcut"].as_str().unwrap_or(DEFAULT_SHORTCUT))
        .map(|(_, label)| label)
        .unwrap_or_else(|| DEFAULT_SHORTCUT.into());
    let refinement = refinement(&existing["refinement"]).unwrap_or_else(|_| {
        json!({
            "translate":false,"target_language":"en","style":"preserve"
        })
    });
    let ui_language = current
        .as_ref()
        .and_then(|value| ui_language(&value["ui_language"]))
        .unwrap_or("system")
        .to_owned();
    let ui_theme = current
        .as_ref()
        .and_then(|value| ui_theme(&value["ui_theme"]))
        .unwrap_or("system");

    if env::var_os("WORD_REFINER_TAURI_SETTINGS").is_none() {
        let provider = directory.join("provider.json");
        if !provider.exists() {
            let legacy_provider = legacy_preferences["settings"]
                .as_str()
                .map(PathBuf::from)
                .filter(|path| path.is_absolute() && path.is_file())
                .unwrap_or_else(|| legacy.join("provider.json"));
            if migrate {
                for filename in [
                    "provider-keys.bin",
                    "chatgpt-accounts.bin",
                    "chatgpt-host.json",
                ] {
                    if let Some(bytes) = bounded(&legacy.join(filename), 1024 * 1024) {
                        seed(&directory.join(filename), &bytes)?;
                    }
                }
            }
            if let Some(bytes) = migrate
                .then(|| bounded(&legacy_provider, 65536))
                .flatten()
            {
                seed(&provider, &bytes)?;
            } else {
                seed(&provider, br#"{"provider":"openai_chatgpt","model":"gpt-6-luna","model_reasoning_effort":"none","timeout_seconds":60}"#)?;
            }
        }
    }
    if !file.exists() {
        seed(
            &file,
            &encode(&shortcut, &refinement, &ui_language, ui_theme),
        )?;
    }
    Ok((
        Settings {
            file,
            preferences: Mutex::new(Preferences {
                shortcut,
                registered: None,
                refinement,
                ui_language,
                ui_theme,
            }),
            save: tokio::sync::Mutex::new(()),
            login: Mutex::new(None),
        },
        directory,
        legacy,
    ))
}

fn bounded(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn read(path: &Path) -> Option<Value> {
    serde_json::from_slice(&bounded(path, 65536)?).ok()
}

fn seed(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    replace(path, bytes)
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn encode(shortcut: &str, refinement: &Value, ui_language: &str, ui_theme: &str) -> Vec<u8> {
    json!({
        "shortcut": shortcut,
        "refinement": refinement,
        "ui_language": ui_language,
        "ui_theme": ui_theme,
    })
    .to_string()
    .into_bytes()
}

fn ui_language(value: &Value) -> Option<&str> {
    let language = value.as_str()?;
    matches!(language, "system" | "en" | "zh-CN" | "zh-TW").then_some(language)
}

fn ui_theme(value: &Value) -> Option<&'static str> {
    match value.as_str()? {
        "system" => Some("system"),
        "light" => Some("light"),
        "dark" => Some("dark"),
        _ => None,
    }
}

fn shortcut(value: &str) -> Option<(Shortcut, String)> {
    if value.len() > 100 || !value.is_ascii() {
        return None;
    }
    let label = value
        .trim()
        .replace("CommandOrControl", "Ctrl")
        .replace("Control", "Ctrl");
    let parsed = label.parse::<Shortcut>().ok()?;
    if parsed.mods.is_empty() {
        return None;
    }
    Some((parsed, label))
}

fn refinement(options: &Value) -> Result<Value, &'static str> {
    const INVALID: &str = "Invalid refinement preferences.";
    const INVALID_CUSTOM: &str = "Enter a custom style of 1–1,000 characters.";
    let translate = options["translate"].as_bool().ok_or(INVALID)?;
    let language = options["target_language"].as_str().ok_or(INVALID)?;
    let style = options["style"].as_str().ok_or(INVALID)?;
    if !matches!(
        language,
        "en" | "zh-CN" | "zh-TW" | "ja" | "ko" | "es" | "fr" | "de" | "pt" | "it" | "ru" | "ar"
    ) || !matches!(
        style,
        "preserve" | "concise" | "professional" | "friendly" | "workplace_friendly" | "technical" | "custom"
    ) {
        return Err(INVALID);
    }
    let custom_style = match options.get("custom_style") {
        Some(value) => value
            .as_str()
            .and_then(normalize_custom_style)
            .ok_or(INVALID_CUSTOM)?,
        None => "",
    };
    if style == "custom" && custom_style.is_empty() {
        return Err(INVALID_CUSTOM);
    }
    let mut options = json!({"translate":translate,"target_language":language,"style":style});
    if !custom_style.is_empty() {
        options["custom_style"] = json!(custom_style);
    }
    Ok(options)
}

impl Settings {
    fn welcome_marker(&self) -> PathBuf {
        self.file.with_file_name("welcome-shown")
    }

    pub fn needs_welcome(&self) -> bool {
        self.welcome_marker().try_exists().is_ok_and(|exists| !exists)
    }

    pub fn mark_welcome_shown(&self) {
        if let Err(error) = fs::File::create_new(self.welcome_marker()) {
            if error.kind() != io::ErrorKind::AlreadyExists {
                eprintln!("Could not save the Synumi welcome state: {}", error.kind());
            }
        }
    }

    pub fn register(&self, app: &AppHandle) -> bool {
        let (_, next) = self.labels();
        let Some((binding, _)) = shortcut(&next) else {
            return false;
        };
        if app.global_shortcut().register(binding).is_err() {
            return false;
        }
        self.preferences.lock().unwrap().registered = Some(binding);
        true
    }

    pub fn active(&self, id: u32) -> bool {
        self.preferences
            .lock()
            .unwrap()
            .registered
            .is_some_and(|registered| registered.id() == id)
    }

    pub fn labels(&self) -> (bool, String) {
        let preferences = self.preferences.lock().unwrap();
        (
            preferences.registered.is_some(),
            preferences.shortcut.clone(),
        )
    }

    pub fn options(&self) -> Value {
        self.preferences.lock().unwrap().refinement.clone()
    }

    pub fn ui_language(&self) -> String {
        self.preferences.lock().unwrap().ui_language.clone()
    }

    pub fn window_theme(&self) -> Option<Theme> {
        match self.preferences.lock().unwrap().ui_theme {
            "light" => Some(Theme::Light),
            "dark" => Some(Theme::Dark),
            _ => None,
        }
    }

    fn state(&self) -> Value {
        let preferences = self.preferences.lock().unwrap();
        json!({
            "shortcut": preferences.shortcut,
            "registered": preferences.registered.is_some(),
            "refinement": preferences.refinement,
            "ui_language": preferences.ui_language,
            "ui_theme": preferences.ui_theme,
            "platform": std::env::consts::OS,
        })
    }

    async fn change_language(&self, value: Value) -> Result<Value, &'static str> {
        let language = ui_language(&value).ok_or("Invalid interface language.")?;
        let _guard = self.save.lock().await;
        let mut preferences = self.preferences.lock().unwrap();
        let bytes = encode(
            &preferences.shortcut,
            &preferences.refinement,
            language,
            preferences.ui_theme,
        );
        replace(&self.file, &bytes).map_err(|_| "Could not save your preferences.")?;
        preferences.ui_language = language.to_owned();
        Ok(json!(language))
    }

    fn persist_theme(&self, value: &Value) -> Result<&'static str, &'static str> {
        let theme = ui_theme(value).ok_or("Invalid interface theme.")?;
        let mut preferences = self.preferences.lock().unwrap();
        let bytes = encode(
            &preferences.shortcut,
            &preferences.refinement,
            &preferences.ui_language,
            theme,
        );
        replace(&self.file, &bytes).map_err(|_| "Could not save your preferences.")?;
        preferences.ui_theme = theme;
        Ok(theme)
    }

    async fn change(&self, app: &AppHandle, value: Value) -> Result<Value, &'static str> {
        let _guard = self.save.lock().await;
        let (binding, label) = value["shortcut"]
            .as_str()
            .and_then(shortcut)
            .ok_or("Enter a valid shortcut with a modifier, for example Ctrl+Alt+R.")?;
        let options = refinement(&value["refinement"])?;
        let (old, language, theme) = {
            let preferences = self.preferences.lock().unwrap();
            (
                preferences.registered,
                preferences.ui_language.clone(),
                preferences.ui_theme,
            )
        };
        let new_binding = old != Some(binding);
        if new_binding {
            app.global_shortcut()
                .register(binding)
                .map_err(|_| "This shortcut is unavailable. Choose another combination.")?;
        }
        if replace(&self.file, &encode(&label, &options, &language, theme)).is_err() {
            if new_binding {
                let _ = app.global_shortcut().unregister(binding);
            }
            return Err("Could not save your preferences.");
        }
        *self.preferences.lock().unwrap() = Preferences {
            shortcut: label,
            registered: Some(binding),
            refinement: options,
            ui_language: language,
            ui_theme: theme,
        };
        if new_binding {
            if let Some(old) = old {
                let _ = app.global_shortcut().unregister(old);
            }
        }
        Ok(self.state())
    }

    pub fn cancel_login(&self) {
        if let Some(login) = self.login.lock().unwrap().as_ref() {
            login.notify_one();
        }
    }

    pub async fn invoke(
        &self,
        app: &AppHandle,
        workers: Result<&Workers, &'static str>,
        action: &str,
        value: Value,
        window: &WebviewWindow,
    ) -> Result<Value, &'static str> {
        if window.label() != WINDOW {
            return Err("Settings window required.");
        }
        match action {
            "general_get" => Ok(self.state()),
            "general_save" => self.change(app, value).await,
            "language_set" => {
                let result = self.change_language(value).await?;
                #[cfg(target_os = "macos")]
                app.state::<crate::desktop::TrayMenu>().set_language(&self.ui_language());
                Ok(result)
            }
            "theme_set" => {
                let _guard = self.save.lock().await;
                let theme = self.persist_theme(&value)?;
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    let theme = handle.state::<Settings>().window_theme();
                    for window in handle.webview_windows().values() {
                        let _ = window.set_theme(theme);
                    }
                });
                Ok(json!(theme))
            }
            "startup_get" => workers?.startup(None).await,
            #[cfg(target_os = "macos")]
            "accessibility_get" => Ok(json!({
                "trusted": crate::input::system::accessibility_trusted()
            })),
            #[cfg(target_os = "macos")]
            "accessibility_open" => crate::input::system::open_accessibility_settings()
                .then_some(Value::Null)
                .ok_or("Could not open Accessibility settings."),
            #[cfg(target_os = "macos")]
            "startup_open" => {
                crate::input::system::open_login_items();
                Ok(Value::Null)
            }
            "startup_set" => {
                let _guard = self.save.lock().await;
                workers?
                    .startup(Some(value.as_bool().ok_or("Invalid startup setting.")?))
                    .await
            }
            "account_cancel" => {
                self.cancel_login();
                Ok(Value::Null)
            }
            "account_signin" => {
                let login = Arc::new(Notify::new());
                let workers = workers?;
                if !window.is_visible().unwrap_or(false) {
                    return Err("Open Settings to sign in.");
                }
                {
                    let mut current = self.login.lock().unwrap();
                    if current.is_some() {
                        return Err("Sign-in is already in progress.");
                    }
                    *current = Some(login.clone());
                }
                if !window.is_visible().unwrap_or(false) {
                    login.notify_one();
                }
                let result = tokio::select! {
                    biased;
                    _ = login.notified() => Err("Sign-in cancelled."),
                    reply = workers.desktop_settings(action, value) => reply,
                };
                self.login.lock().unwrap().take();
                result
            }
            "model_get" | "model_save" | "model_test" | "account_status" | "account_models" | "account_select"
            | "account_signout" | "account_usage" => workers?.desktop_settings(action, value).await,
            _ => Err("Invalid Settings action."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workplace_friendly_is_accepted_in_refinement_preferences() {
        let options = json!({"translate":true,"target_language":"ja","style":"workplace_friendly"});
        let saved: Value =
            serde_json::from_slice(&encode(DEFAULT_SHORTCUT, &options, "en", "system")).unwrap();
        assert_eq!(refinement(&saved["refinement"]), Ok(options));
    }

    #[test]
    fn custom_style_preferences_round_trip_when_active_or_inactive() {
        let mut options = json!({
            "translate":true,"target_language":"ja","style":"custom",
            "custom_style":"  Use short sentences.\nKeep the wording direct.\n"
        });
        let normalized = refinement(&options).unwrap();
        assert_eq!(normalized["custom_style"], "Use short sentences.\nKeep the wording direct.");
        options = normalized;
        for style in ["custom", "friendly"] {
            options["style"] = json!(style);
            let saved: Value =
                serde_json::from_slice(&encode(DEFAULT_SHORTCUT, &options, "en", "system")).unwrap();
            assert_eq!(refinement(&saved["refinement"]), Ok(options.clone()));
        }
        options["style"] = json!("custom");
        options["custom_style"] = json!(" \n ");
        assert_eq!(refinement(&options), Err("Enter a custom style of 1–1,000 characters."));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn theme_and_language_saves_preserve_other_preferences() {
        let file = env::temp_dir().join(format!("synumi-theme-{}.json", uuid::Uuid::new_v4()));
        let refinement = json!({"translate":true,"target_language":"ja","style":"concise"});
        let settings = Settings {
            file: file.clone(),
            preferences: Mutex::new(Preferences {
                shortcut: "Ctrl+Alt+F8".into(),
                registered: None,
                refinement: refinement.clone(),
                ui_language: "zh-TW".into(),
                ui_theme: "system",
            }),
            save: tokio::sync::Mutex::new(()),
            login: Mutex::new(None),
        };
        assert_eq!(settings.window_theme(), None);
        assert_eq!(settings.persist_theme(&json!("dark")), Ok("dark"));
        assert_eq!(settings.window_theme(), Some(Theme::Dark));
        assert_eq!(
            settings.change_language(json!("zh-CN")).await,
            Ok(json!("zh-CN"))
        );
        assert_eq!(
            settings.persist_theme(&json!("unknown")),
            Err("Invalid interface theme.")
        );
        let saved = read(&file).unwrap();
        fs::remove_file(&file).unwrap();
        assert_eq!(
            saved,
            json!({
                "shortcut": "Ctrl+Alt+F8",
                "refinement": refinement,
                "ui_language": "zh-CN",
                "ui_theme": "dark",
            })
        );
        assert_eq!(settings.state()["ui_theme"], "dark");
    }
}
