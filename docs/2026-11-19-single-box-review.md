# Single-box review

The shortcut opens a compact review window matching the approved glass design. The rainbow outline bounds the editable suggestion and a single round Apply button fixed in the lower-right corner. Text uses the full width above Apply and can share its row when it fits. If wording would cover Apply, the full-width text field scrolls above it. Loading and error messages use the same space.

Click ↵ or press Ctrl+Enter to apply the current wording. The host verifies the source input, writes the approved text, and leaves it unsent. Press Escape with the popup focused to close it and keep the original. Unchanged suggestions still require a decision, and Apply is unavailable while loading, on failure, and for empty edits. Settings is available from the Electron tray.

The shared renderer supplies the layout and offers one visible action in the ready state. The Tauri and Electron hosts size the frameless review to 624 × 88 logical pixels and use transparent corners. Visible review content requires no new assets, and stored settings and the decision protocol require no migration.

Tauri staging, the bridge test, and an offline Cargo check for the Windows MSVC target passed. The 52 Electron Node tests and native Windows renderer smoke test passed with synthetic input. The renderer test checked the single-box layout at 320 pixels wide, manual edits, and explicit click, keyboard, and dismissal behavior. This validation did not launch the Tauri executable or test live input writeback.
