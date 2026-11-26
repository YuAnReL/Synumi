#![cfg_attr(all(windows, not(debug_assertions), not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod account;
#[cfg(windows)]
mod account_http;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod credentials;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod draft_range;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod model_settings;
#[cfg(any(windows, test))]
mod review;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod worker;

fn main() {
    #[cfg(windows)]
    host::run();
    #[cfg(not(windows))]
    eprintln!("Synumi supports Windows.");
}
