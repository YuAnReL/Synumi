# Legacy plugin cleanup for the Electron companion

Date: 2026-10-18 (Asia/Shanghai).

## Cause and requested behavior

The user reported another Word Refiner review after sending an ordinary chat message, then requested closing and removing the old version. The workspace still used the legacy Codex executable adapter through VS Code's user configuration. Its project settings omitted `interaction_mode`, whose compatibility default is `submit`. The Word Refiner Message Review extension was also installed in WSL, so ordinary sending entered the earlier review flow independently of Electron's explicit shortcut.

The project now selects `interaction_mode: shortcut`. The existing adapter reads that setting for each submission; registered compatibility hooks also respect it. New native submissions therefore pass through without refinement, capture, or review. Pending reviews retain their existing explicit decision and cancellation rules. Electron remains the selected shortcut-based input companion.

## Local cleanup

The user authorized removal of the old integration. The following actions were completed:

- Removed the Word Refiner-owned `chatgpt.cliExecutable` override from the local VS Code user settings. The earlier pre-integration backup verified that no previous override needed restoration. A fresh adjacent backup was saved, the write was atomic, and all other settings were checked for equality.
- Restored the exact supported Codex 26.1007.21434 UI reconciliation patch in the WSL extension using the existing guarded restoration implementation. The installed Windows build was also checked and already contained no Word Refiner patch. The original patched source was backed up before restoration; unrelated source was preserved.
- Uninstalled `word-refiner.word-refiner-review` 0.5.1 using VS Code's CLI in the WSL environment. Verified its registry and CLI listing no longer contain the extension, backed up the remaining installed files, and removed that exact obsolete extension folder after checking its manifest and location.
- Checked both Codex configurations for Word Refiner hook references and the known user keybinding locations. No additional Word Refiner hook or user shortcut configuration was found.
- Confirmed the current Electron companion remains running with its existing backend, encrypted account file, and `openai_chatgpt` / `gpt-6-luna` / reasoning `none` configuration.

The loaded VS Code extension/adapter processes require a window reload to exit. The repository requires separate authorization for editor reload, so its timing was presented to the user. The user chose to reload manually later; no automatic reload was performed. Run `Developer: Reload Window` in that VS Code window when ready. Project shortcut mode already prevents new submit-time reviews while the old adapter remains loaded. Existing message history and compatibility source files are retained.

## Test isolation and validation

The existing capture, review, and compatibility tests inherited the checkout's current interaction mode when they omitted `--settings`. Valid shortcut configuration would therefore make those tests bypass the submit-mode behaviors they intended to exercise. Their fixtures now pass temporary, explicit submit-mode settings. Assertions and expected approval behavior are unchanged. The existing shortcut-mode tests still verify pass-through without capture or storage.

- `python3 -m unittest discover -s tests -v`: 95 passed with the checkout configured for shortcut mode.
- `npm --prefix frontend/ui/vscode test`: 66 passed.
- `npm --prefix frontend/ui/electron test`: 41 passed.
- Local installation checks confirmed the removed executable override, absent extension registry entry, absent obsolete extension folder, restored UI source, project shortcut mode, and running Electron process.
- A separate synthetic hook check using the actual project configuration confirmed no capture, refinement, review call, or database creation. Focused diffs, documentation links, whitespace checks, and `git diff --check` passed.

Playwright is unavailable, so the optional Codex UI browser suite was not run. No live model call or synthetic chat submission was sent to the user's running Codex session. The next ordinary user message can confirm the legacy review no longer appears. No runtime source or protocol change, database migration, new package, or VSIX installation was required.
