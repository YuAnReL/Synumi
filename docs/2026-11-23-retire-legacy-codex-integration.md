# Retire the legacy Codex submission integration

The Windows Tauri app now provides the supported Word Refiner workflow. A shortcut reads the focused draft, opens an editable review, and applies the result after the user confirms. The native Windows connector verifies the draft and field before writing. The user sends the draft in the original app.

The repository previously shipped a second path for capturing Codex prompts and reviewing them at submission time. The project hook registration, Python hook and app-server launchers, request classification, stored approvals and capture code, and standalone review transport have been removed. The portable app already used the Rust host, the PowerShell connectors in `frontend/platforms/windows/`, and the private Python worker. The desktop path at the time used a specialized profile for the VS Code Codex input. [Later connector consolidation](2026-11-23-unified-windows-writeback.md)

The shared refinement tests now exercise literal, fenced code, and model output validation directly. The three README editions and `AGENTS.md` describe the supported desktop path. Dated design records document the earlier implementations.

## Migration and older history

If a separate Codex configuration still registers the Word Refiner submit hook or points its executable override to the old wrapper, remove that specific registration or restore the native Codex executable path. This change removes the registration stored in this repository. External editor and user configuration needs to be handled where it was originally set.

If a custom launcher points `WORD_REFINER_TAURI_SETTINGS` at the removed repository settings file, switch that launcher to the per-user defaults or a separate provider settings file.

Existing local files, including `data/messages.sqlite3` and debug snapshots if present, retain their existing format and location. Use a local SQLite viewer in read-only mode to inspect the database, or use the `messages` command from the previous version (`7b2da47`) with a path to that database. The current desktop uses its existing per-user model settings and Windows credential storage.

## Validation

- Before removal, 95 Python tests and 16 standalone legacy review tests passed with synthetic requests and loopback services.
- After removal, all 40 remaining Python tests, nine Tauri bridge and tray tests, and three Rust review-gate tests passed.
- A Windows portable packaging check used the existing x64 executable and the current Python and PowerShell sources. The isolated embedded worker loaded successfully, and both Windows input connector scripts matched the source files. The package contained only the desktop runtime components. This packaging check reused an existing executable. Live editor writeback and live model calls were outside its scope.
