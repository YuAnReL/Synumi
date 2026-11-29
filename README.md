# Synumi

[简体中文](README.zh-CN.md) · [繁體中文](README.zh-TW.md)

**Write clearer English prompts for coding assistants.**

Synumi is a desktop companion that polishes English prompts as you write. Press a shortcut to see a suggestion beside the original input, edit it if needed, and apply it. Send the draft from the original app when you're ready.

Synumi improves grammar and wording while preserving your meaning, tone and requirements. It keeps the code, paths, links and Markdown in your draft.

## Example

**Original**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**Refined**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

## Quick start

The steps below cover Windows x64. On Apple Silicon Macs, use the Synomi menu bar icon and the default **⌘⌥R** shortcut. [macOS build and user guide](frontend/ui/tauri/README.macos.md)

1. **Launch Synumi.** Extract the whole Windows x64 portable ZIP and run `word-refiner-tauri.exe`. The shortcut guide opens on first launch and covers the cursor, selection and clipboard. Select **How to refine** in the tray to reopen it.
2. **Configure a model.** Right-click the Synumi icon in the Windows tray and open **Settings → Model provider**. For ChatGPT, connect your account and allow plan usage, then choose and save a model. If the list fails to load, save the default and choose another model later. For an API provider, configure the key and model, then click **Save and test connection**.
3. **Refine a draft.** Leave the cursor in the input and press the default `Ctrl+Alt+R` shortcut. The suggestion appears in the popup as the model generates it. After the complete suggestion passes validation, edit it if needed, use `Shift+Enter` for a line break, and press `Enter` or click **Apply refinement** to write it back. Press `Esc` to keep the original.

Switching apps cancels the current refinement. After editing the original draft, use the shortcut again for a fresh suggestion. Customize the shortcut or enable Windows sign-in startup in **Settings → General**.

Drag the grip at the top center to move the popup. The popup grows or shrinks to fit the suggested text as you edit. It scrolls when the text exceeds the display's available height.

When the input exposes the caret and selection, the shortcut refines selected text first. With no selection, it refines from the last successful Apply in that input to the caret. Press the shortcut again at that same position to refine the previously applied range. It uses the current paragraph on first use or when it can no longer verify that position. Positions last for the current Synumi session. In editors that only expose a readable selection, copy the suggestion and paste it manually.

## Interface language and theme

Synumi follows the system language by default, with English as the fallback. Choose a language in **Settings → General → Interface language** to save and apply it immediately. The draft language is a separate setting.

Choose **Follow system**, **Light**, or **Dark** in **Settings → General → Interface theme**. The choice saves immediately and applies to Settings, Review, the shortcut guide, and the tray menu. Synumi follows the Windows app appearance by default.

## Supported inputs and privacy

Synumi works with Windows inputs that expose verifiable plain-text reads and writes. This includes editable web autocomplete fields such as Google Search, native text fields, and compatible Codex drafts in VS Code.

In Windows Terminal, drag to select the text and use the same shortcut. Multiline selections have their trailing spaces trimmed while preserving line breaks and indentation. When the suggestion is ready, press `Enter` or select **Copy suggestion**. The popup closes after copying so you can paste the result manually.

The shortcut reads the focused input first. If the input cannot be read, the shortcut checks for clipboard text copied in the 15 seconds before the keypress. It starts refining that text immediately when available, or prompts you to copy text and try again.

You can edit the clipboard suggestion, press `Enter` or choose **Copy suggestion**, and paste it into the original app.

The text selected for refinement is sent to your configured model provider. Compatible plain-text fields that only expose their full value still use whole-field refinement. Edits you make in the suggestion popup stay on your computer.

## Build from source

On Windows with the Tauri prerequisites installed, run this command from the repository root.

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

The portable executable includes the refinement engine and the Windows input connector. It uses the system WebView2 Runtime. Right-click the Synumi tray icon and choose **Settings**. [Windows build and test guide](frontend/ui/tauri/README.md)

## Architecture

| Location | Responsibility |
| --- | --- |
| `frontend/ui/tauri/` | Windows and macOS menus, shortcuts, interface, and explicit Apply flow. |
| `frontend/platforms/windows/` | Capture, verification and writeback for supported focused Windows inputs. |
| `frontend/platforms/macos/` | Capture, verification and writeback for supported macOS inputs, plus pasteboard and Keychain integration. |
| `backend/src/` | Draft refinement, protected-content validation, model settings and requests. |

Tauri handles refinement in the main executable. Each model request contains the current draft and editing instructions. The app verifies code, inline literals, URLs, paths and Markdown structure before accepting a suggestion. The model preserves the draft's meaning, constraints and certainty.

## Migrating from older versions

The Codex submission hook, app-server adapter and standalone review service have been retired. If you registered a hook manually or pointed Codex to the adapter, remove the old hook registration or restore the native Codex executable path, then use the desktop shortcut. Existing history databases stay on disk.

## Validation

Run from the repository root.

```sh
cargo test --locked --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

Tests use synthetic drafts, fake providers, temporary settings and loopback services. The Windows guide describes validation with a local test provider and a supported input.

The current popup follows the layout of the [split Review design](prototypes/review-card/split-review.html).
