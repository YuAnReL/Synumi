# Draft shortcut implementation

Date: 2026-10-11

Historical report: this extension-hosted implementation was [removed on 2026-10-25](2026-10-25-remove-vscode-extension.md). Use the [Electron companion](../frontend/ui/electron/README.md) and current repository validation commands. The VSIX build and activation commands below describe the retired implementation.

Status: opt-in Windows VS Code implementation, including WSL interop. Automated lifecycle checks and native helper parsing passed; complete live editor usage remains unverified. No installation, mode activation, private client patch, or live model call was performed during implementation.

## Decision and behavior

The user accepted an explicit shortcut as sufficient. This changes the previous automatic-submit requirement: Word Refiner reviews only a requested draft, and ordinary Enter/Send remains available. The [submission-hold research](2026-10-11-submission-hold-experiments.md) remains relevant to any future automatic mode, but its interception gate is not required for this apply-only flow.

1. Focus the existing Codex input and press Ctrl+Alt+R.
2. Capture its plaintext, target identity, and a local hash of available public Codex context.
3. Run the shared editing backend in an isolated model request. No IDE wrapper or conversation history is included in that editing request.
4. Show the existing nearby review pane with Apply refinement, Keep original, and Cancel.
5. After an explicit Apply choice, revalidate the input and context, replace the value through public Windows accessibility, and compare both value and text readback. Attempt to return focus to the input.
6. Leave the draft unsent. The user sends through Codex's native controls.

Unchanged wording still needs a choice. Keep original, cancellation, dismissal, expiry, model failure, and an invalid/stale target never initiate a text replacement or native submission. Model failure offers Keep original and Cancel. A failed or timed-out write reports that its outcome could not be confirmed and never retries or claims success. Native Codex IDE-context settings continue to govern later submission.

## Components

| Component | Responsibility |
| --- | --- |
| `backend/api/refine_draft.py` | Private stdin/stdout worker for a supplied plaintext draft; reuse editing/provider validation; bounded UTF-8 input/output; no storage, approvals, or sending. |
| `frontend/platforms/windows/composer.js` and `.ps1` | Native/WSL path handling and public UI Automation identify, read, verify, and apply operations. No private client symbols, button invocation, input injection, clipboard use, or submit command. |
| `frontend/ui/vscode/draft-shortcut.js` | One active shortcut review; progress/cancellation; periodic stale-target checks; explicit choice and final verification; honest application status. |
| `frontend/shared/json-process.js` | Bounded cancellable private process transport; prompts stay out of command arguments and diagnostic errors. |
| Shared card/model and `review-pane.js` | Draft-specific labels and an apply decision, preserving existing direct/copy decisions. |
| `shortcut-settings.js` and Codex interaction selection | Explicit mode switching and submit-hook/adapter bypass in shortcut mode. |

The worker runs from the Word Refiner project using its existing Python/model settings. This is not the future standalone backend deployment: VS Code still owns the frontend and the existing workspace-host service. The Windows connector runs on the UI machine through Windows PowerShell. SSH without Windows interop has no connector here. No new dependencies were added.

## Setup and compatibility

Build with `python3 tools/package_extension.py`; install the resulting VSIX using VS Code's Install from VSIX action and reload. Run Word Refiner: Enable Draft Shortcut and reload when moving from direct mode. Focus the Codex input and press Ctrl+Alt+R.

The mode command writes `interaction_mode: shortcut` while preserving model settings. It restores the previous executable through the existing Disable Direct Refinement command when needed. Existing UI-patch restoration retains its supported-version restrictions; errors are surfaced by that command. Neither shortcut execution nor installing its assets requires a new private UI patch.

Registered Word Refiner hooks can remain installed: in explicit shortcut mode they return without capture, model calls, review, or approval consumption. A still-running old adapter also passes the native request through in this mode; reloading restores native executable routing. Existing stored messages are untouched. Enable Direct Refinement changes the mode back to `submit`; a missing mode preserves previous submit-time behavior. Invalid settings do not silently enable shortcut bypass.

The shortcut excludes editor text, terminal, and Quick Open focus. Native capture requires one writable, focused `ProseMirror` edit control beneath a public Document named Codex in the foreground project window. It refuses multiple matches and other focused controls. The manifest includes a macOS key equivalent for future adapters, but macOS currently returns an unsupported-platform message.

## Staleness and limits

The snapshot binds the exact text to Windows process/window handles and input/document runtime IDs. Available public Codex controls outside the composer contribute a locally computed hash, including attachment and conversation labels when exposed. Bounds/visibility are excluded from the hash so opening the nearby pane does not itself invalidate ordinary layout changes. Their raw names/history are not returned to the backend. Periodic verification cancels on detected changes or lost visibility/focus; a final check runs after approval and directly before mutation.

These are conservative checks, not a public Codex conversation identifier or atomic compare-and-set. Changes between polls, identical public context across destinations, races between the last read and write, caret/undo behavior, attachment preservation, and the client's complete internal draft state need live validation. Other Codex builds may expose different controls. No support claim is made for every version or all submission paths.

The card remains in the separate nearby pane approved earlier; the shortcut does not place HTML inside Codex's composer. Applying is distinct from native sending, transcript updates, or model receipt. Those later actions are owned by Codex and the user.

## Validation

Automated coverage includes protected literals and Unicode/whitespace, oversized requests and model errors, registered-hook bypass without capture, native adapter pass-through, explicit unchanged approval, single application, duplicate shortcuts, cancellation/shutdown, stale draft/view rejection, uncertain write outcomes, worker-output redaction and timeouts, settings preservation, and Windows/WSL path mapping.

Passed: 71 Python tests and 66 Node tests; read-only native PowerShell syntax parsing; a Windows/WSL private-process smoke check that deliberately selected no matching window and read no live draft; repository links and whitespace checks. The production card's optional browser check includes draft, unchanged, and error states. Playwright is unavailable in this environment, so that check is skipped; simulated rendering/message tests do not establish live editor behavior. Earlier [composer probes](2026-10-11-codex-composer-access.md) established read/write on the current Windows setup, but do not prove this new command's full lifecycle.

No real prompt was changed or submitted during this implementation. Live validation should start with a synthetic unsent draft, confirm the shortcut/card/application, and check normal typing afterward before testing native sending.
