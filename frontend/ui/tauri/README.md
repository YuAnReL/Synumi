# Word Refiner Tauri preview

The preview uses the shared review interface, Windows focused-input connector, and Python provider worker. Right-click its tray icon to open the glass menu with **How to refine** and **Quit**. **Ctrl+Alt+R** captures a draft and opens a single review box. Edit the suggestion and click the kite button on the right (**Apply refinement**) or press **Ctrl+Enter** to apply it. Apply checks the same input again, writes the approved text, and leaves it unsent. Press **Esc** with the review focused or switch to another app to cancel the review.

The preview reads an explicitly selected API configuration from disk and the provider key from the environment. It uses a separate app identifier and keeps the existing Electron account and API key stores out of its configuration. The Electron app currently provides ChatGPT sign-in, saved API keys, Settings, customizable shortcuts, startup registration, WSL backend configuration, and the portable distribution.

Use Windows with [the Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/#windows), Node.js 22.12+ for staging the web files, and a native Python 3.10+. Start from the repository root:

```powershell
node frontend/ui/tauri/stage-ui.cjs
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

For a test without a live model, run `node frontend/ui/tauri/test/mock-provider.cjs` in a separate terminal and save the printed JSON to a local settings file, for example `data/tauri-preview-settings.json`. Keep that terminal open. In the terminal at the repository root:

```powershell
$env:WORD_REFINER_TAURI_PYTHON = 'C:\path\to\python.exe'
$env:WORD_REFINER_TAURI_SETTINGS = (Resolve-Path data/tauri-preview-settings.json).Path
$env:WORD_REFINER_API_KEY = 'synthetic-preview-key'
& frontend/ui/tauri/src-tauri/target/release/word-refiner-tauri.exe
```

Quit the Electron app from its tray menu before starting the preview so the two apps do not compete for the hotkey. Type `I has a question.` in a supported text input, press **Ctrl+Alt+R**, and verify that Apply writes `I have a question.` back into that input. Repeat with Esc, an edited suggestion, and a switched window. The preview can be closed from its tray menu.

Use `node --test frontend/ui/tauri/test/*.test.cjs` to test the renderer IPC bridge. The Rust review gate can also be tested without the Tauri dependencies by compiling `src/review.rs` with `rustc --edition 2021 --test`. The repository checkout supplies the worker files at runtime. This target builds a preview executable for testing from the repository root.
