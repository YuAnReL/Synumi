# Windows composer capture initialization

Date: 2026-10-18 (Asia/Shanghai).

## Problem and evidence

The user reported “Review paused” after focusing a nonempty Codex input. The card told them to focus a nonempty input regardless of the native failure. The session discarded the connector's safe reason code. A failure before the refining phase also retained the larger Settings window dimensions.

A temporary, read-only shortcut diagnostic returned `composer_not_found` at the user's keypress. Subsequent metadata-only probes found one visible, enabled, focused ProseMirror input with readable, nonempty text and a supported conversation layout. No draft text was printed or saved, and no model was called.

An independent owned Windows Electron fixture reproduced a cold-start failure without pre-enabling renderer accessibility: capture attempt 0 returned `composer_not_found` in 410 ms; attempts 1–3 succeeded in 455, 439, and 433 ms. The existing native smoke fixture forced accessibility on at startup, masking this case. This reproduction supports asynchronous accessibility initialization as a cause of the observed failure; it does not establish that every possible capture failure has that cause.

## Implementation and behavior

- `frontend/platforms/windows/composer.ps1` separates candidate discovery from exact target selection. During capture only, zero candidates allow discovery retries at 25 ms intervals for a 750 ms window. Each attempt checks the original foreground HWND. Multiple candidates fail immediately. Verify/apply retain immediate exact-target selection. The existing focused-input, readable/writable text, protected destination, and context checks remain required. Capture rechecks foreground before returning a snapshot.
- The native helper now distinguishes a non-VS-Code foreground window, unfocused input, empty draft, oversized draft, and missing bounds. It continues to emit fixed codes without raw exceptions or draft text in failures.
- `frontend/platforms/windows/composer.js` allowlists those codes and translates inaccessible/timed-out helper processes into safe reasons. A transport failure during apply remains an uncertain application outcome, since the write might already have happened.
- `frontend/ui/electron/session.js` preserves known reason codes in capture failures and selects fixed, specific user messages. Unknown diagnostics, including inherited object keys, do not reach the card. Failed capture clears the session and cannot start refinement or apply text.
- `frontend/ui/electron/main.js` restores ordinary card dimensions for idle/error states after Settings. Active review states retain their composer placement.

No provider, credentials, database, review protocol, or approval behavior changes. Existing configuration remains compatible. Discovery retry does not retry a model call, retry a write, change focus, or choose a different window.

## Validation

- Python: `python3 -m unittest discover -s tests -v` — 90 passed.
- Electron Node: `npm --prefix frontend/ui/electron test` — 30 passed, including safe capture reasons, no model call or apply after capture failure, empty/oversized capture rejection, uncertain apply transport failures, and Settings-to-error sizing.
- VS Code Node: `npm --prefix frontend/ui/vscode test` — 66 passed.
- Native Windows Electron renderer smoke — passed with synthetic drafts and no provider requests.
- Native Windows composer smoke — passed without forcing accessibility at startup. It exercises first capture, unfocused/empty/oversized/ambiguous inputs, trusted review focus, multiple owned windows, transient streaming/status updates, stale draft/context guards, apply/readback, and no submission. Captured PID/HWND must match the owned fixture before assertions on text or applying a change.
- `python3 tools/package_extension.py` — generated the compatibility VSIX; it was not installed.
- PowerShell parser, focused whitespace checks against the pre-task source copies, README links, and `git diff --check` — passed.
- Portable Windows build — generated in `dist/electron-capture-fix/Word Refiner-win32-x64/`. The packaged connector, host, session, and API provider match the validated source. The local companion configuration was backed up and atomically switched to this build, then the old companion was stopped and the new executable started. The encrypted account file and provider settings were verified byte-for-byte unchanged. No editor reload, installed Codex patch, or model request was performed.

Playwright is unavailable, so the optional VS Code browser suite was not run. Native owned-window checks exercise the real Windows accessibility connector but do not establish a successful end-to-end refinement in the user's live editor. No live model call was made for this task. Accessibility providers that take longer than the discovery window or expose an unsupported layout still fail closed with a specific message.
