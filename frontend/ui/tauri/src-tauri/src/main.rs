#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod host;
#[cfg(any(windows, test))]
mod review;
#[cfg(windows)]
mod worker;

fn main() {
    #[cfg(windows)]
    host::run();
    #[cfg(not(windows))]
    eprintln!("The Word Refiner Tauri preview supports Windows.");
}
