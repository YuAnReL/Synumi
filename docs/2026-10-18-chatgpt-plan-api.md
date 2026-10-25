# Direct refinement using a ChatGPT plan

Date: 2026-10-18

## Problem and scope

The user requested direct API refinement after a synthetic Codex CLI profile took 16.89 seconds: approximately 4.23 seconds before turn processing, 8.23 seconds through the complete assistant reply, and 4.11 seconds after that reply before process exit. The input usage was 9,663 tokens for a short draft. These observations motivate removing the coding runtime and its built-in instructions; they do not establish the latency of the replacement.

The requested authentication is an existing OpenAI subscription. The official [Sign in with ChatGPT overview](https://developers.openai.com/siwc/token-sharing-open-source) and [desktop rewrite example](https://developers.openai.com/cookbook/articles/sign-in-with-chatgpt) document eligible Plus/Pro plan usage for local personal and open-source applications. Word Refiner therefore implements an independent OAuth connection and calls the public Responses API. It does not import Codex authentication or depend on an API key. Eligibility remains account-specific; the user completed the browser connection during this task, as recorded under Local rollout.

## Resulting behavior

- New Electron installations create `openai_chatgpt` model settings with `gpt-6-luna`, reasoning `none`, and a 60-second timeout. The [model reference](https://developers.openai.com/api/docs/models/gpt-6-luna) supports `none` for direct calls. Existing provider files remain unchanged until the user selects the new provider.
- Settings offers **Continue with ChatGPT**, saved connections, **Sign out**, **Manage usage**, and **Use GPT-6 Luna**. Sign-in opens the system browser for account/workspace selection and explicit permission to use the ChatGPT plan. Connecting, checking prerequisites, selecting a model, and building the application do not generate model responses.
- **Use GPT-6 Luna** discovers the selected connection's available models, backs up the saved native model file, and atomically selects the new provider/model/effort. It preserves unrelated fields and removes the obsolete `codex_path`. WSL users edit their selected provider file explicitly.
- Refinement sends only the dedicated copy-editing instructions, a protected draft, and the output schema. It has no coding-agent context, repository files, parent conversation, tools, or Codex child process. A completed API result still passes the existing JSON, size, and protected-literal checks before the review card appears.
- Apply remains explicit, including unchanged results. Failures, cancellation, and incomplete streams do not apply or send text. There is no automatic fallback to Codex or retry of a model request.

## Authentication and storage

`frontend/ui/electron/chatgpt-account.js` implements the [registration contract](https://developers.openai.com/siwc/token-sharing-open-source/sign-in) using Node built-ins and Electron's network and storage APIs. A stable UUID host identifier is stored separately from credentials. Each attempt uses fresh state, nonce, and an S256 PKCE challenge, with a bounded HTTP callback listener on `127.0.0.1` and a fixed callback path. Invalid state and duplicate callback parameters cannot exchange a code.

First registration uses the dynamic entrypoint, then retains the issued client ID before exchanging the authorization code. Reauthorization reuses that registration. The ID-token signature is checked against OpenAI's discovered JWKS, with an RS256 allowlist, issuer/audience/expiry/nonce checks, and identity matching for reconnects. The token response's granted scopes determine whether plan usage is enabled. Identity-only sign-in cannot authorize refinement.

Connections remain separate by registration and verified identity; display email is not the identity key. The main process encrypts credential records with Electron `safeStorage`, writes them atomically, and guards against concurrent file changes. Missing OS encryption and the Linux plaintext fallback are rejected. A persistence failure makes the in-memory connection unusable. The renderer receives only labels, connection IDs, and status. Tokens and authorization URLs are excluded from diagnostics.

Following [accounts and sessions](https://developers.openai.com/siwc/token-sharing-open-source/profiles-and-sessions), operations serialize token renewal, persist rotating tokens together, and reuse registrations after sign-out. Logout attempts revocation through the discovered endpoint before clearing tokens. If revocation cannot be confirmed, the UI directs the user to disconnect the app in ChatGPT settings. A failed logout does not claim remote revocation.

Electron's `net.fetch` uses its native networking stack for OAuth and model discovery. The Python HTTP provider uses the standard library's proxy handler, including static Windows proxy discovery. No system proxy setting is modified.

## Backend and private worker transport

`backend/providers/openai_chatgpt.py` follows the [inference contract](https://developers.openai.com/siwc/token-sharing-open-source/models-and-inference) and [preview limitations](https://developers.openai.com/siwc/token-sharing-open-source/preview-limitations): public `https://api.openai.com/v1/responses`, `store: false`, `stream: true`, and an input array. Unsupported preview parameters are omitted. The provider requests a strict JSON schema and reasoning `none` by default.

The private draft-worker request accepts an optional `authorization` object containing only an access token. Electron supplies it only for the selected subscription provider, after checking the active connection and model availability. It travels over process stdin for native and WSL workers, never command arguments or history. No credential file is copied into WSL. The local prerequisite check reads no draft and performs no external request.

The response parser accepts a terminal `response.completed` event and one completed assistant text response. Refusals, unexpected tool output, truncated streams, invalid JSON, and protected-content changes fail closed. HTTP redirects are refused so bearer credentials cannot follow another endpoint. The stream is size-bounded, and a whole-request deadline bounds a slow stream; the one-request worker exits after returning. HTTP authentication, access, and usage-limit failures become allowlisted user-facing reason codes. Raw response bodies and credentials are never shown.

## Compatibility and deployment

The existing `codex` provider and implicit legacy provider default remain supported, preserving compatibility launchers and existing configurations. The subscription provider currently relies on Electron's account manager; compatibility hooks and the old VS Code integration do not automatically gain its credentials. No database migration, review-protocol version change, installed-client patch, hook registration, or Codex global setting is required.

The Electron runtime asset list includes the new account module; its existing backend staging includes the new Python provider. No runtime dependency was added. A different portable build must also use its corresponding backend folder, rather than an older saved `resources/app` path. Existing user data and provider settings are retained, and switching to the subscription provider requires the explicit Settings action after sign-in.

## Validation and limits

Completed offline checks:

- Python suite: 87 tests passed, including eight direct-provider tests using synthetic inputs and loopback HTTP.
- Electron Node suite: 27 tests passed, including OAuth/JWT validation, permission separation, account isolation, refresh rotation, logout, protected storage, IPC checks, and private credential transport.
- The same 27 Electron Node tests also passed with the native Windows Electron runtime in Node mode.
- VS Code compatibility Node suite: 66 tests passed.
- Native Windows Python: 29 provider, refinement, and worker tests passed.
- Native Windows Electron renderer smoke passed, including synthetic connection controls, literal rendering, Apply behavior, backend settings, and draft cleanup.
- Native Windows Electron `safeStorage` encrypted and restored synthetic credentials successfully, with no browser or network request.
- `python3 tools/package_extension.py` built the compatibility VSIX without installing it. The Windows Electron package was built under `dist/electron-chatgpt-api/` using the existing pinned, checksum-verified Electron ZIP. Relevant bundled source files match the tested source byte for byte; credentials, project settings, and history are excluded.
- The actual packaged backend passed native prerequisite checks. A synthetic unsigned refinement was blocked with `model_auth_required` before any external request.
- `git diff --check`, focused changes against the pre-task source snapshot, and local documentation links were reviewed.

The WSL Electron smoke command cannot start because `libnspr4.so` is unavailable; the native Windows renderer check above covers the actual target platform. The optional VS Code Playwright browser suite could not run because Playwright is absent. No dependencies were installed to bypass those limits.

No new real model request or real composer capture/write was performed by the coding agent for this change. The user completed browser sign-in and the provider selection in the app. Synthetic tests and successful setup do not prove production refinement behavior or a speed improvement; a separately authorized live synthetic model comparison remains necessary for those claims.

## Local rollout

The running companion was switched from the prior portable build to `dist/electron-chatgpt-api/`, and its native backend folder was updated to the new build's `resources/app`. The prior companion configuration was backed up before an atomic, concurrent-change-guarded replacement. The new executable path and backend selection were verified after startup, and the existing second-instance handler was used to request Settings.

The saved provider file was verified unchanged during the executable rollout. The user then reported completing **Continue with ChatGPT** and **Use GPT-6 Luna**. A read-only check confirmed `provider: openai_chatgpt`, `model: gpt-6-luna`, `model_reasoning_effort: none`, the existing 60-second timeout, the current packaged backend folder, and the presence of the encrypted connection and stable host records. The model-selection action checks the selected connection's catalog before writing these settings. No model invocation is needed for these setup steps.
