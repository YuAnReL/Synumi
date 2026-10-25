# Review editor focus transitions

Date: 2026-10-18 (Asia/Shanghai).

## Problem and resulting behavior

Clicking the editable refinement result could make the card disappear and then return. The native connector checked that foreground focus was in either the original Codex window or the trusted companion before reading the draft, but its final verification required the foreground handle to equal the handle at the start of the read. A legitimate transition between those two windows therefore returned `stale_draft/foreground_changed`. The session interpreted it as leaving the application and hid the card.

Read-only verification now accepts either trusted window at both checks. Editing the result no longer suspends the review simply because the user activates its card. Switching to another window retains the existing hide-and-resume behavior. The original text, conversation, attachments, destination, and window identities still require validation. Apply still requires an explicit decision and retains its stricter unchanged-foreground check immediately before writing. No model request or approval is triggered by focusing or editing the result.

## Implementation and compatibility

`frontend/platforms/windows/composer.ps1` extracts the existing foreground membership and companion process check into `Assert-ReviewForeground`. Verification uses it again after validating the draft instead of comparing the final handle to the initial handle. Capture, foreground observation, Apply mutation, readback, and session lifecycle behavior are otherwise unchanged.

`frontend/ui/electron/native-smoke.js` adds a deterministic native regression. An isolated temporary copy of the helper pauses after the owned synthetic draft is checked; the harness then moves foreground focus before allowing verification to finish. No test hooks enter the production helper. The original implementation failed the Codex-to-card case; the corrected implementation passes both directions. Additional cases reject an unrelated window, including another window in the same process, a missing companion identity, and an incorrect companion process ID. Only owned fixture windows and synthetic text are used.

There are no new runtime assets, dependencies, protocol fields, database changes, or model configuration changes. Existing compatibility integrations retain their behavior.

## Validation

- Electron Node suite: 41 passed.
- VS Code Node suite: 66 passed.
- Python suite: 95 passed.
- Native Windows composer/session smoke: passed, including the new in-flight foreground transitions and identity rejection cases, existing stale text/context checks, retained edits across window changes, explicit Apply, and no Send action.
- Native Windows Electron renderer smoke: passed with the real sandboxed renderer and preload, including editable text, Apply payload, hidden/restored edits, and IME guards.
- Windows portable build: packaged into `dist/electron-review-focus-fix/Word Refiner-win32-x64/`. All 29 packaged frontend/backend runtime files match the validated source, and the native test harness is excluded. The local configuration was backed up and atomically switched to this build, then the companion was restarted successfully. The encrypted account file and model settings were verified byte-for-byte unchanged.
- `python3 tools/package_extension.py` generated the compatibility VSIX after the test suites passed; it was not installed. Focused pre-task diffs, documentation links, whitespace checks, and `git diff --check` passed.

Playwright is unavailable, so the optional VS Code browser suite was not run. The Windows tests use owned synthetic windows; the user's live Codex click/edit flow still needs their confirmation. No live model call was made. Windows accessibility verification still cannot provide an atomic snapshot of draft content and foreground focus.
