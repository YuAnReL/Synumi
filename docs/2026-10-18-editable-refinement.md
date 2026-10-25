# Editable refinement results

Date: 2026-10-18 (Asia/Shanghai).

## Requested behavior

The user confirmed the window-switch UX works and requested editing the existing refinement result directly. The card now displays the successful suggestion in a plain multiline textarea. Apply refinement, Ctrl+Enter, or Cmd+Enter explicitly applies the final wording to the original composer. Plain Enter remains a newline. IME composition does not trigger Apply or Escape dismissal.

Manual edits are user-authored text and do not invoke the model again. The generated suggestion still passes the existing backend JSON and protected-content checks before it is offered. The user can then deliberately change the proposed text. Only composer text is replaced; attachments and native request fields remain untouched. There is no automatic send, additional drafting window, or second model pass.

## Implementation and lifecycle

- `frontend/ui/electron/renderer/index.html`, `renderer.js`, and `style.css` replace the static suggestion with a textarea using literal `.value` assignment, existing theme, visible focus styling, and bounded layout. Text is never interpreted as HTML. Apply is disabled for empty text and while an action is pending. Oversized UTF-8 input is rejected while retaining the previous accepted text. The original wording remains available in Show original.
- `preload.js` and `main.js` add authenticated `companion:edit` IPC bound to the current review ID. Updates are retained only in that live session, without a renderer refresh that would move the caret. The current visible state also retains them for renderer reloads. While hidden, the published state stays text-free.
- `session.js` accepts bounded edits only for the same successful, ready review. Editing is not approval. An already queued input event may update the same review after hiding so a window switch does not lose the last keystroke. Hidden reviews still cannot apply.
- Apply may carry the final textarea text in its existing decision request, avoiding reliance on the last edit acknowledgement. Old callers that omit that field continue applying the retained suggestion. A review with no manual input also omits it, preserving the existing suggestion exactly, including line endings. After editing, the textarea's normal line-ending behavior applies.
- The final replacement is checked for type, nonempty content, and the existing 128 KiB UTF-8 limit before consuming the explicit decision. It is frozen before awaiting native verification. Edits during application, duplicate Apply, expired/cancelled reviews, model failures, and changed source drafts cannot authorize a write. Existing native HWND/PID, conversation, attachment, text, readback, and no-submit guards remain in place.
- Switching windows retains manual edits along with the same pending review. Cancellation, expiry, or invalidation clears them with the existing snapshot and result. Keep original and Cancel do not apply the edited suggestion.

No new runtime assets or dependencies, backend/model configuration changes, database migration, or installed Codex patch are required. The shared review protocol and legacy integrations remain unchanged; the added optional decision text and edit route are internal to Electron.

## Validation

- Electron Node: `npm --prefix frontend/ui/electron test` — 41 passed. New cases cover final edited text, exact whitespace/Unicode, one model invocation, no write while editing, invalid/empty/oversized input, hidden edits and restoration, stale source text, late edits during Apply, duplicate choices, cancellation, expiry, model failure, and authenticated review-bound IPC.
- VS Code Node: `npm --prefix frontend/ui/vscode test` — 66 passed.
- Python: `python3 -m unittest discover -s tests -v` — 95 passed.
- Native Windows Electron renderer smoke — passed with the real sandboxed renderer/preload and synthetic text. It checks editable literal text, final text in Apply IPC, restoration of manual edits, empty/oversized handling, IME shortcut guards, unchanged/error/settings states, and no focus theft on restoration. The generated card screenshot was visually checked for an unclipped editor, original toggle, and visible action buttons.
- Native Windows composer/session smoke — passed. The retained manual edit survives an actual window switch and becomes the text applied through the real accessibility connector to the owned fixture; no Send action occurs. Existing capture, ambiguity, stale-context, and quiet invalidation checks pass.
- `python3 tools/package_extension.py` generated the compatibility VSIX after tests; it was not installed. The portable Windows build was created in `dist/electron-editable-refinement/Word Refiner-win32-x64/`. Its edited renderer/preload/host/session, existing native connector, and API provider match the validated source. The local companion configuration was backed up and atomically switched to that build, then the app was restarted. Encrypted account data and model settings were verified byte-for-byte unchanged.
- Focused diffs, local documentation links, whitespace checks against pre-task snapshots, and `git diff --check` passed.

Playwright is unavailable, so the optional VS Code browser suite was skipped. No live model call was made. Owned-window validation does not establish the user's full live-editor edit/apply flow; the next user test can confirm it. Manual edits are temporary review state and do not persist across application restart or the existing five-minute expiry.
