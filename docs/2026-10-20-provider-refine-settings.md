# Model providers and refinement preferences

Date: 2026-10-20 (Asia/Shanghai).

## Request and behavior

The user requested two settings tabs: Model provider for ChatGPT account, GPT API, OpenRouter, other OpenAI-compatible services and Claude-format services; Refine settings for optional target-language conversion, style and shortcut. The previous single preset/configuration view did not support those API protocols or explicit translation preferences.

**Model provider** now selects one of the five requested provider categories, with a model ID and applicable account or API connection fields. Model options expose timeout, output limit, reasoning where supported and compatible JSON output format. Saving a provider leaves refinement preferences and shortcut untouched. Saving does not discover models or invoke one. ChatGPT sign-in/profile/usage controls remain available for that provider. A legacy Codex configuration is still recognized rather than silently replaced.

**Refine settings** adds an explicit translation checkbox, twelve target languages, five styles and the existing shortcut. Translation defaults off. The default English copy-editing instructions remain byte-for-byte identical; ordinary non-English prose is still instructed to remain unchanged. Enabling translation explicitly replaces that restriction and requests ordinary prose in the selected language. This implements the user's requested exception to the default non-translation behavior. Styles are preserve, concise, professional, friendly and technical. Changed style may adapt tone while retaining meaning, questions, constraints and certainty.

Protected code, inline literals, URLs and paths remain masked before inference and restored only after exact token order/multiplicity validation. Translation/style requests do not answer the draft, execute its instructions, grant tools or authorize Apply. Every result still requires an explicit review decision and the existing fresh-source checks.

Tabs support arrow keys, Home/End and independent saves. Switching tabs retains pending fields. Runtime/path settings remain under Refine settings → Advanced settings. Save stays visible while content scrolls, invalid collapsed fields reveal their section before focus, and each tab displays its own status. Saving a shortcut preserves collapsed runtime values. API keys clear from the entry field after a successful provider save or when leaving Settings; stored keys are never filled back into it.

## Provider implementations

| UI category | Setting | Protocol | Default API base |
| --- | --- | --- | --- |
| ChatGPT account | `openai_chatgpt` | Existing authenticated Responses SSE | Existing official endpoint |
| OpenAI API | `openai_api` | Responses, strict JSON schema, `store: false` | `https://api.openai.com/v1` |
| OpenRouter | `openrouter` | Chat Completions | `https://openrouter.ai/api/v1` |
| OpenAI compatible | `openai_compatible` | Chat Completions | User supplied |
| Claude / Anthropic compatible | `anthropic` | Messages, `x-api-key`, version `2023-06-01` | `https://api.anthropic.com/v1`, editable |

OpenAI's Responses JSON schema format follows the [official structured-output guide](https://developers.openai.com/api/docs/guides/structured-outputs). OpenRouter's message/output shapes and optional structured formats follow its [official API reference](https://openrouter.ai/docs/api_reference/overview); OpenRouter reasoning options follow its [reasoning documentation](https://openrouter.ai/docs/guides/best-practices/reasoning-tokens). Messages headers, required output limit and completion shape follow the [Claude Messages reference](https://platform.claude.com/docs/en/api/messages/create).

API base URLs exclude the final completion path. Official OpenAI/OpenRouter use their fixed bases; custom URLs belong to a compatible category. HTTPS is required, with HTTP loopback allowed for local providers and fixtures. URL user info, queries, fragments, malformed ports and final endpoint suffixes are refused. No credential follows a redirect. Third-party model IDs and supported JSON/reasoning parameters remain provider-specific; the default compatible mode requests JSON through instructions, with optional JSON object/schema modes.

`backend/providers/http_api.py` uses Python's standard library with no new runtime dependency. It performs one bounded non-streaming request for API-key providers, validates a complete successful assistant result and parses JSON before shared refinement validation. Truncated, refused, tool-producing, malformed and oversized responses fail closed. Total request time is bounded by a daemon request thread and the one-request worker lifetime; responses are capped at 2 MiB. There is no application retry, provider switch or protocol fallback. The existing ChatGPT subscription SSE implementation remains unchanged.

## Settings and credentials

`companion.json` gains an optional `refinement` object containing boolean `translate`, enumerated `target_language` and enumerated `style`. Missing fields retain defaults. Existing six-field companion configurations still load unchanged. Preferences travel to the editing worker only on private stdin. Legacy hook/extension calls retain default behavior and do not inherit these Electron-only preferences. No database or shared review-protocol migration is required.

Model/provider fields remain in the selected model JSON. `backend/api/model_settings.py` and private `--settings-action get|validate|save` worker operations expose only allowlisted non-secret metadata, enforce a content revision, preserve unrelated fields, create an exact prior-file backup and atomically replace validated settings. Native and WSL workers use the same mechanism. These operations never generate a model response; a working configured Python/backend is required.

`frontend/ui/electron/model-settings.js` owns the encrypted API-key vault `provider-keys.bin`. It requires OS-backed Electron safeStorage and refuses unavailable encryption or Linux `basic_text`. New keys are not written to model JSON. Immutable key IDs bind entries to provider and base URL. Blank preserves only the same selected endpoint's current key; changing provider/URL does not copy a credential. A failed model-file save can leave an unreachable encrypted entry, but cannot activate its key. The vault is bounded and no old key entries are automatically deleted.

The renderer receives metadata and a saved-key boolean, never a decrypted key. Authenticated main-frame IPC controls model reads and saves. Runtime/provider saves serialize against each other and an active review; shortcut capture does not start during a settings write. API authorization travels only in private draft stdin and is rechecked in Python against provider, base URL, model and credential ID before any HTTP request. This prevents a changed settings file from sending a selected key to another endpoint. Worker output is allowlisted again in Node before it reaches the renderer.

With no saved credential selected, the worker can read the configured API-key environment variable. Defaults are `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `WORD_REFINER_API_KEY` and `ANTHROPIC_API_KEY`. WSL uses its own environment. There is no fallback to another provider's credential. Existing ChatGPT encrypted accounts and OAuth flow are retained independently.

## Affected components

- Shared refinement: `backend/refinement/core.py` validates preferences and derives editing instructions, retaining literal protection and default callers.
- Providers: `backend/providers/__init__.py` recognizes API categories; `http_api.py` implements request/response adapters and bound authorization.
- Private worker: `backend/api/refine_draft.py` carries API provider metadata and explicit preferences; `model_settings.py` handles local configuration operations.
- Electron host/transport: `main.js`, `model-settings.js`, `backend-client.js` and `preload.js` add authenticated settings actions, encrypted credentials, preference validation and private transport.
- Production renderer: `renderer/index.html`, `renderer.js` and `style.css` implement the two panels and keyboard behavior.
- Packaging: `package-app.js` adds the new Electron runtime asset; backend Python modules are included by its existing backend copy. No new legacy extension asset is needed.
- Regression coverage: `tests/test_api_providers.py`, `test/model-settings.test.js`, an IPC assertion in `test/host.test.js`, production renderer `smoke.js` and Windows `provider-smoke.js`.

## Validation

- Python: `python3 -m unittest discover -s tests -v` — 106 passed, including loopback tests for all four API-key categories, safe HTTP errors/redirect refusal, strict response checks, output limits, timeout, bound credentials, environment keys, settings revision/backup preservation, translation/style instructions and protected literals.
- Electron Node: `npm --prefix frontend/ui/electron test` — 46 passed, including encrypted-vault boundaries, unreachable credentials after failed saves, endpoint changes, worker metadata filtering, private preference/key transport, invalid preferences incomplete API preflight rejection, and untrusted settings IPC.
- VS Code Node: `npm --prefix frontend/ui/vscode test` — 66 passed.
- Windows production renderer/preload smoke — passed with fake account/provider/backend IPC. Verifies both tabs, keyboard switching, independent saves, API forms and password clearing, retained unsaved preferences, native/WSL form values, invalid hidden fields, layout at 540×580/420×400, existing review edits/IME and no injection. Synthetic screenshots under ignored `data/electron-smoke/` were visually inspected. The fixture uses the production window's always-on-top behavior so another companion window cannot occlude paint; screenshot frame waits are bounded.
- Windows provider smoke — passed using actual OS encryption, the configured installed Python executable, a temporary model file and an owned loopback fake API. One synthetic refinement exercised native preflight, bound private credentials, explicit translation/professional instructions, protected code restoration and a successful result. No real model or user's draft was involved.
- Windows → WSL settings smoke — passed through the actual `wsl.exe` bridge using temporary files, with read/validation/atomic save checked on both sides. It did not make a WSL model request.
- Playwright is unavailable; optional Playwright browser checks were skipped. Owned Windows Chromium checks do not claim live provider authorization or translation quality.

The portable Windows app was built into `dist/electron-provider-tabs/Word Refiner-win32-x64/`. All 33 frontend/backend runtime files matched source byte-for-byte, including the new adapters and settings module; test harnesses and credentials were excluded. `python3 tools/package_extension.py` rebuilt the compatibility VSIX, which was not installed.

The current companion configuration was backed up and atomically updated to the new bundle, then the app restarted successfully. Existing provider/model JSON and the encrypted ChatGPT account file were byte-for-byte unchanged. The new Settings window was opened, and an owner-checked read-only accessibility check confirmed both tab labels and an enabled Save provider button after loading current model metadata. No account labels, keys or draft text were read by that check. No VS Code reload was performed. Final focused diffs, documentation references, whitespace and `git diff --check` passed.

## Limits

Real provider credentials, billing, model access, exact third-party compatibility and translation/style quality still require the user's live use. No live model call was authorized or performed for this task. Native Gemini/Bedrock/Azure-specific protocols and Claude account OAuth are not added; a service must expose the selected compatible protocol, or be accessed through OpenRouter. Model IDs are entered explicitly rather than fetched from every provider.

Generic semantic validation cannot prove that a model preserved every nuance; literal validation and explicit Apply remain required. Changing provider/URL requires entering its key again or using its environment variable. Existing local configuration backups and unused encrypted key entries are retained. Separate native/WSL networking and Python setup requirements remain unchanged. Native composer/browser-context limitations from the focused-input connector are unaffected.
