# Synumi

[简体中文](README.zh-CN.md) · [繁體中文](README.zh-TW.md)

**Polish and translate drafts where you write.**

Synumi is a desktop app for refining English drafts, from coding prompts to everyday messages. Press a shortcut to see a suggestion beside your input, edit it if needed, and apply it. You send the draft from the original app when you're ready.

Synumi improves grammar and wording while preserving your meaning, tone and requirements. It keeps the code, paths, links and Markdown in your draft.

[Windows](#windows-x64) · [macOS](#macos-apple-silicon)

## See Synumi in action

### Refine a coding prompt

The suggestion improves the wording while keeping `loadConfig()` and `.env` intact.

![On macOS, Synumi suggests clearer wording for a coding prompt and keeps its code and file name intact.](design/demos/refine-draft.gif)

### Translate a message

In **Settings → General → Refinement**, turn on **Convert to a target language**, choose **Simplified Chinese** as the target, and select **Save general settings**. The demo copies an English chat message and uses the shortcut to translate it. Choose **Copy suggestion** to use the translation.

![On macOS, a copied English chat message is translated into Simplified Chinese and is ready to copy.](design/demos/translate-message.gif)

## Quick start

**Download Synumi 0.1.0 Preview 2** · [Windows x64 ZIP](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-windows-x64.zip) · [macOS Apple Silicon DMG](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-macos-arm64.dmg) · [All releases](https://github.com/YuAnReL/Synumi/releases)

### Windows (x64)

1. **Launch from the portable ZIP.** Extract the entire Windows x64 ZIP and run `word-refiner-tauri.exe`. Synumi uses the system WebView2 Runtime. If it is missing, install the Evergreen Runtime. [Microsoft WebView2 download](https://developer.microsoft.com/microsoft-edge/webview2/#download-section)
2. **Set up a model.** Right-click the Synumi icon in the notification area and open **Settings → Model provider**. The same menu offers **How to refine**, a two-page guide to model setup, refinement and translation, and using the shortcut.
3. **Refine a draft.** Place the cursor in a supported text field or select text, then press **Ctrl+Alt+R**. When the suggestion is ready, edit it if needed and press **Enter** or choose **Apply refinement**.

Synumi can apply directly in supported fields such as native text boxes, compatible Codex drafts in VS Code, and editable web autocomplete fields such as Google Search. In Windows Terminal, select text and press the shortcut, then choose **Copy suggestion** and paste the result where you need it. [Windows user guide](frontend/ui/tauri/README.md)

### macOS (Apple Silicon)

1. **Install on macOS 13 or later.** Open the Apple Silicon DMG, drag **Synumi** into **Applications**, and launch it from there.
2. **Set up a model.** Click the Synumi menu bar icon and open **Settings → Model provider**. The same menu offers the two-page **How to refine** guide.
3. **Allow access to focused inputs.** In **Settings → General → Accessibility**, select **Open System Settings**. Under **Privacy & Security → Accessibility**, turn on Synumi. Add it from **Applications** if it is missing, then return to Synumi and select **Check again**.
4. **Refine a draft.** Place the cursor in a supported text field or select text, then press **⌘⌥R**. In supported native text fields, choose **Apply refinement**. In readable web fields, choose **Copy suggestion** and paste with **⌘V**.

[macOS user guide](frontend/ui/tauri/README.macos.md)

### Choose a model provider

- **ChatGPT account.** Connect your account and allow plan usage. Choose a model from the account's list and select **Save provider**. If the list fails to load, save the default model or select **Refresh models** to try again.
- **API provider.** Enter the model ID and API key, then choose **Save and test connection**.

## Work with drafts

- **Choose what to refine.** The shortcut uses selected text first. In fields that expose the caret, it uses the current paragraph on first use and can continue from the last verified Apply position. Fields that expose only their full value use the whole draft.
- **Use copied text.** When Synumi cannot read the focused input, copy the text and press the shortcut within 15 seconds. Edit the suggestion if needed, choose **Copy suggestion**, and paste it yourself. macOS may prompt for permission to read the clipboard.
- **Review before applying.** The suggestion appears as it is generated. Once it is ready, use **Shift+Enter** for a line break and **Enter** to apply or copy, as indicated in the popup. Press **Esc** or switch apps to cancel. If you edit the original draft, use the shortcut again for a fresh suggestion.

## Settings and privacy

Under **Settings → General**, change the interface language and theme, customize the shortcut, or enable launch at sign-in. Under **Refinement**, choose a writing style or a translation target. With language conversion off, Synumi refines English and leaves other languages as written.

Choose **Workplace friendly** under **Refinement style** and select **Save general settings** to soften frustration and blame and express feedback in positive, action-oriented language. The style keeps concerns, requests, and deadlines clear.

Choose **Custom style** under **Refinement style**, describe the wording and tone you want, then select **Save general settings**. For example, enter “Use short sentences and a calm, direct tone.” The instructions also guide the wording when language conversion is on. Synumi remembers the saved instructions when you switch styles.

Synumi sends the text it is refining to your configured model provider, along with your style instructions when **Custom style** is selected. Edits you make in the suggestion popup stay on your computer.

## Architecture

| Location | Responsibility |
| --- | --- |
| `frontend/ui/tauri/` | Windows and macOS menus, shortcuts, interface, and explicit Apply flow. |
| `frontend/platforms/windows/` | Capture, verification and writeback for supported focused Windows inputs. |
| `frontend/platforms/macos/` | Capture, verification and writeback for supported macOS inputs, plus pasteboard and Keychain integration. |
| `backend/src/` | Draft refinement, protected-content validation, model settings and requests. |

Tauri handles refinement in the main executable. Each model request contains the current draft and editing instructions. The app verifies code, inline literals, URLs, paths and Markdown structure before accepting a suggestion. The model preserves the draft's meaning, constraints and certainty.

## Build and test from source

Before building a fork, follow the [artwork replacement instructions](frontend/ui/tauri/renderer/ARTWORK.md).

[Windows build and test guide](frontend/ui/tauri/README.md#build-and-package) · [macOS build and test guide](frontend/ui/tauri/README.macos.md#build-and-package)

## License

The Synumi source code is licensed under the [Apache License 2.0](LICENSE). The Synumi icons and other artwork are copyright 2026 YuAnReL. All rights reserved. See the [artwork copyright notice](NOTICE).
