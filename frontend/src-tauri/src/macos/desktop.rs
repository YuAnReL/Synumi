use crate::platform_input::system;
use serde_json::{json, Value};
use std::{path::Path, process::Command};
use tauri::{
    menu::{Menu, MenuItem},
    AppHandle, WebviewWindow, Wry,
};
use url::Url;

pub struct TrayMenu {
    pub menu: Menu<Wry>,
    items: [MenuItem<Wry>; 3],
}

impl TrayMenu {
    pub fn new(app: &AppHandle, language: &str) -> tauri::Result<Self> {
        let titles = Self::titles(language);
        let items = [
            MenuItem::with_id(app, "synumi-tray-settings", titles[0], true, None::<&str>)?,
            MenuItem::with_id(app, "synumi-tray-help", titles[1], true, None::<&str>)?,
            MenuItem::with_id(app, "synumi-tray-quit", titles[2], true, None::<&str>)?,
        ];
        let menu = Menu::with_items(app, &[&items[0], &items[1], &items[2]])?;
        Ok(Self { menu, items })
    }

    pub fn set_language(&self, language: &str) {
        for (item, title) in self.items.iter().zip(Self::titles(language)) {
            let _ = item.set_text(title);
        }
    }

    fn titles(language: &str) -> [&'static str; 3] {
        let language = if language == "system" {
            system::menu_language()
        } else {
            language
        };
        match language {
            "zh-CN" => ["Dashboard…", "如何润色", "退出"],
            "zh-TW" => ["Dashboard…", "如何潤飾", "結束"],
            _ => ["Dashboard…", "How to refine", "Quit"],
        }
    }
}

pub fn foreground() -> isize {
    system::foreground()
}

pub fn activate_source(original: isize) {
    system::activate_source(original);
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
        status @ 0..=2 => Ok(json!({
            "available": true,
            "enabled": status == 1,
            "requires_approval": status == 2,
        })),
        -2 if requested.is_none() => Ok(json!({"available":false,"enabled":false})),
        _ if requested.is_none() => Ok(json!({"available":false,"enabled":false})),
        _ => Err("Could not read or change login settings."),
    }
}
