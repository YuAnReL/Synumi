use crate::input::system;
use serde_json::{json, Value};
use std::{path::Path, process::Command};
use tauri::WebviewWindow;
use url::Url;

pub fn foreground() -> isize {
    system::foreground()
}

pub fn focus_epoch() -> u64 {
    system::activation_epoch()
}

pub fn review_focus(window: &WebviewWindow) -> Option<isize> {
    window
        .is_focused()
        .ok()?
        .then_some(std::process::id() as isize)
}

pub fn source_window_anchor(original: isize) -> Option<(f64, f64, f64)> {
    system::source_bounds(original)
}

pub fn show_unfocused(window: &WebviewWindow) {
    let copy = window.clone();
    let _ = window.run_on_main_thread(move || {
        if let Ok(native) = copy.ns_window() {
            unsafe { system::show_unfocused(native) };
        }
    });
}

pub fn open_browser(url: &Url) -> Result<(), &'static str> {
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !matches!(
            (url.host_str(), url.path()),
            (Some("auth.openai.com"), "/api/accounts/authorize") | (Some("chatgpt.com"), "/")
        )
    {
        return Err("Invalid ChatGPT browser destination.");
    }
    if Command::new("/usr/bin/open")
        .arg(url.as_str())
        .status()
        .is_ok_and(|status| status.success())
    {
        Ok(())
    } else {
        Err("Could not open the default browser for ChatGPT sign-in.")
    }
}

pub fn startup(_: &Path, requested: Option<bool>) -> Result<Value, &'static str> {
    match system::startup(requested) {
        0 => Ok(json!({"available":true,"enabled":false})),
        1 => Ok(json!({"available":true,"enabled":true})),
        2 => Ok(json!({"available":true,"enabled":false,"disabled_by_windows":true})),
        -2 if requested.is_none() => Ok(json!({"available":false,"enabled":false})),
        _ if requested.is_none() => Ok(json!({"available":false,"enabled":false})),
        _ => Err("Could not read or change login settings."),
    }
}
