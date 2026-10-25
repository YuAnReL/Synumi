# Electron input companion

Date: 2026-10-11

The user selected a standalone Electron app after accepting explicit shortcut refinement. The earlier shortcut implementation ran inside a VS Code extension, which was the wrong application host for this requirement. This change adds the standalone frontend while retaining the legacy integrations and shared backend.

Follow-up: the first live user test exposed a false cancellation. The [review-cancellation fix](2026-10-11-companion-review-cancellation.md) narrows the public context fingerprint, binds the captured HWND directly, and records additional native regression validation.

## Behavior

Launch Word Refiner on the machine where prompts are typed. Configure its backend once, leave it in the tray, and press the refinement shortcut while focused in the existing Codex input. Capture happens before the app opens its card. The card appears above the captured composer when screen space permits, otherwise below it, clamped to the display work area.

The card displays suggested wording and an expandable original. **Apply refinement** changes the same composer; **Keep original** and **Cancel** leave it unchanged. All suggestions require a decision, including unchanged text. There is no separate draft editor, clipboard flow, automatic Send, Enter interception, app-server requirement, or installed-client patch in the Electron flow.

The implemented native connector supports Codex in **Windows VS Code**. The VS Code window may use a local, WSL, or SSH coding workspace; the companion still runs on Windows. Electron hosts on macOS and Linux are not evidence that their composers are supported. Those native connectors, Codex desktop, Codex CLI, and Claude Code remain future work.

## Components

| Component | Responsibility |
| --- | --- |
| `frontend/ui/electron/main.js` | Single-instance app, tray, global shortcut, trusted IPC, configuration, floating window, and native/worker orchestration. |
| `frontend/ui/electron/session.js` | Capture/review/apply lifecycle, one active draft, explicit single-use decision, expiry, polling, final verification, and uncertain-write handling. |
| `frontend/ui/electron/backend-client.js` | Backend execution configuration and bounded response validation. Launch native Python or the selected WSL distribution through private process input/output. |
| `frontend/ui/electron/preload.js` and `renderer/` | Small allowlisted renderer bridge and external review card. Prompt text is inserted through `textContent`. |
| `frontend/ui/electron/window-policy.js` | Sender/frame validation, isolated/sandboxed window preferences, Windows native companion identity, and card positioning. |
| `frontend/platforms/windows/composer.*` | Public accessibility capture, exact snapshot checks, trusted foreground allowance, destination focus restoration, replacement, and readback. |
| `backend/api/refine_draft.py` | Existing isolated English editing worker, using shared protection and provider configuration. No prompt history or submission forwarding. |
| `frontend/ui/electron/package-app.js` | Portable package staging with an explicit runtime list and shared backend; no user settings or histories. |

The app uses Electron's [globalShortcut](https://www.electronjs.org/docs/latest/api/global-shortcut) and [screen](https://www.electronjs.org/docs/latest/api/screen) APIs. Windows accessibility bounds are physical pixels, converted to Electron display-independent coordinates before placement. Multi-monitor clamping is tested with negative coordinates. Layout pins the action row while long suggestion/original text scrolls.

The frontend has no dependency on VS Code extension APIs, private Codex webview symbols, or an app-server session. The backend remains separate Python code. The editing model is currently the existing Codex provider, regardless of the eventual target assistant.

## Decision and focus checks

Capture requires the currently focused, nonempty Codex composer in a Windows `Code` process. A snapshot holds exact draft text, process/window identity, input/document accessibility runtime IDs, a hash of the conversation header and composer controls, and composer bounds. The hash excludes the streaming transcript, tooltips, live announcements, and composer Send/Stop controls. Layout/visibility/focus are not hashed; raw control names are not returned or logged. Unsupported public layouts are refused.

Every two seconds during refinement/review, verify the snapshot. A changed draft, different controls, or unrelated foreground application cancels the review. Unlike the extension pane, Electron's card can own the foreground window. The native connector allows only the captured Code window or the exact companion HWND whose owner matches the Electron main-process PID. That identity is supplied by the main process, never accepted from the renderer. Legacy callers that supply no companion identity retain their target-foreground requirement.

Apply consumes the review ID before awaiting work, stops polling/expiry, waits for any outstanding read-only verification, verifies again, then calls the native replacement once. The connector verifies the bound input and trusted foreground window immediately before setting the value. It reads back for a bounded interval to allow Chromium's accessibility update, and then restores input focus where possible. Foreground activation is best effort and not a prerequisite for applying to the verified input while the trusted card is active. It never synthesizes keys, clicks, or Send. An uncertain write/readback outcome is reported without retrying or claiming that no write occurred. Dismissal and quit are deferred while an apply is in progress.

Windows UI Automation provides no atomic compare-and-set and Codex exposes no stable public conversation ID here. These checks reduce race risk. Full attachment behavior, undo/caret behavior, virtualized conversation changes, OS focus restoration, and complete live Electron handoff still require validation. Model cancellation does not undo an already-started provider request.

## Configuration and migration

The companion stores `companion.json` in Electron user data. It contains the shortcut and backend runtime, root, Python executable, settings filename, and optional WSL distribution. A default `provider.json` is created only if absent. Saving app configuration writes atomically and preserves the previous shortcut if the new registration or save fails. No Codex settings, hooks, login state, or editor configuration is changed at startup.

For this WSL checkout, run the Electron UI on Windows and select the WSL backend with Linux paths. This allows the backend to reuse its existing configured runtime/authentication. The packaged app also contains backend sources for native execution, but still requires Python and an authenticated editing-model runtime. Credentials are not packaged or transferred. Backend settings are independent of the active coding workspace.

Existing users must disable the old direct-mode executable override and submit-time hook, or select its existing `interaction_mode: shortcut`, before switching. Otherwise they can receive a second review when sending. The old VS Code shortcut may also compete for the selected key binding. See the [Electron README](../frontend/ui/electron/README.md) for concrete migration and launch steps.

## Security and packaging

The card loads local files with a restrictive Content Security Policy, Node integration disabled, context isolation and renderer sandbox enabled, navigation/window creation blocked, and permission requests denied. Main-process IPC validates the expected webContents, main frame, and exact local URL. The preload exposes named operations instead of arbitrary IPC, process execution, filesystem access, or native target identities, following [Electron security guidance](https://www.electronjs.org/docs/latest/tutorial/security).

Captured text travels over private process standard input/output. There is no listening TCP port in this flow. Provider logs and native exception text are discarded; errors returned to the card use fixed messages. Only an active review contains captured/refined text, and terminal states clear it. The app does not persist prompt history or reuse the legacy debug snapshot path.

Portable packaging excludes development dependencies, tests, project settings, and generated data. Backend and PowerShell sources remain unpacked so external Python/PowerShell can read them. When a local Electron ZIP directory is supplied for a restricted network, its SHA-256 must match the checksum published in the pinned `electron` npm package. Installers, signing/notarization, and automatic updates are not implemented.

## Validation

- **11 Electron Node tests passed**: capture-before-card ordering, explicit/single-use decisions, cancellation, stale drafts, expiry, model failure, unchanged text, uncertain writes, trusted sender/frame checks, card placement, native companion identity, WSL transport, setup, shortcut fallback, and configuration saves.
- **71 Python tests passed** and **66 legacy VS Code Node tests passed**. Compatibility entry points and the previous integration remain intact.
- **Windows Electron 44.7.0 renderer smoke passed**: actual sandboxed preload/IPC, literal HTML-like text, Apply/Keep/Cancel, Ctrl+Enter/Escape, unchanged/error states, visible action buttons with the original expanded, and clearing draft text. A synthetic card screenshot is in ignored `data/electron-smoke/card.png`. The harness briefly shows only its own card without taking focus; it registers no global shortcut, accesses no external composer, and calls no model.
- The Linux renderer check could not start because this WSL image lacks `libnspr4.so`. No extra system/browser dependencies were installed for the check. macOS runtime testing was not performed.
- PowerShell syntax parsing reported **zero errors**.
- Built **`dist/electron/Word Refiner-win32-x64/Word Refiner.exe`**, with explicit runtime assets checked and user settings/history/dependencies excluded. The packaged backend imported and completed a synthetic protected-literal refinement with a fake generator. The Windows runtime ZIP's published SHA-256 was verified. The legacy VSIX was also rebuilt to verify shared asset packaging, without installation.
- Local Markdown references and `git diff --check` passed.

The complete Electron shortcut against the user's live Codex composer, actual OS focus restoration, a live editing-model call, macOS/Linux accessibility, and other clients were not tested. Automated/fake lifecycle checks and an actual renderer check do not establish those integrations. No Codex settings, installed bundles, hook registrations, active drafts, or live conversation submissions were changed during implementation.
