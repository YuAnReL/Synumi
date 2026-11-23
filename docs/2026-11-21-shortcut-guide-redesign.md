# Synumi shortcut guide redesign

The first-launch guide had one line of instruction and gave no visible way to dismiss it. The updated guide follows the three-step reference. It pairs the instructions with a static text field and the configured shortcut.

Users can move the guide by dragging the Synumi title bar and close it with **×**, **Got it**, or **Esc**. Synumi stays in the tray, where **How to refine** reopens the guide. The guide appears automatically only on the first eligible launch for a profile. Existing welcome markers and preferences require no migration.

The Tauri renderer places the instructions and text-field illustration in separate columns. The desktop host sizes the guide to 704 × 210 logical pixels so longer shortcuts fit on one row. It restores the compact review layout when the same window switches back to review. Both buttons and the Escape handler use the existing dismiss command. The title bar uses a native drag command that is available only while the guide is visible. The illustration requires no model request and can host a future animation.

The tray menu uses fixed row heights in its 230 × 141 logical-pixel panel. Both panels use the monitor work area to scale the window and WebView content proportionally if needed. Window dimensions round up to physical pixels within that area.

The bridge and tray tests, Rust Review gate tests, and locked Windows Cargo check passed. WebView2 previews verified that the five-key combination fits on one row and that both panels fit at 75%, 100%, and 125% WebView zoom. The 75% run simulated a smaller available work area. The Windows executable embeds the updated renderer assets.
