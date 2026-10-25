# Optional Windows startup

Date: 2026-10-25 (Asia/Shanghai).

## Problem and behavior

The user requested an automatic startup option in General so the input companion can be ready without launching its executable manually after each Windows sign-in.

General now contains a Startup section with **Start Word Refiner when I sign in**. Startup is off unless the user explicitly enables it. This switch saves immediately, separately from Save general settings and Save provider; it works without valid backend paths or model authorization. Opening Settings only reads system state. A configured companion starts in the tray without opening a review, contacting a model or taking focus. Existing first-run and setup-error messages still appear when needed. A duplicate `--startup` launch leaves an already-running companion's view unchanged; manual launches still open Settings.

The option is available only in packaged Windows builds. Source runs and other platforms display a disabled control and explanation. This does not implement input access or automatic startup for Linux/macOS.

## Implementation and compatibility

- `frontend/ui/electron/login-startup.js` wraps Electron's Windows login-item APIs. It uses the fixed per-user entry name `Word Refiner`, the running `process.execPath`, and the fixed argument `--startup`. Paths or arguments cannot be supplied by the renderer. Matching reads use that same path and argument and check the owned user-scoped entry's approval state, so a separate registration for the executable cannot appear as this switch being enabled. See Electron's [login-item settings documentation](https://www.electronjs.org/docs/latest/api/app#appgetloginitemsettingsoptions) for the Windows status and registration fields.
- `main.js` includes safe startup metadata in the Settings view and authenticates the new `companion:startup` IPC. Changes require Settings to be open, no pending review or settings save, and a single boolean `enabled` field. The preload exposes only that boolean operation. Ordinary startup and provider/general saves never create a login item.
- The renderer keeps the checkbox and Save disabled during a startup request, retains other unsaved fields and restores the confirmed state on failure. Read failures disable the switch; write failures or unconfirmed changes show a fixed message instead of claiming success. No registry paths or raw OS errors enter the UI.
- `package-app.js` explicitly includes the new runtime module. No dependency, model configuration, review protocol, backend transport or approval behavior changes.

The Windows startup entry is the source of truth; there is no duplicate preference in `companion.json` and no configuration migration. Existing settings/accounts remain compatible. External changes in Windows Startup apps are reflected the next time Settings opens. Re-enabling the switch can approve an entry disabled in Windows.

Portable builds register their current executable, without an installer or update launcher. Keep the selected app folder in place. Moving/removing it can invalidate startup; enable the option from a new build to replace the same named entry with its current path. This does not add automatic updating or clean up unrelated startup entries.

## Validation

- `npm --prefix frontend/ui/electron test`: 50 tests passed. New coverage checks explicit enable/disable, external disabling, exact ownership/path/argument matching, development/platform refusal, malformed choices, OS failure and write confirmation. Host coverage checks IPC authentication, Settings-only mutation and quiet duplicate startup launches. OS APIs are simulated and never modify the real startup configuration.
- `npm --prefix frontend/ui/vscode test`: 66 tests passed.
- Windows production renderer/preload smoke passed with synthetic IPC. It checks immediate independent changes, failure recovery, retention across tabs, unavailable controls, preserved backend/refinement fields and small-window layout. Its startup requests affect an in-memory fixture only. The startup screenshot is kept under ignored `data/electron-smoke/` for inspection.
- Playwright is unavailable, so the optional Playwright browser suite was skipped. No dependencies were installed.
- Built the portable Windows x64 app under `dist/electron-startup/Word Refiner-win32-x64/` using the checksum-verified cached Electron runtime. The executable exists and all 34 packaged runtime files match the tested source; test assets are excluded. Rebuilt the compatibility VSIX with `python3 tools/package_extension.py` without installing it. Focused diff, documentation references and `git diff --check` passed.

Real Windows login-item writes and logout/reboot launch behavior have not been exercised. No live model request, editor reload or real automatic-startup setting change was performed during implementation.
