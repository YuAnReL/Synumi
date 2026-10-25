# Review UX when switching windows

Date: 2026-10-18 (Asia/Shanghai).

## Problem and selected behavior

Switching away from the original Codex window previously ended the review with `stale_draft` / `foreground_changed`. The Electron host then called `show()` and `focus()` for that terminal state. A normal window switch therefore produced “Review paused” above the user's other work and took focus.

The user selected hiding and retaining the pending review, with restoration after returning to the original window. The resulting behavior is:

1. Capture still requires a uniquely identified, focused Codex input before the card appears.
2. Switching away from the original VS Code window and the exact trusted review window hides the card. The renderer clears the draft and suggestion; the active session privately retains them. An already-authorized model request continues once, and a result arriving while hidden stays hidden.
3. Returning triggers fresh verification of the original HWND/PID, composer/document identity, draft, conversation context, and attachments. An unchanged destination restores the same suggestion and review ID. No model request is repeated, no decision is inferred, and keyboard focus stays with the input.
4. A changed, cancelled, unverifiable, or expired hidden review ends quietly and erases its retained text. It cannot reopen or accept a late Apply. A new draft requires a new review. The original five-minute expiry is not extended.
5. Apply remains explicit, single-use, and guarded by final native verification. Hidden reviews cannot apply. The in-progress write retains its existing cancellation lock and uncertain-outcome behavior.

Only one review may be pending. This does not introduce simultaneous reviews for multiple windows. The model/account configuration and existing API response fixes remain unchanged.

## Implementation

- `frontend/platforms/windows/composer.ps1` adds a private `wait_foreground` operation. It checks exact HWND ownership and reports only `target`, `companion`, or `away`. It waits in 50 ms intervals for at most ten seconds per invocation, without loading UI Automation or reading draft text. The existing process wrapper bounds startup plus execution to 15 seconds and aborts the helper on review termination. A wait returning unchanged state is rearmed; no unbounded helper is introduced. Native verify also rechecks foreground after inspecting the snapshot.
- `frontend/platforms/windows/composer.js` strips the snapshot down to HWND/PID for the observer and accepts only the three fixed states. Draft text, context hashes, and private UI IDs never enter that observation call.
- `frontend/ui/electron/session.js` separates presentation suspension from draft invalidation. It preserves the active phase/result in memory, suppresses publication while hidden, checks again before publishing a model result, and requires successful verification before restoration. A visibility generation prevents an older verification from undoing a newer departure. Composer polling pauses when the foreground observer confirms the user is away. Cancellation/expiry abort both monitors, clear the retained snapshot/result/view, and suppress background error cards.
- `frontend/ui/electron/main.js` hides suspended/silent states and uses `showInactive()` for review updates. Settings and explicitly requested welcome/setup screens retain their activation behavior. The tray cannot reveal a hidden review over an unverified destination. The [Electron window documentation](https://www.electronjs.org/docs/latest/api/browser-window#winshowinactive) distinguishes nonactivating `showInactive()` from `show()`.

The helper operation and presentation fields are internal to the companion. Existing capture/verify/apply calls, hook entry points, backend review protocol, stored data, and provider configuration remain compatible. No dependencies, database migration, installed Codex patch, or global setting change is needed. The changed runtime files are already present in both package asset lists.

## Validation

- Electron Node: `npm --prefix frontend/ui/electron test` — 37 passed. New cases cover hiding/restoration, retained results arriving in the background, one model invocation, blocked hidden/replayed Apply, stale drafts/attachments/context/destinations, cancellation/expiry, late verification, quiet observer failure, private observer input, and host focus/visibility behavior.
- VS Code Node: `npm --prefix frontend/ui/vscode test` — 66 passed.
- Python: `python3 -m unittest discover -s tests -v` — 95 passed.
- Native Windows composer/session smoke — passed against owned windows using real HWND/PID checks and the actual PowerShell connector. Another window in the same Code.exe process hides the card; returning restores the same review without focus theft or repeated synthetic inference. Explicit Apply updates only the owned draft and never sends. A draft edited while hidden invalidates quietly and rejects the old decision. Existing capture, ambiguity, context, attachment, and readback guards also pass.
- Native Windows Electron renderer smoke — passed. Suspended state clears rendered text and blocks the keyboard Apply action; restoration leaves another owned window focused. Existing sandbox, literal rendering, settings, and explicit-decision checks pass.
- Native foreground observation also accepts the exact owned companion and rejects the same HWND with the wrong owner PID. Focused diff/whitespace checks, documentation links, and `git diff --check` passed. The compatibility VSIX was built with `python3 tools/package_extension.py` and was not installed.
- The portable Windows build was created in `dist/electron-window-ux/Word Refiner-win32-x64/`. Packaged host/session/connector files and the existing API provider match the validated source. Local companion configuration was backed up and atomically pointed to the new build; the old app was stopped and the new executable started. Encrypted account data and model settings were verified byte-for-byte unchanged. No real Codex input was read or modified during activation.

Playwright is not installed, so the optional VS Code browser suite was skipped. Native owned-window tests do not establish the complete user's live-editor workflow. No live provider request was made for this UX task.

Foreground observation is bounded polling rather than an atomic OS/UI transaction. Helper startup/rearming and fresh accessibility verification add some delay; the 50 ms interval is not a guaranteed end-to-end response time. Window moves while a review is hidden retain the original capture anchor. macOS/Linux composer connectors and multiple simultaneous pending reviews remain unimplemented.
