# Retire the Electron frontend

The Windows desktop companion now builds from `frontend/ui/tauri/`. Its Review card, shortcut help, tray menu, styles, optical map, and tray icon live with the Tauri source. Staging copies those files directly into the WebView2 bundle. The Rust host uses the same local tray icon as the staging script.

The cleanup removes the Electron host, preload scripts, dependencies, packaging, tests, and its unused Node wrappers for worker and connector processes. The desktop settings panels, interactive ChatGPT sign-in, OS-backed key storage, customizable shortcut, WSL launcher, and Windows startup registration belonged to that host. The current companion uses **Ctrl+Alt+R**, a native Python executable, an API settings file, and a provider key supplied through the environment. Installed copies, existing settings files, and stored messages stay on disk. Configure Tauri separately using its setup guide.

The native Windows connector, shared Python refinement, legacy hooks, and authenticated review service are retained. Review still applies an explicit decision to the verified input and leaves the draft unsent. Previously dated design and implementation notes document their original versions.

Validation passed the locked Windows MSVC Cargo check, three Rust review-gate tests, the renderer bridge test, 95 Python tests, and 16 legacy review-service tests. Windows WebView2 loaded the staged Review, shortcut help, and tray with synthetic input and verified their actions. The checks used a compile check and standalone WebView2 test window. A linked Tauri executable and live editor writeback were outside this validation.
