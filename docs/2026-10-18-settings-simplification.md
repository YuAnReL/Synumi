# Simplified companion settings

Date: 2026-10-18 (Asia/Shanghai).

## Problem and resulting behavior

The user requested removing outdated-looking configuration fields from the daily settings view and confirmed a layout with account, model and shortcut controls, with runtime options under a collapsed Advanced settings section.

Python executable, Backend folder, Model settings file and WSL settings are still used by the current backend. They are retained under **Advanced settings**, together with **Open model settings file** and **Check backend**. No configuration file is deleted, migrated or reset. Existing native, WSL and custom-provider setups retain their saved values and behavior.

The main view now groups the ChatGPT connection controls, the existing GPT-6 Luna preset with reasoning off, and the refinement shortcut. The preset remains an explicit action; displaying it does not assert that every existing installation has selected it or change a model. Model activation still uses the existing authenticated account action and saved model file. Save settings remains visible below the scrollable content, including at smaller window sizes.

Advanced settings starts collapsed each time Settings opens. Closed details remain part of the form, so changing only a shortcut still submits and preserves all runtime values. If native form validation finds a missing required value inside the closed section, an invalid-event handler expands it and scrolls to the field before browser focus handling. This avoids an invisible, unfocusable validation error. Server-side configuration and shortcut validation remain unchanged.

## Components and decisions

- `frontend/ui/electron/renderer/index.html`: reorganizes existing controls into account, model preset, shortcut and advanced sections; moves Save into a fixed form footer. Existing control names, IDs and API bindings are retained.
- `frontend/ui/electron/renderer/style.css`: scopes the scrollable settings content and fixed footer, provides compact sections and wrapping actions, and keeps advanced configuration accessible on a small window. Review-card styling and its layout remain intact.
- `frontend/ui/electron/renderer/renderer.js`: resets the disclosure and scroll position when Settings opens, removes the old configuration-file explanation from the main status area, and reveals invalid required advanced fields. It retains the same form payload and authenticated IPC methods.
- `frontend/ui/electron/smoke.js`: uses the production sandboxed renderer/preload with synthetic state and fake IPC handlers. It verifies default disclosure visibility, preserved collapsed values on save, required-field validation/focus, native and WSL backend checks, WSL values saved with the section closed, a visible Save button and no horizontal overflow at 420×400, and existing review/edit/IME/security behavior. The WSL fixture uses Linux paths to match real configuration requirements.
- `frontend/ui/electron/README.md`: describes the new locations while retaining native/WSL setup and compatibility instructions.

There is no new dependency, provider implementation, model request, protocol field, credential handling or database migration. No VS Code extension installation or editor reload is needed.

## Validation

- `npm --prefix frontend/ui/electron test`: 42 passed.
- `npm --prefix frontend/ui/vscode test`: 66 passed.
- Windows Electron `smoke.js`: passed against the production renderer/preload. Includes default Advanced disclosure visibility, literal account labels, explicit preset activation through fake IPC, complete preserved native/WSL form payloads while collapsed, required-field focus, Save visibility at 540×580 and 420×400, no horizontal overflow, and all existing review/edit/IME checks. Screenshot `data/electron-smoke/settings.png` was visually inspected; artifacts contain synthetic content only and remain ignored.
- Playwright is unavailable, so the optional VS Code browser suite was not run. The owned Windows renderer smoke ran in actual Chromium with fake IPC, rather than a live model or editor.
- Python/native input implementations were not changed; their suites were not rerun for this UI-only task.

The Windows portable app was built into `dist/electron-settings-simplified/Word Refiner-win32-x64/`; all 30 bundled frontend/backend runtime files matched source, with test tools excluded. `python3 tools/package_extension.py` also rebuilt the compatibility VSIX; it was not installed.

The local companion configuration was backed up and atomically switched to this build, and the new executable was restarted successfully. Provider/model settings and the encrypted account file were verified byte-for-byte unchanged. Existing runtime/shortcut values were preserved apart from updating the backend bundle location. The new Settings view was requested through the single-instance handler and the running app window was verified visible. No model request, VS Code reload or extension installation occurred. Focused diffs against pre-task snapshots, documentation links, whitespace and `git diff --check` passed.

## Limitations

Python and runtime setup remain prerequisites; this change simplifies their presentation rather than bundling Python or removing the backend. The model section exposes the existing preset; custom model configuration remains available in Advanced settings. Long connection messages and expanded advanced controls can require scrolling, while Save stays visible. The renderer checks use fake account/backend IPC and make no live provider call or change to a real draft.
