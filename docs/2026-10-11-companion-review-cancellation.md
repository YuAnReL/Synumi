# Fix false cancellation of companion reviews

Date: 2026-10-11

The first Electron live test displayed a refinement and then immediately replaced it with “Review paused.” The user had not changed the draft. This was a bug in the native validation checks, rather than an intended decision or expiry.

## Evidence and cause

A read-only comparison of the user's existing Codex accessibility tree showed equal draft text, input runtime ID, and document runtime ID across two samples one second apart, while the original `context_hash` changed. That hash included all public controls in the chat, including the streaming assistant response and transient statuses. Those updates could cancel an otherwise valid review. No raw draft or conversation labels were logged by the diagnostic.

Two visible VS Code windows also shared one process. The connector used `Process.MainWindowHandle` to rediscover the destination during each verify/apply call. That property identifies a process's current main window, rather than retaining the specific captured window; see [Microsoft's property documentation](https://learn.microsoft.com/en-us/dotnet/api/system.diagnostics.process.mainwindowhandle). The connector must bind the exact captured HWND to its owning process through [GetWindowThreadProcessId](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowthreadprocessid).

The revised context check remained equal across another read-only sample of the same live view. A controlled native fixture then exposed two additional issues in applying from the review window: Windows denied foreground activation, and Chromium's DOM updated before accessibility readback reflected the revision. These were reproduced in owned synthetic windows without touching an actual user draft or calling a model.

## Changes

The Windows connector now validates the captured HWND directly, checks it still exists and belongs to the same `Code` process, and uses that handle for all accessibility queries and focus restoration. The allowed foreground windows remain the exact target or the exact trusted companion HWND with the correct owner PID. Another window in the same Code process is not automatically trusted.

Context version 2 uses the observed public accessibility profile: a composer group inside the chat group, header controls preceding a named or scrollable conversation region, optional announcements, and the composer itself. It hashes the header and composer with their identities and selected-item state, plus the chat/transcript container identities. It excludes transcript descendants, tooltip/status subtrees, hidden announcement text, and known Send/Stop/Queue controls inside the composer. Conversation-header controls, attachment labels, composer settings, input/document identity, and exact draft text still invalidate an obsolete review. Unknown layouts fail closed; they are not accepted with fewer checks. The editing backend and native client files are unchanged.

Apply checks the trusted foreground window immediately before a single accessibility write. It no longer requires Windows to activate the original input first: the bound input can be updated while the trusted review window owns focus. Activation afterward is best effort, and skipped if an unrelated window has become active. This follows the operating system's [foreground activation restrictions](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow), without keyboard injection or thread-attachment workarounds.

After writing, exact value/text readback is polled for up to 40 attempts with 25 ms pauses, allowing asynchronous accessibility updates. The write is never retried. Unconfirmed outcomes remain `application_unknown` and require checking the input. Nothing invokes Send.

The native response includes only allowlisted reason codes. The Electron session distinguishes a detected change from inability to inspect the original input, and gives a more specific explanation for changed text, destination, attachments/header, or foreground window. Raw provider/native exception messages and control names are never displayed.

## Validation and delivery

The new Windows integration harness is [native-smoke.js](../frontend/ui/electron/native-smoke.js), with synthetic [composer](../frontend/ui/electron/test/fixtures/composer.html) and [review](../frontend/ui/electron/test/fixtures/review.html) pages. It uses an isolated Electron executable named `Code.exe`, temporary user data, and two owned windows. Every captured snapshot must match the fixture PID and HWND before any write or text assertion. It enables accessibility only for this fixture, registers no global shortcut, and calls no editing model.

It verifies that moving focus to the trusted review window and updating streamed text/status/Send controls preserves the review; missing or incorrect companion identity is refused; changing an attachment, conversation header, or draft invalidates the snapshot; and applying changes only the owned draft, confirms readback, and never activates Send. Each negative scenario starts with a fresh captured snapshot. These tests exercise the actual PowerShell/UI Automation connector, rather than substituting fake native results.

The delivery build is placed separately in `dist/electron-review-fix/Word Refiner-win32-x64/`, preserving the user's currently running build. Quit the existing Word Refiner from its tray menu, then launch the updated executable. Existing companion/backend/model settings remain in user data. A new capture is required; reviews from context version 1 are not reused.

Validation completed:

- **13 Electron Node tests passed**, including safe native reasons and distinguishing inspection failures from real draft changes.
- **66 legacy VS Code Node tests** and **71 Python tests passed**.
- **Windows native composer smoke passed**, exercising the real accessibility connector in two owned synthetic windows, all stale-change scenarios, and replacement/readback without Send.
- **Windows Electron renderer smoke passed**, including sandboxed IPC, literal text, button/keyboard decisions, unchanged/error states, and text cleanup.
- PowerShell syntax parsing reported **zero errors**. Local documentation links and `git diff --check` passed.
- Built the separate Windows portable executable, checked runtime files against current sources, and verified that test harnesses, user configuration, and history were excluded. The compatibility VSIX was rebuilt without installing it.

The earlier Linux renderer limitation remains: this WSL image lacks `libnspr4.so`, and no system packages were installed for a check. No live model call, real draft replacement, Codex settings change, installed-bundle patch, or live submission occurred during this fix. The read-only diagnostic compared boolean metadata without changing input/focus in the real Codex window; native mutation tests used only owned synthetic windows. The user's original Word Refiner process was left running unchanged.

The fix does not establish a stable public Codex conversation ID, atomic compare-and-set, full attachment semantics, or compatibility with other clients/platforms. The complete corrected flow in the user's actual Codex input still needs a user retest.
