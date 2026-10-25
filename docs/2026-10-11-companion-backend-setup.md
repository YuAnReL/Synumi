# Companion backend setup and safe diagnostics

## Problem and evidence

The floating card displayed a generic “Refinement unavailable” message. The saved companion configuration selected the native Windows backend and `python`. A local interpreter probe confirmed that this command resolved to the Microsoft Store execution alias and exited with “Python was not found.” The editing model was never reached. A discoverable Codex runtime alone does not satisfy the backend's Python requirement.

The existing WSL distribution had a working Python interpreter and valid project model settings. A Windows Electron process using the companion's actual transport reproduced `python_unavailable` for the native settings and passed the WSL prerequisite check. These checks used no draft and made no model request.

## Resulting behavior

The Settings view offers **Check backend**. It tests the form's current values without saving them, reading another application's input, or sending a model request. The check validates a running Python 3.10+ interpreter, the selected backend module, the existence and validity of its model-settings file, and editing-runtime discovery. A ready result explicitly does not establish authentication or model access; those require an actual refinement.

Shortcut refinement runs the same preflight before passing its captured draft to the editing worker. A setup failure keeps the draft unchanged and exposes a specific fixed message. A failed model request still offers Keep original and Cancel, with no Apply action. Cancellation stops an in-progress check and cannot progress to a model request.

The frontend remains a native Windows Electron app. Using a WSL editing backend does not move its window or Windows composer connector into WSL.

## Implementation and compatibility

- `frontend/ui/electron/backend-client.js` probes Python separately from the worker. This identifies nonfunctional Windows Store aliases even though they appear on PATH. WSL checks run in the selected distribution. All processes use argument arrays and private standard input; no prompt appears in command arguments.
- `backend/api/refine_draft.py --check --settings PATH` reports `ready` or an allowlisted failure reason. This branch does not read standard input or execute the generator. Missing settings are an error for this explicit check; the shared provider loader retains its existing missing-file defaults for legacy entry points.
- Provider exceptions carry optional safe reason codes. The worker and Electron boundary each discard unknown reasons and raw diagnostics. Existing exception messages and refinement response fields remain available to legacy callers; the reason field is additive.
- Authenticated main-frame IPC connects the Settings check button to the checker. Checks cannot change the registered shortcut or saved settings. Concurrent checks are bounded and refused while one is active.
- The existing apply-only decision lifecycle, draft verification, protected-content validation, and absence of automatic submission remain in place.

The packaged app continues to require Python and an editing-model runtime outside Electron. A native configuration retained from an older portable build must point at its current backend folder. WSL paths remain explicit; the app does not silently choose a distribution or copy model credentials.

## Validation and delivery

Validation includes synthetic provider and transport tests for interpreter failure, older Python, missing or malformed settings, runtime discovery failure, safe failure codes, cancellation, IPC authorization, and unchanged/no-apply behavior. The Windows renderer test exercises the check button with synthetic native-failure and WSL-ready replies and confirms that checking does not save settings.

Completed checks:

- Electron Node suite: 17 passed.
- Shared Python suite: 74 passed.
- Compatibility VS Code Node suite: 66 passed.
- Windows Electron renderer smoke: passed, including unsaved settings checks, native-Python failure messaging, WSL-ready messaging, and no implicit settings save. Temporary Windows cache cleanup now tolerates files Chromium still holds during shutdown; an earlier run had completed its assertions but exposed this harness cleanup error.
- Real Windows Electron prerequisite checks: reproduced the native Python failure and passed Windows-to-WSL checks without a model request.
- Packaged backend client with the actual repaired saved configuration: `saved_runtime: wsl`, `ok: true`.
- Compatibility VSIX rebuilt; no installation performed.

The portable Windows build is `dist/electron-backend-fix/Word Refiner-win32-x64/Word Refiner.exe`. Runtime source files match the package; user model settings, history, diagnostic harnesses, and test assets are excluded.

For this local repair, Word Refiner's existing saved companion configuration now selects the existing WSL distribution and project backend/settings paths. The shortcut is preserved and the previous companion configuration is backed up beside it. No Codex settings, model settings, or credentials were changed. The already-running app was left running; quit it from its tray menu and launch the new build to load the repaired configuration and new diagnostics.

No live model request or real composer write was made. The user still needs to retry an actual shortcut refinement to verify sign-in, model access, and the complete review flow.

## Remaining limits

A prerequisite check cannot establish model sign-in, quota, network availability, model entitlement, or refinement quality. Those failures are reported during refinement. Codex desktop, CLI, Claude Code, macOS composer access, and Linux composer access remain outside this connector's current support.
