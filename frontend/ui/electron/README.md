# Electron input companion

This is the selected frontend for Word Refiner. It runs independently of VS Code, registers a refinement shortcut, and opens a floating review card near your focused input. It reuses the Python backend. There is no separate drafting box.

On Windows, focus an editable text input, press **Ctrl+Alt+R**, review the suggestion, and choose **Apply refinement**, **Keep original**, or **Cancel**. Apply updates that original input. **Send it yourself from its app when ready.** Enter and Send are not intercepted, so you can send without using Word Refiner. The shortcut remains configurable.

The suggested wording is an editable text box. Make any final changes there, then choose **Apply refinement** or press **Ctrl+Enter** (**Cmd+Enter** on macOS). Plain Enter adds a new line. Manual edits stay local, survive hiding and restoring the same review, and do not call the model again. Empty text cannot be applied; the existing 128 KiB limit also applies to edits. Keep original and Cancel leave the source draft unchanged. See [editable refinement notes](../../../docs/2026-10-18-editable-refinement.md).

Switching to another window hides the card and keeps the pending refinement for up to its original five-minute expiry. An in-progress model request continues once. Return to the original application window to restore the same review after its input text, context, and destination are verified again. Finishing or restoring a suggestion does not take keyboard focus. Changes or expiry while hidden quietly end the old review; press the shortcut for a fresh review. Only one review is pending at a time, and a hidden review cannot apply text.

The Windows connector supports focused standard text controls that expose verified reading and whole-value writing through UI Automation or standard native Edit messages, including native text boxes, webpage inputs/textareas, and plain contenteditable regions. Codex in Windows VS Code, including WSL/SSH windows, uses its existing specialized profile. Other applications use the generic focused-input profile and need application-specific validation; this is not a guarantee for every custom editor. Passwords, read-only fields, embedded attachments/links/widgets, inaccessible controls, and overly complex surrounding views are refused before inference. Word Refiner's own window is excluded. No clipboard or simulated typing fallback is used. See [focused input support](../../../docs/2026-10-18-focused-inputs.md).

Electron must run on Windows for native input access. The remote coding workspace does not need this app installed. macOS and Linux input connectors remain unimplemented. Electron's cross-platform window support does not establish input access on those platforms.

## Run from source

Requires Node.js 22.12+ for development, and Python 3.10+ wherever the backend runs. For refinement, connect a ChatGPT account or configure an API provider in Settings. The legacy `codex` provider can still use an authenticated Codex runtime on PATH, discovered in a VS Code installation, or selected by `codex_path`. No Word Refiner VS Code extension is required. Portable builds include Electron and do not require Node.js.

```sh
npm --prefix frontend/ui/electron ci
npm --prefix frontend/ui/electron start
```

Run those commands on the machine where you type prompts. For a Windows composer, use a **Windows terminal** in the Windows checkout; running Linux Electron in WSLg does not provide a native Windows companion window. The same checkout can keep its Python backend in WSL.

The app opens **Settings** on first launch and then stays in the tray. Automatic startup is off by default. The tray menu provides Settings, usage instructions, and Quit. Closing the card cancels the review and keeps the app running. Settings are stored in Electron's user-data directory as `companion.json`; the default model file is `provider.json` in the same directory. The app does not modify Codex settings or install hooks.

Settings has two tabs. **Model provider** selects **ChatGPT account**, **OpenAI API**, **OpenRouter**, **OpenAI compatible**, or **Claude / Anthropic compatible**, with model ID and the relevant account, Base URL and API key controls. **Save provider** writes only model/provider settings. It does not change the shortcut or refinement preferences. A working Python/backend setup is needed to load and save the model file, for native and WSL configurations alike. Existing legacy Codex configurations remain recognized.

**General** controls optional target-language conversion, style and shortcut. Translation is off by default: English is refined and non-English prose is retained. Enable it to translate ordinary prose into one of the twelve target languages; code, inline literals, links and paths stay protected. Styles are Keep original tone, Concise, Professional, Friendly and Technical. Meaning, questions, constraints and certainty must remain unchanged. **Save general settings** saves these preferences and the shortcut, leaving the provider unchanged. Tabs retain pending edits while switching, and Save remains visible while content scrolls.

In the packaged Windows app, **General → Startup → Start Word Refiner when I sign in** enables or removes this user's Word Refiner startup entry. Startup is the first section in General. This switch saves immediately and independently of the other settings. A configured app starts quietly in the tray after Windows sign-in; setup errors can still request attention. Opening Settings reads the current system state, including changes in Windows Startup apps, and never enables startup by itself. Development runs and other operating systems show an unavailable switch. Keep the portable app in its chosen folder: after moving it or changing build folders, enable startup again from the new build to update the executable path. See [automatic startup](../../../docs/2026-10-25-start-at-login.md).

Under **General → Advanced settings**, the runtime, Python, backend folder, model file and WSL distribution remain available, with Open model settings file and Check backend. Closed controls keep their values; required invalid fields reveal their section before receiving focus. See [provider and refinement settings](../../../docs/2026-10-20-provider-refine-settings.md).

Under **General → Advanced settings**, use **Check backend** to test the settings currently shown, including edits you have not saved. It verifies Python 3.10+, that the selected folder contains the current backend worker, that the model-settings file exists and is valid, and that the selected provider can be configured locally (including runtime discovery for the legacy Codex provider). It does not read a composer draft or call the model. A successful check confirms local prerequisites; account authorization, model access, and response validity are checked separately. The ChatGPT connection controls perform browser sign-in and model discovery, without generating a refinement. Save settings to use an edited configuration.

### Native backend

Under **General → Advanced settings**, choose **On this machine**. The default backend folder contains the bundled `backend/` directory. Set the Python executable and an absolute model-settings filename. **Open model settings file** opens the saved filename in your system editor. For example:

```json
{
  "provider": "openai_chatgpt",
  "model": "gpt-6-luna",
  "model_reasoning_effort": "none",
  "timeout_seconds": 60
}
```

In Settings, choose **Continue with ChatGPT**, then sign in and allow Word Refiner to use your ChatGPT plan in the system browser. This is an independent Word Refiner connection; no Codex credentials are imported. Eligible Plus/Pro subscriptions can authorize direct Responses API requests through [Sign in with ChatGPT](https://developers.openai.com/siwc/token-sharing-open-source). The account and app share your plan's existing limits. **Manage usage** opens ChatGPT usage settings.

In **Model provider**, choose **ChatGPT account**, set the model to `gpt-6-luna` and Reasoning to **Off** under Model options, then choose **Save provider**. Existing configurations are retained until explicitly saved. Saving performs no inference or remote model discovery; authorization and model access are checked when refining. New installations keep this model and reasoning default. The old Use GPT-6 Luna IPC action remains for compatibility but is no longer the main settings flow.

Select a saved connection or choose **Add a connection** before signing in to another account/workspace. Connections remain distinct even when their email addresses match. **Sign out** attempts remote session revocation, then clears local credentials while retaining the registration for reconnecting; unconfirmed remote revocation is reported. Closing Settings or choosing **Cancel sign-in** stops an unfinished login.

The main process stores tokens encrypted with Electron `safeStorage` in `chatgpt-accounts.bin` under user data; it refuses unavailable encryption and the Linux `basic_text` fallback. A separate `chatgpt-host.json` holds a stable, non-secret installation ID. Neither file belongs in the repository. Tokens are renewed near expiry. The renderer receives connection labels and status only. A short-lived access token reaches the selected Python worker through its private stdin, and is never included in command arguments, refinement output, or history. WSL workers use the same private transport without copying a credential file into WSL.

For the ChatGPT account provider, requests go directly to `https://api.openai.com/v1/responses` with `store: false`, `stream: true`, dedicated editing instructions, and the protected draft. They have no repository context, parent conversation, tools, or Codex process. A terminal successful response and all existing content checks are required before displaying the suggestion. The card continues to require an explicit Apply decision. API, authorization, limit, timeout, and malformed-output failures leave the draft unchanged. No automatic provider fallback or model retry occurs. HTTP responses are bounded in size and total request time; redirects are refused.

Some subscription streams leave the terminal response's output array empty. Word Refiner retains completed output items from the same response and validates them after terminal success. Unfinished, conflicting, or mismatched items are rejected; text deltas alone never become suggestions. See the [completed stream item fix](../../../docs/2026-10-18-completed-stream-items.md).

The legacy provider remains available by setting `"provider": "codex"`. Its optional `model`, `model_reasoning_effort`, and `codex_path` retain their previous behavior and defaults. For that provider, select a model and effort supported by the runtime; the inspected Windows client advertises `gpt-6-luna` with `low`. Codex sign-in remains independent of the ChatGPT connection above.

For native Windows model calls, the backend passes the enabled static Windows HTTP/HTTPS proxy to the model process when no `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, or `NO_PROXY` environment variable is supplied. Existing variables, including lowercase names and empty values, take precedence. This only changes the child process environment; it does not save proxy addresses or change Windows settings. PAC scripts, automatic proxy discovery, and Windows proxy bypass-list patterns are not translated; use explicit proxy environment variables when those are needed. WSL continues using its own environment. See the [LLM connection diagnosis](../../../docs/2026-10-18-electron-llm-proxy.md).

On Windows, a `python.exe` entry in `WindowsApps` may be a Microsoft Store alias rather than an installed interpreter. If **Check backend** reports that Python could not start, select an installed Python executable or use the WSL backend below. Moving to a new portable build also requires the native Backend folder to point to that build's `resources/app` directory if it still points to an older package.

You can install native Python with [uv](https://docs.astral.sh/uv/guides/install-python/). In a Windows terminal, run:

```powershell
uv python install 3.12 --no-bin --no-registry
uv python find 3.12 --managed-python --no-python-downloads
```

Use the returned absolute `python.exe` path in **Python executable**, select **On this machine**, and press **Check backend** before saving. Use the full path to `uv.exe` if uv is not on PATH. The [`--no-bin` and `--no-registry` options](https://docs.astral.sh/uv/reference/cli/#uv-python-install) keep this installation from adding Python launcher executables or Windows registry entries. Word Refiner starts the selected interpreter directly; uv does not need to run for each refinement.

### Windows UI with a WSL backend

Under **General → Advanced settings**, choose **Windows → WSL** and enter the backend's Linux paths:

| Setting | Example for this checkout |
| --- | --- |
| Python executable | `python3` |
| Backend folder | `/mnt/d/word-refiner` |
| Model settings file | `/mnt/d/word-refiner/word-refiner-settings.json` |
| WSL distribution | Your installed distribution name, from `wsl.exe --list --quiet` |

The Windows app uses `wsl.exe --distribution … --cd … --exec python3 -m backend.api.refine_draft …`. Draft text goes through private standard input, rather than command arguments. The legacy Codex editing provider uses the selected WSL runtime and its sign-in. Model provider can read, validate and atomically save the selected WSL model file through private worker I/O. Save runtime/path changes in General first, then reopen Settings to load that file. Credentials remain encrypted in the Windows companion and reach a WSL editing worker only through private stdin. Codex's coding project can be elsewhere.

Press **Check backend** and then **Save general settings**. Refinement also checks these prerequisites before handing a draft to the worker. Setup and model failures show fixed messages for missing Python, missing settings, invalid settings, a missing editing runtime, model timeouts, or invalid output; raw process logs and credentials are never shown in the card.

### API providers

For API providers, enter a model ID and API key in **Model provider**. OpenAI API and OpenRouter have fixed official base URLs; use **OpenAI compatible** for another Chat Completions endpoint, or **Claude / Anthropic compatible** for a Messages endpoint. Base URL is the API prefix, such as a URL ending in `/v1`, without `/chat/completions`, `/responses` or `/messages`. HTTPS is required except HTTP loopback for a local server.

API keys are encrypted with OS-backed `safeStorage` in `provider-keys.bin`. Saved keys are not returned to the renderer or stored as plain text in model JSON. Blank keeps a key only for the same saved provider and URL. Changing either requires a new key or its configured environment variable; credentials are never reused automatically across endpoints. Default variables are `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `WORD_REFINER_API_KEY` and `ANTHROPIC_API_KEY`, read by the selected native/WSL worker when no saved credential is selected. API key variable can be changed under Model options. Keep keys out of chat.

OpenAI API uses Responses with strict JSON schema. OpenRouter and other OpenAI-compatible providers use Chat Completions; choose Prompted JSON, JSON object or JSON schema under Model options according to model support. Claude-compatible providers use Messages with `x-api-key`. Model options include reasoning where supported, a 1–120 second timeout and output token limit. Compatible providers/models must produce the requested JSON and a complete successful response. Truncation, refusal, tools, protected-token changes and malformed output are rejected. There are no automatic retries or protocol/provider fallbacks. API subscriptions, billing, model availability and third-party compatibility need validation with your own account.

### Existing submit-time prototype

Before switching, disable the old direct-refinement integration using **Word Refiner: Disable Direct Refinement** in its existing VS Code extension, then reload the editor. For an existing Word Refiner hook, set `"interaction_mode": "shortcut"` in its project `word-refiner-settings.json`, or disable that hook in Codex. Otherwise the old integration may review again when you send. Remove an old Word Refiner shortcut binding if it competes for Ctrl+Alt+R, or choose another shortcut in the Electron settings.

The Electron app does not restore old executable overrides or installed UI patches automatically. Fresh installations require neither. The Word Refiner VS Code extension, private Codex UI patch, extension renderer and VSIX packager have been removed from this repository. Hook/app-server compatibility launchers and shared history/review transport remain; the retained legacy review server needs a separately supplied decision callback. A review-required submission still blocks when no compatible service is available. See [extension retirement](../../../docs/2026-10-25-remove-vscode-extension.md). The cleanup instructions here refer to an existing external installation, not an extension shipped with this app.

When keeping only Electron, uninstall **Word Refiner Message Review** from the VS Code environment where it was installed after disabling direct refinement, then reload that window to release the loaded extension and adapter. Disable Direct Refinement restores the saved Codex executable setting and restores a verified UI patch. Uninstalling the extension alone does not perform that restoration. Keep the project's `interaction_mode` set to `shortcut` so any remaining compatibility hook or already-running adapter passes new submissions through without capture or a second review. Existing pending reviews still need an explicit decision or cancellation. See the [legacy integration cleanup](../../../docs/2026-10-18-legacy-plugin-cleanup.md).

## Validation and portable builds

```sh
npm --prefix frontend/ui/electron test
npm --prefix frontend/ui/electron run test:ui
npm --prefix frontend/ui/electron run package -- win32 x64
```

The UI smoke test opens only this app's renderer with synthetic text. It registers no global shortcuts, reads no other application, edits no real draft, and calls no model. A synthetic card screenshot goes to ignored `data/electron-smoke/card.png`.

Packaging stages an explicit runtime file list, shared Python backend, and Windows connector. It excludes project settings, credentials, prompt history, tests, and development dependencies. Output is a portable directory under `dist/electron/`. On Windows, run **Word Refiner.exe** in that directory. Python remains an external prerequisite; the optional legacy Codex runtime is also external; installers, signing, notarization, automatic updates, and other native connectors are future work. Supported packaging target names are `win32`, `darwin`, and `linux`; building a target does not verify its composer integration.

For a repeat build, append `--overwrite` to replace that generated target directory. Without it, an existing output is preserved.

Use `--out-name electron-review-fix` to build into a separate `dist/electron-review-fix/` directory while another build is running. Quit the existing app from its tray menu before launching a different build; its single-instance lock otherwise keeps the existing process active. Backend and model settings are preserved in user data.

For restricted build networks, set `WORD_REFINER_ELECTRON_ZIP_DIR` to a directory containing the matching official Electron release ZIP. The build verifies its SHA-256 against the pinned npm package's published checksum before using it.

The review expires after five minutes, including time spent hidden. Polling, verification on return, and a final Apply check invalidate a changed draft, destination, or input context. A different foreground window temporarily hides the card; it cannot authorize a write. The foreground observer carries only window/process identities and does not read draft text. Composer polling pauses while that observer reports the user is away. The generic profile binds the process start time, exact window, input runtime-ID ancestry, writer, original text, and a bounded digest of the input's local context. It checks document identity and the URL exposed by accessibility, ancestor groups, direct headings, and nearby controls in the closest accessible group or pane. A field directly under the document binds direct semantic peers. Unrelated page regions, presentation classes, and recreated peer identifiers do not invalidate review. Local attachment and selection-item metadata changes still do; specialized Codex checks retain their existing streaming, conversation and attachment rules. Browser accessibility can retain the initial URL during same-document navigation, so generic checks cannot guarantee detection of every conversation switch that reuses an unchanged input and context. See the [browser context fix](../../../docs/2026-10-18-browser-input-context.md). Write failures never trigger an automatic retry; uncertain readback asks you to check the input. Foreground restoration after an explicit Apply is best effort; if necessary, click the original input. Windows UI Automation does not offer an atomic compare-and-set or a universal conversation ID, so these checks reduce races rather than eliminate them. See the [window-switch UX](../../../docs/2026-10-18-window-switch-review-ux.md).

Clicking the editable result may move focus from the original app to its review card during a periodic draft check. Verification accepts either the original window or that exact review window with its verified process identity, so this transition does not hide the card. Other windows still suspend the review. See the [review editor focus fix](../../../docs/2026-10-18-review-editor-focus.md).

On the first capture, Chromium may still be initializing its accessibility tree. If no matching input is visible yet, the connector retries discovery for up to 750 ms in the same foreground window. It still requires exactly one matching, focused input; ambiguous inputs and window changes are refused. Capture errors distinguish focus, unsupported layouts, unavailable accessibility, empty drafts, and the 128 KiB size limit. A capture failure does not start the model. See the [capture initialization fix](../../../docs/2026-10-18-composer-capture-initialization.md).

See the [false-cancellation fix](../../../docs/2026-10-11-companion-review-cancellation.md) for the reproduced bug and native regression checks.

See the [backend setup fix](../../../docs/2026-10-11-companion-backend-setup.md) for the Windows Python alias diagnosis and prerequisite-check contract.

See [implementation notes](../../../docs/2026-10-11-electron-companion.md) for architecture and validation status.

See the [direct ChatGPT plan implementation](../../../docs/2026-10-18-chatgpt-plan-api.md) for authentication, migration, and validation details.
