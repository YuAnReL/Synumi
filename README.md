# Synumi

[简体中文](README.zh-CN.md) · [繁體中文](README.zh-TW.md)

**Polish and translate drafts where you write.**

Synumi is a desktop app for refining English drafts, from coding prompts to everyday messages. Choose **Polish text** from the workflow list to see a suggestion beside your input, edit it if needed, and apply it. You send the draft from the original app when you're ready.

Synumi improves grammar and wording while preserving your meaning, tone and requirements. It keeps the code, paths, links and Markdown in your draft.

[Windows](#windows-x64) · [macOS](#macos-apple-silicon)

## See Synumi in action

### Refine a coding prompt

The suggestion improves the wording while keeping `loadConfig()` and `.env` intact.

![On macOS, Synumi suggests clearer wording for a coding prompt and keeps its code and file name intact.](design/demos/refine-draft.gif)

### Translate a message

In **Dashboard → Workflows → Polish text → Workflow parameters**, turn on **Convert to a target language**, choose **Simplified Chinese** as the target, and select **Save settings**. The demo copies an English chat message and uses the shortcut to translate it. Choose **Copy suggestion** to use the translation.

![On macOS, a copied English chat message is translated into Simplified Chinese and is ready to copy.](design/demos/translate-message.gif)

## Quick start

**Download Synumi 0.1.0 Preview 2** · [Windows x64 ZIP](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-windows-x64.zip) · [macOS Apple Silicon DMG](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-macos-arm64.dmg) · [All releases](https://github.com/YuAnReL/Synumi/releases)

### Windows (x64)

1. **Launch from the portable ZIP.** Extract the entire Windows x64 ZIP and run `word-refiner-tauri.exe`. Synumi uses the system WebView2 Runtime. If it is missing, install the Evergreen Runtime. [Microsoft WebView2 download](https://developer.microsoft.com/microsoft-edge/webview2/#download-section)
2. **Set up a model.** Right-click the Synumi icon in the notification area and open **Dashboard → Model provider**. The same menu offers **How to refine**, a two-page guide to model setup, refinement and translation, and using the shortcut.
3. **Refine a draft.** Place the cursor in a supported text field or select text. Press **Ctrl+Alt+R** and choose **Polish text** from the workflow list. When the suggestion is ready, edit it if needed and press **Enter** or choose **Apply refinement**.

Synumi can apply directly in supported fields such as native text boxes, compatible Codex drafts in VS Code, and editable web autocomplete fields such as Google Search. In Windows Terminal, select text and run **Polish text** from the list, then choose **Copy suggestion** and paste the result where you need it. [Windows user guide](frontend/README.md)

### macOS (Apple Silicon)

1. **Install on macOS 13 or later.** Open the Apple Silicon DMG, drag **Synumi** into **Applications**, and launch it from there.
2. **Set up a model.** Click the Synumi menu bar icon and open **Dashboard → Model provider**. The same menu offers the two-page **How to refine** guide.
3. **Allow access to focused inputs.** In **Dashboard → General → Accessibility**, select **Open System Settings**. Under **Privacy & Security → Accessibility**, turn on Synumi. Add it from **Applications** if it is missing, then return to Synumi and select **Check again**.
4. **Refine a draft.** Place the cursor in a supported text field or select text. Press **⌘⌥⇧Space** and choose **Polish text** from the workflow list. In supported native text fields, choose **Apply refinement**. In readable web fields, choose **Copy suggestion** and paste with **⌘V**.

[macOS user guide](frontend/README.macos.md)

### Choose a model provider

- **ChatGPT account.** Connect your account and allow plan usage. Choose a model from the account's list and select **Save provider**. If the list fails to load, save the default model or select **Refresh models** to try again.
- **API provider.** Enter the model ID and API key, then choose **Save and test connection**.

For API providers, **Model provider → Advanced options** sets the maximum output per workflow Agent reply. **Workflow model configuration** in each workflow sets a separate maximum per model call. Both default to 32,768 tokens. Previews use the edited workflow limit immediately. Save the workflow to apply it to normal runs. The workflow limit stays local. A model or a smaller context window can reduce the effective limit.

Each Dashboard Agent request to create, edit, or repair a draft has a separate 10-minute timeout and a 32 MiB response limit including streaming events. A turn can make several requests. You can stop generation earlier. The standard timeout (60 seconds by default, configurable from 1 to 120 seconds) and 2 MiB response limit still apply to preview and normal workflow nodes, connection tests, and test expectation suggestions after a manual preview.

**OpenRouter** has separate text and image model IDs. Both default to `openai/gpt-6-luna`. The workflow Agent and text-only steps use the text model. A step that takes an image uses the image model even without a text question. The connection test checks only the text model. Choose an image-capable endpoint before creating a workflow.

**Advanced options → Workflow Agent · Reasoning** controls draft creation, editing and repair. Select an **LLM** node on the canvas to adjust its **Reasoning**, or use **Workflow model configuration → LLM node reasoning** to edit multiple nodes. Previews pick up your changes immediately. Save the workflow for normal runs. These choices stay local and are excluded from exported packages.

The Agent and each node start with **Provider default**, which omits reasoning parameters. You can select a level or explicitly inherit the general or workflow model setting where available. If the provider explicitly rejects a reasoning parameter, Synumi removes the reasoning override and retries that request once within the original timeout. The Agent conversation or the node’s run report shows the retry. Your saved settings stay unchanged.

New workflows keep a local copy of the model settings when you open the draft. Changing the provider later leaves that copy intact. Inspect the models in **Workflow model configuration**. OpenAI and Anthropic use one model ID. For an OpenAI-compatible endpoint whose image support is unknown, confirm it supports images before selecting **Image** and saving a configuration copy.

For **OpenRouter** and **OpenAI compatible** services, a connection test checks a short reply. Generating a workflow requires a longer JSON response. If Synumi can’t read it, try **Advanced options → JSON output → JSON object** if your service supports it. Check the output token limit if replies are cut short. Review the generated steps and test with a sample before publishing.

If Synumi reports that your ChatGPT sign-in expired, choose **Continue with ChatGPT** under **Dashboard → Model provider** and authorize the selected account again.

## Work with drafts

- **Choose what to refine.** Polish text uses selected text first. In fields that expose the caret, it uses the current paragraph on first use and can continue from the last verified Apply position. Fields that expose only their full value use the whole draft.
- **Use copied text.** When Synumi cannot read the focused input, copy the text and open the workflow list within 15 seconds, then choose **Polish text**. Edit the suggestion if needed, choose **Copy suggestion**, and paste it yourself. macOS may prompt for permission to read the clipboard.
- **Review before applying.** The suggestion appears as it is generated. Once it is ready, use **Shift+Enter** for a line break and **Enter** to apply or copy, as indicated in the popup. Press **Esc** or switch apps to cancel. If you edit the original draft, run the workflow again for a fresh suggestion.

## Settings and privacy

Press **Ctrl+Alt+R** on Windows or **⌘⌥⇧Space** on macOS to open the workflow list. Choose a workflow with matching input to run it, or select a greyed-out item to see what input is missing. Change the list shortcut in **Dashboard → General**.

The **Launch** section of the workflow sidebar shows the launch condition, required and optional inputs, and the direct shortcut. **Run when input matches** checks available sources when you open the list. **Always open, then enter input** opens the built-in form even when no data is available. The form enables **Run** after you complete the required fields. Synumi checks the submitted data with the same workflow rules it uses for other sources. Choose **Save settings** to change the launch condition of a published workflow.

When describing a workflow to the Agent, say how you want to supply the input. For example, “Let me take a screenshot, optionally ask a question, and show the answer” creates a form that opens on each run. “Read the image I copied” uses the clipboard. The Agent keeps saved launch settings and your manual choices. Input details show the allowed controls for each custom field. Screenshots and microphone recording require a user action. To analyze the screenshot, select a model that supports images. See the [screenshot workflow example](skills/synumi-workflow/assets/screenshot/workflow.json).

The input window shows the controls the workflow supports. When the grid is available, it lists the file types the workflow accepts. Drop files anywhere on the window or click the grid to choose them. Every image field lets you choose a file, drop it, paste an image or take a screenshot. Recording and audio file uploads remain separate options. If one file is unsupported, the new batch is rejected together and existing attachments stay in place. You can stage up to eight attachments. Document workflows support dropping or picking several documents together. Audio accepts one clip. Image and video share one slot. Remove any highlighted extras before running. Click the workflow name for instructions, parsing details and replacement options. Choose the kite or press Ctrl+Enter on Windows or ⌘+Enter on macOS to run. Esc cancels the form.

Drag the short horizontal bar in the input or result toolbar to move the window. While a workflow runs, drag the status area beside **Stop**. In the review popup, drag the status message while waiting or use the top bar when the suggestion appears.

For form workflows that display a result, select **Original input** above the result to bring the same form forward. Select the tilted corner or press Esc to return. You can edit and copy the result separately from the input. **Restore input** brings back the text and attachments from the last successful run. **Run again** uses the current input. Stopping a rerun or encountering an error keeps the previous result. The × on the result returns to the standalone form.

Under **Dashboard → General**, change the interface language and theme or enable launch at sign-in. Workflows launch from the list by default. To add or remove a direct shortcut, open the workflow in the Dashboard, edit **Direct shortcut (optional)**, and select **Save settings**. The built-in **Polish text** workflow also offers writing style and translation settings. With language conversion off, Synumi refines English and leaves other languages as written.

Open a saved workflow to see its adjustable **Workflow parameters**. Built-in workflows stay in the library and their definitions are read-only. For your own workflows, you can ask the Agent to expose settings such as summary length or output format. Choose **Save settings** to use your selected values in future runs.

When creating or editing your own workflow, use the same message box to describe it, request a change, or ask about a failed run. The Agent can preview changes automatically with a suitable sample, then show what it tested. Choose **Publish to list** for the first draft or **Publish update** to replace the version used for normal runs. If you leave with unsaved edits, you can keep editing, save, or discard them.

To change just the name, choose **Rename** beside the workflow title. This edits the draft locally without calling the Agent. The list keeps the published name until you publish the update. A previous test still shows the result from before the rename.

Each message allows up to three accepted draft submissions, including the first draft, and three sample runs. Reads and corrections have separate limits. The Agent can request up to two corrections for invalid replies. A rejected change leaves the last valid draft intact. For a correction, Synumi sends the same model the error and the previous rejected reply, or a relevant excerpt when space is limited. The raw reply stays out of workflow history. Extra requests may use model credits. Choose **Stop** to cancel.

When a new sample run fully succeeds for the current draft, the Agent ends the turn without another model call. An expected result is optional. When provided, it must match. A simulated action or an untested branch counts as partial verification. You can still test the draft manually before publishing.

The diagram sits between the conversation history and the message box. It runs from left to right, with branches at the same stage stacked vertically. The canvas adjusts its height to leave more room for history. Select a node to inspect it, or use **Fit** to see the whole workflow.

To create a workflow with another Agent, give it the complete [Synumi Workflow Skill folder](skills/synumi-workflow/). It can produce a `.synumi` package for **Dashboard → Workflows → Import**. The Dashboard Agent and the Skill share the [workflow specification](skills/synumi-workflow/references/workflow-format.md) and [input catalog](skills/synumi-workflow/references/input-capabilities.json). Synumi embeds them at build time. Use the Skill from the same revision as the app.

Under **Dashboard → Workflows → Data entries**, choose Text, Image, Audio, or Document and select an acquisition method to try it. A workflow's Input script chooses which entries to read. Open **Input configuration → Acquisition diagnostics** to see unmet conditions from the latest input check.

Choose **Data entries → Audio → Microphone** to record and play a local test. Leave the view to discard it. Use **Always open, then enter input** to record in an audio workflow. The form accepts a file or a recording of up to two minutes or 16 MiB, whichever comes first. Recording starts only when you choose **Record audio**. Matching never activates the microphone. Running the workflow may save the audio in history and send it to the selected model.

Choose **Data entries → Document → Choose file** to parse a document locally as soon as you select it. Synumi shows the format, parsing status and a preview of up to 1,000 characters. It reads PDF text by page, DOCX body paragraphs and tables, every visible XLSX worksheet in order, or UTF-8 text. Images and scanned pages have no OCR. Check any warnings about missing content. Selecting a document here does not run a workflow or contact a model.

[Version 8 Input](skills/synumi-workflow/references/scripted-input.md#document-input-version-8) uses `file` as a source and returns a structured `document`. A question stays in `text`. One document stays an object. Multiple form documents are an ordered array of separate parsed objects in the same field. Scripts that inspect individual blocks must account for both shapes. Fixed bindings still select one file. Connect `document` directly from Input to any LLM step that needs the documents. Each connected step sends all parsed documents together to the selected provider in one request, including during full tests. It uses document numbers and omits filenames and paths. Review partial extraction warnings. The combined JSON input limit is 1 MiB. Oversized requests fail without truncation. Generated text may quote documents in history. [Example workflow](skills/synumi-workflow/assets/document-llm/workflow.json) · Older clients without document inference reject packages with these wires.

For existing version 7 file workflows, choose **Always open, then enter input** to pick one file each time, or bind a fixed local file for matching. Use **Choose file and test** to try a new file without changing the binding. [Example workflow](skills/synumi-workflow/assets/document/workflow.json) · [File scripting guide](skills/synumi-workflow/references/workflow-format.md#whole-files-version-7)

A file can be up to 16 MiB. Legacy version 7 scripts can read bytes, decode UTF-8 (up to 1 MiB) or extract PDF text by page, DOCX paragraphs and tables, and XLSX cell ranges locally. The version 7 script API keeps its first-visible-sheet default and stops on incomplete extraction by default. Scripts may use the network, and model steps send their inputs to the selected provider. History can contain derived text and generated files. Choose the original again for a new test.

Choose **Data entries → Image → Take screenshot** and drag to select an area. Release to see the toolbar beside the selection. Crop or annotate in place, then choose **Copy image** or **Save PNG**. If you started from a workflow form, double-click inside the selection or choose **Use this image** to return it to the form. Review the preview before selecting **Run**. Press Esc to cancel the screenshot.

Workflows without model steps can run without a configured model. In forms that display results, PNGs appear in a single scrollable strip above the text. Select a thumbnail to save the original PNG or choose **Save all** and pick a folder. Bulk saves add a number to conflicting names. The [final script](skills/synumi-workflow/references/workflow-format.md#javascript-and-testing) lists the output images in display order alongside non-blank text. Older scripts that only write workspace files still make them available in **Recent runs**, where you can also inspect failed steps.

Ask the Agent to use selected text for a selection-only workflow. For a fixed file, choose **Attach input file** in the workflow conversation and describe when to use it. The Agent binds it to the draft for acquisition testing and freezing.

For workflows that use compatible npm ES modules, choose **Prepare dependencies** after importing and before testing. Synumi installs the versions in the lockfile into its local cache and runs the workflow in QuickJS. [Statistics example with npm dependencies](skills/synumi-workflow/assets/statistics/workflow.json)

Choose **Workplace friendly** under **Refinement style** and select **Save settings** to soften frustration and blame and express feedback in positive, action-oriented language. The style keeps concerns, requests, and deadlines clear.

Choose **Custom style** to describe your preferred wording and tone in up to 1,000 characters, then select **Save settings**. Switching to a preset keeps your description available for next time.

Synumi sends the text it is refining to your configured model provider. Edits you make in the suggestion popup stay on your computer.

## Architecture

| Location | Responsibility |
| --- | --- |
| `frontend/renderer/`, `frontend/workflow-graph/` | WebView interface and workflow canvas. |
| `frontend/src-tauri/` | Desktop host for Windows and macOS, including menus, shortcuts, and Apply. |
| `frontend/platforms/windows/` | Capture, verification and writeback for supported focused Windows inputs. |
| `frontend/platforms/macos/` | Capture, verification and writeback for supported macOS inputs, plus pasteboard and Keychain integration. |
| `backend/src/` | Draft refinement, protected-content validation, model settings and requests. |

Tauri handles refinement in the main executable. Each model request contains the current draft and editing instructions. The app verifies code, inline literals, URLs, paths and Markdown structure before accepting a suggestion. The model preserves the draft's meaning, constraints and certainty.

## Build and test from source

Before building a fork, follow the [artwork replacement instructions](frontend/renderer/ARTWORK.md).

[Windows build and test guide](frontend/README.md#build-and-package) · [macOS build and test guide](frontend/README.macos.md#build-and-package)

## License

The Synumi source code is licensed under the [Apache License 2.0](LICENSE). The Synumi icons and other artwork are copyright 2026 YuAnReL. All rights reserved. See the [artwork copyright notice](NOTICE).
