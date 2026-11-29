# Synumi for macOS

Synumi runs in the menu bar on Apple Silicon Macs with macOS 13 or later. Click or right-click its icon to open the macOS menu for **Settings**, **How to refine**, and **Quit**.

The [local macOS deployment record](../../../docs/2026-11-29-macos-deployment.md) lists the current test package and the signing, installation, and rollback steps.

1. Choose a provider in **Settings → Model provider**. Connect a ChatGPT account and allow plan usage to choose one of that account's available models. If the list fails to load, save the default and choose another model later. For API providers, enter the model ID and configure the key. Saved API keys and account tokens use the macOS Keychain.
2. Press **⌘⌥R** in a supported input. With a selection, Synumi refines the selection. Otherwise it uses the current paragraph or a verified position from the last successful Apply. To enable focused input, open **Settings → General → Accessibility** and grant Synumi access under **System Settings → Privacy & Security → Accessibility**.
3. When a field is unreadable, copy the draft with **⌘C** and press **⌘⌥R** within 15 seconds. The first programmatic read may prompt for permission to access the system clipboard. The shortcut accepts a clipboard change observed since this launch. A readable empty field takes precedence over the clipboard.

The suggestion streams into the popup while the source app keeps focus. The complete suggestion can be edited after validation. Press **Shift+Enter** for a newline, **Enter** or **Apply refinement** to confirm, or **Esc** to cancel. For a clipboard draft or a field that only supports safe reads, **Enter** copies the suggestion and closes the popup. Use **⌘V** to paste in the original app.

Direct Apply uses the system's selected-text interface for verified native text fields. Web content with readable text uses **Copy suggestion**. Coverage depends on what the focused control exposes to macOS. Switch to the copy workflow when Synomi cannot read the field. Password fields are skipped. Synomi leaves sending to the original application.

The interface language, appearance, and shortcut can be changed in **General**. Use **Start Synomi when I sign in** from an installed app to register a macOS login item. Preferences default to `~/Library/Application Support/com.wordrefiner.synumi` through Tauri's app configuration directory. Configurations on the same Mac keep separate Keychain entries. Set `WORD_REFINER_TAURI_DATA` to an absolute scratch directory to isolate a test app launch.

The Accessibility row has separate **Open System Settings** and **Check again** actions and refreshes while Settings is open. Add the current Synumi from **Applications** if it is missing from the system list. If the system switch is on and Synumi still needs permission after an ad hoc update, remove the old entry and add the current app.

If login startup is waiting for approval, choose **Open Login Items**, allow Synumi, then return to Settings to check the updated status.

## Build and package

Run on an Apple Silicon Mac with the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/#macos). From the repository root:

```sh
MACOSX_DEPLOYMENT_TARGET=13.0 cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
bash frontend/ui/tauri/package-macos.sh frontend/ui/tauri/src-tauri/target/release/word-refiner-tauri dist/synumi-macos-arm64
```

The script produces an ad hoc signed `Synumi.app` and `Synumi.dmg` for local validation. For a public direct download, sign the distributable with Developer ID and complete Apple notarization. Tauri's [macOS signing guide](https://v2.tauri.app/distribute/sign/macos/) describes the distribution build.

macOS can require a new permission grant after installing another ad hoc build. To sign with a certificate available in the current login session, set `SYNOMI_MACOS_SIGN_IDENTITY` to its name or fingerprint.

## Verify without a live model

From an installed app, choose **How to refine** in the menu bar and check that the guide shows the cursor, selection, and clipboard workflows. With the guide open, choose **Settings** from the same menu and check that Settings comes to the front and displays the **Accessibility** row in **General**.

Run `node frontend/ui/tauri/test/mock-provider.cjs` and configure an isolated profile with its printed provider settings and the synthetic key `synthetic-preview-key` in `WORD_REFINER_API_KEY`. Open the packaged app using `open -n -a` with `--env` to set `WORD_REFINER_TAURI_DATA` and `WORD_REFINER_TAURI_SETTINGS` to absolute paths for the launched app, or launch its executable directly for a local debug check.

Use a synthetic draft such as `I has a question.` in a native text field. Confirm that the streaming preview leaves focus in the source app, **Enter** applies `I have a question.`, **⌘Z** restores the original, and switching apps closes the review. Repeat with copied text in an unsupported field. The clipboard review should offer **Copy suggestion** and close after copying. Test again after 15 seconds, and with a copied suggestion, to check that neither starts another review.

Run `cargo test --locked --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml`, `cargo test --manifest-path frontend/platforms/macos/Cargo.toml`, and `node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs` from the root.
