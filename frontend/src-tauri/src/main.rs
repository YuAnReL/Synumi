#![cfg_attr(all(windows, not(debug_assertions), not(test)), windows_subsystem = "windows")]

#[cfg(any(windows, target_os = "macos"))]
mod account;
#[cfg(any(windows, target_os = "macos"))]
#[cfg_attr(target_os = "macos", path = "macos/account_http.rs")]
mod account_http;
#[cfg(any(windows, target_os = "macos"))]
#[cfg_attr(target_os = "macos", path = "macos/credentials.rs")]
mod credentials;
#[cfg(any(windows, target_os = "macos"))]
#[cfg_attr(target_os = "macos", path = "macos/desktop.rs")]
mod desktop;
#[cfg(any(windows, target_os = "macos"))]
mod failure;
#[cfg(any(windows, target_os = "macos"))]
mod host;
#[cfg(any(windows, target_os = "macos"))]
mod input;
#[cfg(any(windows, target_os = "macos"))]
mod model_settings;
#[cfg(any(windows, target_os = "macos"))]
mod module_host;
#[cfg(any(windows, target_os = "macos"))]
mod output;
#[cfg(any(windows, target_os = "macos", test))]
mod review;
#[cfg(any(windows, target_os = "macos"))]
mod settings;
#[cfg(any(windows, target_os = "macos"))]
mod workflows;
#[cfg(target_os = "macos")]
use synumi_macos_input as platform_input;
#[cfg(windows)]
use synumi_windows_input as platform_input;

fn main() {
    #[cfg(any(windows, target_os = "macos"))]
    host::run();
    #[cfg(not(any(windows, target_os = "macos")))]
    eprintln!("Synumi supports Windows and macOS.");
}
