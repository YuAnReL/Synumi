# Glass review composer

The approved design places a clear glass return button inside a thin rainbow frame. The review card adopts that design for the existing editable suggestion. Pale silver shading gives the button a rounded edge, and a small blue and lilac highlight stays inside the upper-left curve. The soft shadow sits close to the button.

The ↵ button applies the wording to the verified source input and leaves it unsent. It has an accessible name and a tooltip. Ctrl+Enter (Cmd+Enter on macOS) still applies, and Enter in the editor adds a newline. The original wording and the Keep original and Cancel decisions remain available.

The Electron renderer owns the shared HTML, CSS, and JavaScript. The Tauri staging script copies those files and adds the existing Tauri bridge, so the review appearance works without an Electron runtime in the Tauri host. The glass and rainbow effects are CSS gradients with a solid border in forced-colors mode. Settings keeps its separate palette. Existing data and configuration require no migration.

Validation passed all 52 Electron Node tests and the Windows Electron renderer/preload smoke test with synthetic drafts. The smoke test checked that Show original is visible and that Apply stays on screen at 320 pixels wide after the original is expanded. Tauri staging copied the revised renderer and its bridge test passed. The native Tauri executable and live input writeback were not exercised for this visual change.
