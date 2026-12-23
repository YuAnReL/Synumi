# Synumi for Windows

[Overview](../README.md) · [简体中文](../README.zh-CN.md#windows-x64) · [繁體中文](../README.zh-TW.md#windows-x64)

## Install and run

1. **Get the Windows x64 portable ZIP.** For a published release, choose the ZIP under **Assets**. Extract the entire archive to a folder and run `word-refiner-tauri.exe`. [GitHub Releases](https://github.com/YuAnReL/Synumi/releases)
2. **Check WebView2 if the app cannot open.** Synumi needs the system's WebView2 Evergreen Runtime. If it is missing, install the runtime and launch Synumi again. [Microsoft WebView2 download](https://developer.microsoft.com/microsoft-edge/webview2/#download-section)
3. **Choose a model provider.** Right-click the Synumi icon in the taskbar notification area and select **Dashboard → Model provider**. Connect a ChatGPT account and save a model, or enter an API key and model ID and select **Save and test connection**. The tray menu also offers **How to refine** and **Quit**.

## Running Polish text

Put the cursor in a supported text input or select text, then open the workflow list with **Ctrl+Alt+R** and choose **Polish text**. The suggestion appears beside the input as it is generated. The review takes keyboard focus when the suggestion is ready. Edit it if needed, then press **Enter** or **Ctrl+Enter**, or click **Apply refinement**. Use **Shift+Enter** to add a line break while editing. Apply checks the original field again, writes the approved text, and leaves the draft unsent. Press **Esc** with the review focused or switch to another app to cancel.

Drag the grip at the top center of the review box to move it. The box grows or shrinks to fit the suggestion as you edit and keeps your chosen position wherever it still fits. It scrolls when the text exceeds the current display's available height. Each new review opens near its source input.

Polish text reads the focused input first. If Synumi cannot read the input, it looks for clipboard text copied in the 15 seconds before the list opened. If input is unavailable, the list entry shows the reason. Open **Input configuration → Acquisition diagnostics** to see the last attempt.

In an app whose focused input cannot be read, copy a draft, open the list within 15 seconds, and choose **Polish text**. When the suggestion is ready, edit it if needed, then press **Enter** or choose **Copy suggestion**. The card closes after a successful copy so you can paste the suggestion in the original app. **Esc** or switching apps also closes the card.

The same focused-input connector serves all supported applications. A field must expose verifiable text and a supported Windows write interface. This includes editable autocomplete controls such as the Google Search field. Fixed-choice dropdowns and fields with embedded content that cannot be preserved are skipped.

For inputs that expose a verified selection or caret, Polish text refines the selection, the text from the previous successful Apply to the caret, or the current paragraph when there is no valid saved position. Run the workflow again at the same position to refine the previously applied range. The range is kept in memory for the current Synumi session. When an editable selection is readable but the connector cannot safely write it, the review offers Copy suggestion for manual paste.

In Windows Terminal, select the text, choose **Polish text** from the list, and choose **Copy suggestion**. For a multiline selection, Synumi preserves line breaks and indentation and trims the trailing spaces introduced by the terminal.

## Dashboard and model providers

The Dashboard opens on **Workflows**. Use the sidebar to select a workflow, create one with **+**, or open **General** to change the interface theme, language, and Windows startup preference. Open the built-in **Polish text** workflow to configure its shortcut, writing style, and target language. Pass `--dashboard` to the executable to open the Dashboard directly. Existing shortcuts that pass `--settings` also open it.

To use your own wording and tone, choose **Custom style** under **Polish text → Workflow parameters → Refinement style**, enter a description, and select **Save settings**. The description can contain line breaks and up to 1,000 characters.

Choose **Follow system**, **Light**, or **Dark** under **Interface theme**. Synumi saves the setting immediately and applies it to the Dashboard, the tray menu, the shortcut guide and Review. **Follow system** updates the interface when the Windows app appearance changes. Existing profiles without a saved theme follow the system.

Choose English, Simplified Chinese or Traditional Chinese under **Interface language** to update the Dashboard, the tray menu, the shortcut guide and Review. The selection is saved immediately. **System language** uses the preferred languages from Windows WebView2 and falls back to English when none is supported. To change the draft language, enable **Convert to a target language** under **Workflow parameters** in the **Polish text** workflow, then select **Save settings**.

To assign an optional direct shortcut, select **Record shortcut** and press a modifier such as Ctrl or Alt with another key. Check the recorded combination, then select **Save settings** to activate it. To remove the binding, clear **Direct shortcut (optional)** and save again. Press **Esc** or move focus away to cancel recording. If Windows reports that the shortcut is unavailable, choose another combination and save again.

Under **Dashboard → Model provider**, choose a provider and configure its connection. The ChatGPT account option opens the system browser for authorization. After connecting and allowing plan usage, choose a model from the current connection's available models. If the list fails to load, save the default and choose another model later. Switching accounts reloads the list. Use **Refresh models** to retrieve it again. For API providers, enter a model ID and use a key saved with Windows data protection or an environment variable. The default variables for OpenAI, OpenRouter, OpenAI-compatible and Anthropic are `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `WORD_REFINER_API_KEY` and `ANTHROPIC_API_KEY`. Open **Advanced options** to adjust settings such as reasoning and timeout.

For **OpenAI compatible**, the **Base URL** field shows an example such as `https://api.example.com/v1`. Synumi adds `/chat/completions` to the base URL. HTTP is allowed only on loopback addresses such as `localhost` or `127.0.0.1`.

For **Claude / Anthropic compatible**, the **Base URL** defaults to `https://api.anthropic.com/v1`. Use your gateway's API base URL when connecting through a compatible gateway. Synumi adds `/messages` to the base URL, and HTTP is limited to loopback addresses.

When the selected provider and Base URL have a saved API key, the Dashboard shows dots in the **API key** field. Type a new key and save to replace the saved key.

For an API provider, **Save and test connection** checks and saves the local settings before sending a fixed sample to the selected model. A valid response confirms the provider by name. A failed test keeps the saved settings and shows the reason. The sample runs as a normal API request and may count toward usage. For ChatGPT accounts, use the sign-in controls and click **Save provider** to save the model selection.

Drag the **Dashboard** header to move the window. Minimize, Maximize or Restore, and Close are on the right side of that row.

ChatGPT authorization and credential storage run in the Rust host. Authorization uses `HTTPS_PROXY` and `NO_PROXY` when set and otherwise uses Windows proxy settings. Use a normal app launch to keep a ChatGPT connection. A launcher that assigns `WORD_REFINER_TAURI_DATA` to a temporary preview folder keeps settings and connections only for that preview session.

The default configuration is in `%APPDATA%\com.wordrefiner.tauri-preview`. On first use, the companion copies supported settings and encrypted credential files from `%APPDATA%\Word Refiner` when present. Credential import requires the same Windows user and, for the AES-encrypted format, the old `Local State` file. Reconnect or enter the API key again if Windows cannot unlock the prior credential. Startup registration is per app and can be enabled from General after switching to the standalone Tauri app.

Synumi shows the two-page guide once per configuration folder on a normal launch. The first page loops an API setup demo in the interface language. The demo shows the earlier layout. The same API controls are now in **Dashboard → Model provider**. If your system uses reduced motion, the guide displays a still preview. The instructions below also cover ChatGPT account setup, English refinement, and translation. Select **Next** to see your shortcut in a before-and-after draft example, with instructions for using it at the cursor, with selected text, or with copied text. Select **Back** to revisit setup, or **Got it** to finish. Drag the Synumi title bar to move the guide, or use **×** or **Esc** to close it from either page. Existing profiles without a welcome marker see the guide once. Windows sign-in and explicit Dashboard launches leave the guide for the next normal launch. **How to refine** in the tray menu opens it on demand.

To preview the guide every time you open Synumi, add `--debug-guide` to a Windows shortcut's target after the executable path, or run `& .\word-refiner-tauri.exe --debug-guide` from its folder in PowerShell. Launching again with that flag reopens the guide in the running instance when no draft review is active. The preview leaves the first-run marker untouched. Remove the flag to return to normal startup.

## Workflows

Press **Ctrl+Alt+R** in the source app to open the workflow list in a new profile. Select a matched workflow to run, or select a greyed-out item to see its input checks. **Esc** closes the details or list. Change the list shortcut under **Dashboard → General**. Older profiles may open the list with **Ctrl+Alt+Space**. Synumi removes the former preset direct shortcut for Polish text on upgrade and keeps identifiable custom bindings.

Select **Open input form** workflows to provide the required fields and start them with **Run**. A workflow with its own shortcut can open the same form directly.

For a workflow that accepts files, drag supported files from Explorer onto the input window. The grid lists the accepted file types and expands upward. Explorer selection and drops use the same checks. Every image field supports choosing a file, dropping it, pasting an image and taking a screenshot. Recording and audio file uploads remain separate options. Unsupported items leave the entire new batch out. When a workflow accepts documents, you can also click the grid or + and hold Ctrl to select several files. The form parses each document separately. You can submit one audio clip and one image or video alongside them if the workflow allows those inputs. Hover over an icon to remove it or Tab to its remove button and press Delete. Click the workflow name for field details and replacement options. Use the kite or Ctrl+Enter to run and Esc to cancel.

Open **Dashboard → Workflows** and select **+**. Describe the data the workflow needs, when it should run, and the result you want. The Agent writes the Input script. For a fixed local file, attach it in the conversation so the Agent can bind it. Open **Data entries** and choose Text, Image, Audio, or Document to try an acquisition method or manage reusable files. Choosing a document immediately produces a local preview. Check the extraction status before saving the entry. Click a node to inspect its configuration, prompt, branch conditions, or JavaScript.

In **Data entries → Image**, select **Take screenshot** and drag on the display where the Dashboard is open. Release to show the toolbar below the selection, or above it when there is more room there. Use the pen, arrow, rectangle, crop, and undo tools in place. **Copy image** puts the edited image on the system clipboard. **Save PNG** opens the Windows save dialog. When capturing from a form, double-click inside the selection or choose **Use this image** to return the edit to the form without running it. Press Esc to cancel.

Choose **Data entries → Audio → Microphone** to test the default input device. If access fails, check the Windows microphone privacy settings for desktop apps. In **Input configuration**, stopping a recording checks the Input script once. For normal runs select **Always open, then enter input**. The user can record, listen, retry or upload a file before running the workflow.

Use **Test acquisition** to try the bound sources and inspect what matched. For focused text, switch to the source app within three seconds. Use **Test draft** to exercise the downstream logic with saved text or media, including historical inputs. Test runs can write temporary files inside their workspace. Enable real actions to allow script network requests and clipboard delivery. Testing write-back shows a preview. A frozen workflow only offers Apply for a verified original focus capture.

Select **Publish to list** to make the first draft available, or choose **Publish update** to replace the published version. The workflow inherits the global model configuration by default. To pin another configuration, save it in Model provider, then save a named copy from the workflow editor. Reopen a workflow to view its recent runs, inspect node results and intermediate files, and attach a selected report to an Agent message. Synumi keeps the ten most recent formal runs, including their temporary workspaces, per workflow.

Export packages contain the workflow definition, entry requirements, and JavaScript files. Import opens a new draft. Choose any required local entries and model settings before freezing it. Version 3 and 4 workflows continue to use their existing source setting. Version 6 interactive workflows carry the form definition, and each run collects its own input.

## Build and package

Before building a fork, follow the [artwork replacement instructions](renderer/ARTWORK.md). The build uses `renderer/synumi.png` to generate the Windows executable icon and display the Synumi icon in the tray and app windows.

The portable executable embeds the refinement engine and the Windows focused-input connector and uses the system WebView2 Runtime. [Microsoft WebView2 distribution guide](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution)

For source builds use Windows with [the Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/#windows). Cargo embeds the renderer and generates the Windows icon. Set `WORD_REFINER_TAURI_SETTINGS` to an absolute path to select an alternate provider file for a launch. Start from the repository root:

```powershell
pnpm --dir frontend install --frozen-lockfile
pnpm --dir frontend build
cargo build --locked --release --manifest-path frontend/src-tauri/Cargo.toml
```

The workflow canvas build uses Node.js and pnpm. The release executable embeds its generated JavaScript and CSS.

To assemble the portable package, run the packaging script from the repository root. It checks the executable architecture and creates a folder and a ZIP with the same basename.

```powershell
& frontend/package-windows.ps1 `
  -Executable frontend/src-tauri/target/release/word-refiner-tauri.exe `
  -OutputDirectory dist/word-refiner-windows-x64
```

## Verify without a live model

Run `node frontend/test/mock-provider.cjs` in a separate terminal and save the printed JSON to a local settings file, for example `data/tauri-preview-settings.json`. Keep that terminal open. In the terminal at the repository root:

```powershell
$env:WORD_REFINER_TAURI_SETTINGS = (Resolve-Path data/tauri-preview-settings.json).Path
$env:WORD_REFINER_API_KEY = 'synthetic-preview-key'
& frontend/src-tauri/target/release/word-refiner-tauri.exe
```

With the test provider running, type `I has a question.` in a supported text input and run **Polish text** from the workflow list or press its direct shortcut. Watch the read-only preview grow while the original input keeps focus. The test provider pauses between parts. Set `SYNUMI_MOCK_STREAM_PAUSE_MS` before starting it to make the steps easier to observe. Once the complete suggestion is ready, press **Enter** and verify that `I have a question.` appears in the original input. Repeat with **Esc**, a suggestion edited using **Shift+Enter**, and a switched window. Close the companion from its tray menu.

Open [the web input fixture](test/web-inputs.html) in Edge to check browser fields. Apply the sample revision in Plain search, Editable ARIA combo and Datalist autocomplete. Run the ARIA combo with its suggestions open and after pressing **Esc** to close them. The page title should stay unchanged after Apply. For Draft changes on blur, trigger review with the sample draft and verify that `Draft changed in the page.` stays intact as the stale review closes. Read-only, fixed-choice, password, and embedded-button fields should show no applicable review.

With the mock provider running, display synthetic text in Windows Terminal, including `I has a question.` followed by an indented line. Drag-select across the lines and choose **Polish text** from the workflow list. The review should show both lines without the terminal grid's trailing spaces. Press **Enter** to copy, verify that the review closes, and check the revised text in a test editor. Clear the terminal selection and check that the list reports the missing input.

Use `node --test frontend/test/bridge.test.cjs frontend/test/tray.test.cjs` to test the renderer bridge and tray. Run `cargo test --locked --manifest-path frontend/src-tauri/Cargo.toml` on Windows to exercise the simulated OAuth flow, encrypted vault compatibility, saved key binding and Review gate. To test only the Review gate without the Tauri dependencies, compile `frontend/src-tauri/src/review.rs` with `rustc --edition 2021 --test` and run the resulting test executable. Run `cargo test --manifest-path backend/Cargo.toml` to exercise the Rust refinement library and its model protocol tests. Run `cargo test --manifest-path frontend/platforms/windows/Cargo.toml` on Windows to exercise the native connector.

The Rust host tests cover range selection, verified checkpoints and the review gate. The native connector tests exercise copy-only rejection and verify that a native Edit control preserves surrounding text and undo during range replacement.

For clipboard review, run the mock provider and copy `I has a question.`. Run **Polish text** from the list in a supported text field with a different draft and verify that the field's draft is used. Cancel the review, focus an unsupported input, and open the list within 15 seconds of copying. Select **Polish text** and check that the card streams `I have a question.` and offers **Copy suggestion**. After 15 seconds, the same unsupported input should appear unavailable in the list. Check **Acquisition diagnostics** for the unmet clipboard condition. Open **How to refine** from the tray to check the cursor, selection, and clipboard instructions.

Run `frontend/test/first-launch.ps1` in PowerShell 7 with `-Executable` set to the portable executable and `-TestDirectory` set to an existing scratch directory. The test uses an isolated profile to check normal, debug, second-instance, Dashboard, and Windows sign-in launches.
