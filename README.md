# Word Refiner

Word Refiner improves English drafts while preserving meaning, code and literal content. Its frontend is a standalone Electron input companion.

On Windows, focus a text input and press **Ctrl+Alt+R**. Edit the suggestion in the floating box and click the kite button on the right (**Apply refinement**) to update the original input. To keep your draft, press **Esc** with the review focused. Send from the original application when ready. Ordinary Enter/Send is not intercepted.

The Windows connector supports standard editable text controls exposed through public accessibility APIs, including browser forms and plain contenteditable regions. Codex in Windows VS Code uses a specialized profile with conversation and attachment checks. Passwords, read-only fields, embedded objects and controls without verified editing access are refused. Individual applications still need validation; macOS and Linux input connectors remain planned. See [focused input support](docs/2026-10-18-focused-inputs.md).

## Run and configure

For source development, use Node.js 22.12+ and Python 3.10+. Run Electron on the machine where you type; use a Windows terminal for native Windows input access.

The [Tauri migration preview](frontend/ui/tauri/README.md) is a separate Windows development target for testing the shortcut and review flow.

```sh
npm --prefix frontend/ui/electron ci
npm --prefix frontend/ui/electron start
```

Portable Windows builds include Electron and do not need Node.js. Python remains an external prerequisite. The app opens Settings on first launch and stays in the tray. See the [Electron guide](frontend/ui/electron/README.md) for native Python, WSL backend setup and portable packaging.

Settings has two tabs:

- **Model provider**: ChatGPT account, official OpenAI API, OpenRouter, OpenAI-compatible services, or Claude/Anthropic-compatible services. Select the model and applicable connection details; **Save provider** writes only provider settings. API keys and subscription credentials stay encrypted in OS-backed storage. Saving provider settings does not generate a refinement.
- **General**: Startup appears first, followed by optional target-language conversion, style, shortcut and collapsed advanced runtime settings. Translation is off by default, preserving non-English prose. The Windows startup switch saves immediately and is off by default; a configured app starts in the tray after sign-in. **Save general settings** saves refinement preferences and the shortcut.

See [provider and refinement settings](docs/2026-10-20-provider-refine-settings.md) and [automatic startup](docs/2026-10-25-start-at-login.md). Model/API access depends on the selected provider and account.

If your settings used Codex CLI for refinement, open **Model provider**, select ChatGPT account or an API provider, and choose **Save provider**. The settings screen offers ChatGPT account as a starting point and backs up your previous file when you save. See [Codex provider removal](docs/2026-11-17-remove-codex-refinement-provider.md).

Manual edits to a suggestion stay local and require an explicit Apply. Switching to another window hides and retains a pending review until its original five-minute expiry. Returning to the original window restores it only after the input, text and context are verified. A changed draft needs a fresh refinement. See [editable suggestions](docs/2026-10-18-editable-refinement.md) and [window switching](docs/2026-10-18-window-switch-review-ux.md).

## Architecture

| Location | Responsibility |
| --- | --- |
| `frontend/ui/electron/` | Tray, settings, shortcut, floating review and explicit Apply lifecycle. |
| `frontend/platforms/windows/` | Native focused-input capture, verification and writing, including the specialized Codex profile. |
| `frontend/shared/json-process.js` | Bounded private JSON process transport. |
| `backend/api/refine_draft.py` and `backend/api/model_settings.py` | Draft refinement, local prerequisite checks and model settings. |
| `backend/refinement/` and `backend/providers/` | Protected-content validation, editing instructions and isolated provider calls. |
| `backend/storage/`, `backend/reviews/` | Preserved history, stored suggestions and legacy approval persistence. |
| `frontend/adapters/codex/`, `hooks/`, `contracts/` | Preserved Codex hook/app-server compatibility entry points and review metadata. |
| `backend/api/review-server.js`, `frontend/shared/review_client.py` | Shared authenticated legacy review transport; a separate host must supply the explicit review decision callback. |

Electron sends drafts privately to its Python worker, either natively or through the configured WSL bridge. Editing requests are isolated from the repository, tools and parent conversation. Protected code, inline literals, URLs, paths and Markdown structure are validated before a suggestion is accepted. The editing model must not answer or execute the draft, invent details or change its constraints or certainty. Translation is requested only when explicitly enabled in General.

The Word Refiner VS Code extension, its webviews and private Codex UI patch have been removed from this repository. Electron requires no Word Refiner extension or submit-time hook. The specialized native Codex connector remains available. See [extension retirement](docs/2026-10-25-remove-vscode-extension.md) for the removed components and compatibility boundaries.

## Preserved compatibility and history

The existing launchers remain available:

```sh
python3 hooks/word_refiner.py --help
python3 -m hooks.word_refiner --help
python3 hooks/codex_adapter.py --version
```

Legacy hook/capture and app-server code remain for compatibility, with their CLI arguments and history schema preserved. A submission requiring review still blocks if no compatible review service is available; Electron does not host that submit-time review UI. The adapter forwards backend responses unchanged. If you still use the legacy adapter, it locates the native Codex executable for forwarding; `codex_path` is an optional override for that adapter. For legacy submit-time refinement, configure an API provider with its key in the hook or adapter process environment.

Keep `"interaction_mode": "shortcut"` in the project model settings when using Electron so an old registered hook or adapter does not request another review. Existing external installations are separate from repository source removal. Follow the [legacy cleanup record](docs/2026-10-18-legacy-plugin-cleanup.md) when migrating an old installation; removing files here does not restore installed-client patches or editor settings.

Captured messages remain under ignored `data/`. Existing history can be inspected locally:

```sh
python3 hooks/word_refiner.py messages
python3 hooks/word_refiner.py messages --limit 100 --session YOUR_SESSION_ID
```

Debug capture remains explicitly opt-in through the legacy `debug` setting. Captured drafts, debug snapshots, credentials, databases and generated packages must stay out of commits.

## Validate and package

Run from the repository root:

```sh
python3 -m unittest discover -s tests -v
npm --prefix frontend/ui/electron test
node --test tests/review-server.test.js
```

Tests use synthetic drafts, fake providers, temporary databases and loopback services. Shared review transport tests run independently of VS Code. For the production renderer/preload smoke test, run the following on a machine with a native Electron runtime:

```sh
npm --prefix frontend/ui/electron run test:ui
npm --prefix frontend/ui/electron run package -- win32 x64
```

Packaging creates a portable directory under `dist/electron/`; use `--out-name NAME` for an isolated build directory. See the [Electron build guide](frontend/ui/electron/README.md#validation-and-portable-builds) for cached-runtime checksum checks and supported targets. No VSIX is produced.

The [split Review design](prototypes/review-card/split-review.html) is the approved visual reference for the current popup. The dated files in `docs/` record earlier experiments and implementations. Commands and paths in those historical reports can describe components that have since been retired. The [review-card prototype](prototypes/review-card/README.md) also records the earlier design.
