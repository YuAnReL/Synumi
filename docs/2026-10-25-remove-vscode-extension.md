# Retire the Word Refiner VS Code extension

Date: 2026-10-25 (Asia/Shanghai).

## Problem and scope

The user requested removing extension-related material from the repository while continuing development of the Electron companion. The previous tree retained a complete VS Code frontend, sidebar webviews, private Codex UI patches, and a VSIX packager alongside the standalone app. Those components also dominated setup and validation instructions.

The repository now ships the Electron frontend. Its native Windows input connector, focused-input support, provider/account configuration, editable review, window-switch behavior and optional startup are retained. The original project's non-extension changes were preserved using a local pre-task snapshot before deleting or editing overlapping files.

## Removed components

- `frontend/ui/vscode/`: extension manifest and activation, commands and shortcut management, sidebar/panel/dialog review hosts, webview assets, fake VS Code host, and extension/browser tests.
- `frontend/adapters/codex/vscode/`: installed-client patcher, build-specific private symbol mappings and webview synchronization bridge.
- `frontend/adapters/codex/ui_sync.py` and its six dedicated unit tests: approval-marker production for the removed UI bridge. The preserved app-server adapter now relays backend response lines unchanged, including user-message items and attachments. It no longer adds `wordRefinerApproved` metadata.
- `frontend/shared/review-card.js`, `review-view.js`, and `review-diff.js`: renderers used exclusively by the removed extension. The Electron renderer does not import them.
- `tools/package_extension.py` and eight generated `dist/word-refiner-review-*.vsix` artifacts. There is no VSIX build command in the current workflow.

These paths contained 32 source files before retirement. Source and generated VSIX backups are kept in ignored `data/extension-removal-baseline/` for local recovery; no history database, captured draft, account credential or global editor configuration was removed.

## Preserved boundaries and compatibility

`frontend/platforms/windows/` remains intact. It uses public accessibility APIs and native Windows text controls, including a specialized Codex profile, and does not require the removed Word Refiner extension. References to the target application's VS Code/Codex identities remain intentional. The legacy Codex editing provider can still discover a runtime bundled with the separate OpenAI Codex extension; removing Word Refiner's extension does not remove that provider option.

Shared Python refinement, providers, worker APIs, storage, approvals, the review contract and existing CLI arguments remain. The entry points `python3 hooks/word_refiner.py`, `python3 -m hooks.word_refiner` and the executable `hooks/codex_adapter.py` are preserved. Capture-only behavior, review-required blocking, cancellation, background-traffic classification, protected content and single-use approvals are unchanged. Error/help text now points to a compatible local review service instead of asking the user to reload the removed extension.

The framework-independent `backend/api/review-server.js` and Python review client are retained as legacy transport. They are not a bundled user-facing submit-time review integration: a separate host must supply the explicit decision callback. Missing or invalid review services continue to block submissions that require review. Electron still uses its private Python worker and apply-only review, and does not start this legacy server.

The shared review transport tests have moved to `tests/review-server.test.js`. They use direct synthetic decision callbacks instead of a fake extension/webview. Authentication, workspace scope, request matching, fresh decisions, expiry, disconnects, shutdown, failure blocking and real Python hook persistence remain covered. Tests for removed UI rendering, private patches, UI markers and extension-owned clipboard operations were retired with their implementations. The Python adapter regression now asserts exact native user-message event fields, identifiers and attachments without extra UI metadata.

README and AGENTS now describe the Electron layout, supported build/test commands and retained compatibility boundaries. The standalone design prototype is kept because it has no extension dependency. Dated documents remain historical records; the old extension shortcut report is explicitly marked retired and its former frontend link in the development report is recorded as a removed path.

No database migration or dependency/version change is needed. No extension installation/uninstallation, VS Code reload, installed-client patch, external publication, Git commit/push or live model request was performed. Existing external installations must be migrated separately; repository cleanup cannot restore an installed patch.

## Validation

- `python3 -m unittest discover -s tests -v`: **100 passed** after removing six tests for the retired UI marker module.
- `npm --prefix frontend/ui/electron test`: **50 passed**.
- `node --test tests/review-server.test.js`: **16 passed**, independently of the deleted extension tree. Uses temporary settings/databases, synthetic prompts and loopback services.
- Windows production renderer/preload smoke: **passed** with synthetic account/provider/startup IPC. Covers the two settings tabs, independent saves, startup control, review/edit/IME behavior, hidden-field validation and small-window layout. No external draft, model request or real startup entry is involved.
- Portable Windows x64 build: **passed**, using the pinned checksum-verified cached Electron runtime, under `dist/electron-standalone/Word Refiner-win32-x64/`. The executable exists and all 34 packaged runtime files match source. Extension and test assets are absent. The running app and saved backend path were not switched during this repository cleanup.
- Relative CommonJS imports were checked after deletion; remaining runtime/test dependencies resolve. Focused diffs, deleted-path manifests, current documentation links, changed-line whitespace and `git diff --check` passed.

The deleted extension's Node/browser suites are no longer applicable. These checks do not establish live behavior in every target application or a real Windows login/reboot.
