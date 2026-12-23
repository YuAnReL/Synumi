# Synumi for macOS

[Overview](../README.md) · [简体中文](../README.zh-CN.md#macos-apple-silicon) · [繁體中文](../README.zh-TW.md#macos-apple-silicon)

Synumi runs in the menu bar on Apple Silicon Macs with macOS 13 or later.

## Install and run

1. **Install Synumi.** For a published release, choose the Apple Silicon DMG under **Assets**. Open it, drag **Synumi** into **Applications**, then open Synumi from there. To update an existing installation, quit Synumi from its menu bar before replacing the app. [GitHub Releases](https://github.com/YuAnReL/Synumi/releases)
2. **Choose a model provider.** Click or right-click the Synumi menu bar icon and open **Dashboard → Model provider**. Connect your ChatGPT account and allow plan usage, then choose a model and select **Save provider**. If the model list fails to load, save the default or select **Refresh models**. For an API provider, enter the model ID and API key and select **Save and test connection**. Saved API keys and account tokens use the macOS Keychain.
3. **Allow Accessibility access.** In Synumi, open **Dashboard → General → Accessibility** and choose **Open System Settings**. Under **Privacy & Security → Accessibility**, enable Synumi. If it is missing from the list, add it from **Applications**, then return to Synumi and choose **Check again**. This permission lets Synumi work with supported inputs in other apps.

## Running Polish text

Press **⌘⌥⇧Space** in a supported text field and choose **Polish text** from the workflow list. With a selection, Synumi refines the selection. Otherwise it uses the current paragraph or a verified position from the last successful Apply. Choose **How to refine** from the menu bar for the guide. The first page loops an API setup demo in the earlier layout. The same fields are now in **Dashboard → Model provider**. If your system uses reduced motion, the guide displays a still preview. The instructions below cover model setup, modes and Accessibility. Select **Next** for the before-and-after example and the cursor, selection, and clipboard instructions.

The suggestion streams into the popup while the source app keeps focus. The complete suggestion can be edited after validation. Press **Shift+Enter** for a newline, **Enter** or **Apply refinement** to confirm, or **Esc** to cancel. For a clipboard draft or a field that only supports safe reads, **Enter** copies the suggestion and closes the popup. Use **⌘V** to paste in the original app.

Direct Apply uses the system's selected-text interface for verified native text fields. Web content with readable text uses **Copy suggestion**. Coverage depends on what the focused control exposes to macOS. Password fields are skipped. Synumi leaves sending to the original application.

When Synumi cannot read the focused input, copy the text with **⌘C** after launching Synumi and open the list with **⌘⌥⇧Space** within 15 seconds. Choose **Polish text**. macOS may ask whether to allow clipboard access. A readable empty field takes precedence over the clipboard. To translate copied text, turn on **Convert to a target language** under **Dashboard → Workflows → Polish text → Workflow parameters**, choose the target language, and select **Save settings** before running it.

Under **Dashboard → Workflows → Data entries**, choose Text, Image, Audio, or Document, then select an acquisition method. Choosing a document immediately produces a local preview. Check the extraction status before saving the entry. Use **Test acquisition** and switch to the source application within three seconds when testing focused or selected text. In a workflow conversation, attach a fixed local file so the Agent can bind it. When scripted Input cannot acquire a required modality, the shortcut ends quietly and **Acquisition diagnostics** shows the failed conditions. On macOS 15.4 or later, the diagnostics identify a clipboard read blocked by the system's explicit deny setting.

Choose **Data entries → Image → Take screenshot** to capture a region on the display where the Dashboard is open. On the first attempt, allow Synumi under **System Settings → Privacy & Security → Screen & System Audio Recording** (called **Screen Recording** on earlier macOS versions). If macOS asks, quit and reopen Synumi. Drag to select a region and release to show the toolbar beside it. Crop or annotate in place, then copy the image or save it as a PNG. When capturing from a form, double-click inside the selection or choose **Use this image** to return the edit to the form without running it. Press Esc to cancel.

Choose **Data entries → Audio → Microphone** to test the default input device. Allow Synumi to use the microphone when prompted. If access was denied, check **System Settings → Privacy & Security → Microphone**. In **Input configuration**, stopping a recording checks the Input script once. Select **Always open, then enter input** for a recording workflow. Audio forms offer local playback before submission.

## Preferences and permissions

Press **⌘⌥⇧Space** in the source app to open the workflow list. Select a matched item to run it, or select a greyed-out item to see its input checks. Change the list shortcut under **Dashboard → General**. Each workflow launches from the list by default.

Select an item under **Open input form** to supply its fields and start it with **Run**. Interactive workflows with a direct shortcut open the same form.

For a workflow that accepts files, drag supported files from Finder onto the input window. The grid lists the accepted file types and expands upward. The file picker and Finder drops use the same checks. Every image field supports choosing a file, dropping it, pasting an image and taking a screenshot. Recording and audio file uploads remain separate options. Unsupported items leave the entire new batch out. When a workflow accepts documents, you can also click the grid or + and hold ⌘ to select several files. The form parses each document separately. You can submit one audio clip and one image or video alongside them if the workflow allows those inputs. Hover over an icon to remove it. Click the workflow name for field details and replacement options. Use the kite or ⌘+Enter to run and Esc to cancel.

Change the interface language and appearance in **General**. To add or remove a direct shortcut, open the workflow, edit **Direct shortcut (optional)**, and select **Save settings**. Use **Start Synumi when I sign in** from an installed app to register a macOS login item.

To use your own wording and tone, choose **Custom style** under **Polish text → Workflow parameters → Refinement style**, enter a description, and select **Save settings**. The description can contain line breaks and up to 1,000 characters.

The Accessibility row in **Dashboard → General** has separate **Open System Settings** and **Check again** actions. Add the current Synumi from **Applications** if it is missing from the system list. If the system switch is on and Synumi still needs permission after an ad hoc update, remove the old entry and add the current app.

If login startup is waiting for approval, choose **Open Login Items**, allow Synumi, then return to the Dashboard to check the updated status.

## Build and package

Before building a fork, follow the [artwork replacement instructions](renderer/ARTWORK.md). The build uses `renderer/synumi.png` to generate the macOS app icon and display the Synumi icon in the menu bar and app windows.

The local deployment record covers the development-signed test package, installation, and rollback. [macOS deployment record](../docs/2026-11-29-macos-deployment.md)

Run on an Apple Silicon Mac with the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/#macos). From the repository root:

```sh
pnpm --dir frontend install --frozen-lockfile
pnpm --dir frontend build
MACOSX_DEPLOYMENT_TARGET=13.0 cargo build --locked --release --manifest-path frontend/src-tauri/Cargo.toml
bash frontend/package-macos.sh frontend/src-tauri/target/release/word-refiner-tauri dist/synumi-macos-arm64
```

By default, the script produces an ad hoc signed `Synumi.app` and a `Synumi.dmg` for local validation. For a public direct download, sign the app with Developer ID, notarize the distributable, and staple the notarization ticket. [Tauri macOS signing guide](https://v2.tauri.app/distribute/sign/macos/)

macOS can require a new permission grant after installing another ad hoc build. To sign with a certificate available in the current login session, set `SYNOMI_MACOS_SIGN_IDENTITY` to its name or fingerprint.

## Verify without a live model

Preferences default to `~/Library/Application Support/com.wordrefiner.synumi`. Configurations on the same Mac keep separate Keychain entries. Use an absolute scratch directory for `WORD_REFINER_TAURI_DATA` to isolate a test launch.

From an installed app, choose **How to refine** in the menu bar and check that setup explains model providers, refinement and translation, and Accessibility. Select **Next** and check the cursor, selection, and clipboard workflows. Select **Back** to return to setup. With the guide open, choose **Dashboard** from the same menu and open **General** to check the **Accessibility** row.

Run `open -n -a Synumi --args --debug-guide` to preview the guide on each launch. If Synumi is already running and no draft review is active, the command reopens the guide in that instance. The preview leaves the first-run marker untouched.

Run `node frontend/test/mock-provider.cjs` and configure an isolated profile with its printed provider settings and the synthetic key `synthetic-preview-key` in `WORD_REFINER_API_KEY`. Open the packaged app using `open -n -a` with `--env` to set `WORD_REFINER_TAURI_DATA` and `WORD_REFINER_TAURI_SETTINGS` to absolute paths for the launched app, or launch its executable directly for a local debug check.

Use a synthetic draft such as `I has a question.` in a native text field. Confirm that the streaming preview leaves focus in the source app, **Enter** applies `I have a question.`, **⌘Z** restores the original, and switching apps closes the review. Repeat with copied text in an unsupported field. The clipboard review should offer **Copy suggestion** and close after copying. Test again after 15 seconds, and with a copied suggestion, to check that neither starts another review.

Run `cargo test --locked --manifest-path frontend/src-tauri/Cargo.toml`, `cargo test --manifest-path frontend/platforms/macos/Cargo.toml`, and `node --test frontend/test/bridge.test.cjs frontend/test/tray.test.cjs` from the root.
