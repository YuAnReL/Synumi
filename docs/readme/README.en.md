# Synomi

**English** · [简体中文](../../README.md) · [繁體中文](README.zh-TW.md)

**Write clearer English prompts for coding assistants.**

Synumi is a Windows desktop companion that polishes English prompts as you write. Press a shortcut to see a suggestion beside the original input, edit it if needed, and apply it. Send the draft from the original app when you're ready.

Synumi improves grammar and wording while preserving your meaning, tone and requirements. It keeps the code, paths, links and Markdown in your draft.

## Example

**Original**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**Refined**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

## Quick start

1. **Launch Synumi.** Extract the whole Windows x64 portable ZIP and run `word-refiner-tauri.exe`. The shortcut guide opens on first launch. Select **How to refine** in the tray to reopen it.
2. **Configure a model.** Right-click the Synumi icon in the Windows tray and open **Settings → Model provider**. Connect a ChatGPT account or choose an API provider and enter its key. Select a model and click **Save provider**.
3. **Refine a draft.** Leave the cursor in the input and press the default `Ctrl+Alt+R` shortcut. Review or edit the suggestion. Click the purple chinchilla button **Apply refinement** or press `Ctrl+Enter` to write it back. Press `Esc` in the popup to keep the original.

Switching apps cancels the current refinement. After editing the original draft, use the shortcut again for a fresh suggestion. Customize the shortcut or enable Windows sign-in startup in **Settings → General**.

## Interface language

Synumi follows the system language by default, with English as the fallback. Choose a language in **Settings → General → Interface language** to save and apply it immediately. The draft language is a separate setting.

## Supported inputs and privacy

Synumi supports Windows, including the Codex composer in VS Code, compatible browser forms and standard text fields. It works in inputs whose contents it can verify and update. [Supported inputs](../../docs/2026-10-18-focused-inputs.md)

The current draft is sent to your configured model provider. Edits you make in the suggestion popup stay on your computer.

## Build from source

On Windows with the Tauri prerequisites installed, run this command from the repository root.

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

Launch the source build from the repository root with native Windows Python 3.10 or later. The portable version includes Python and the refinement files and uses the system WebView2 Runtime. Open Settings directly with `Settings.cmd`. [Windows build and test guide](../../frontend/ui/tauri/README.md)

## Architecture

| Location | Responsibility |
| --- | --- |
| `frontend/ui/tauri/` | Windows tray, shortcut, WebView2 interface and explicit Apply flow. |
| `frontend/platforms/windows/` | Native focused-input capture, verification and writing, including the Codex profile. |
| `backend/api/refine_draft.py`, `backend/api/model_settings.py` | Draft refinement, prerequisite checks and provider settings. |
| `backend/refinement/`, `backend/providers/` | Protected-content validation, editing instructions and isolated model calls. |

Tauri sends the draft privately to a native Python worker. Model requests run in isolation from the repository, tools and parent conversation. The app verifies code, inline literals, URLs, paths and Markdown structure before accepting a suggestion. The model preserves the draft's meaning, constraints and certainty.

The desktop companion provides the native Codex connector. Read the history of the earlier VS Code integration. [VS Code extension retirement](../../docs/2026-10-25-remove-vscode-extension.md)

## Migrating from older versions

The Codex submission hook, app-server adapter and standalone review service have been retired. If you registered a hook manually or pointed Codex to the adapter, remove the old hook registration or restore the native Codex executable path, then use the desktop shortcut. Existing history databases stay on disk. [Migration and access to older history](../2026-11-23-retire-legacy-codex-integration.md)

## Validation

Run from the repository root.

```sh
python3 -m unittest discover -s tests -v
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

Tests use synthetic drafts, fake providers, temporary settings and loopback services. The Windows guide describes validation with a local test provider and a supported input.

The current popup follows the [split Review design](../../prototypes/review-card/split-review.html). Dated reports and the [review card prototype](../../prototypes/review-card/README.md) cover earlier versions and may refer to retired components.
