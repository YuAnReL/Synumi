# Clipboard refinement on Windows

Some applications let users copy draft text but expose no readable draft to the Windows input connector. **Refine clipboard** gives those drafts an explicit entry point in the Synumi tray. The regular shortcut suggests this option if it cannot read the focused input.

The tray action takes one bounded snapshot of Unicode text from the Windows clipboard. The review card displays that snapshot before any provider request. **Refine** or **Enter** confirms the current preview and sends its original text to the configured provider. Later clipboard changes leave the preview and its request unchanged. A second confirmation, a stale review ID, or an expired review cannot start a request. [Windows clipboard data](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclipboarddata)

The same card shows the suggestion and allows local edits. **Copy suggestion** copies the text for manual paste. The clipboard draft has no focused-input identity or write target. Only verified input drafts can enter the existing Apply path. Escape, focus loss, and expiry discard the active clipboard review. Blank, unreadable, and oversized clipboard text show a local message.

The Windows portable build uses the existing Win32 bindings and WebView2. Existing settings and hotkeys require no migration. A future macOS connector could read plain text through `NSPasteboard` on the same explicit action and use the same confirmation and copy flow.

## Validation

- In the Windows WebView2 test build, the tray menu opened the Simplified Chinese confirmation card with a synthetic clipboard draft. The loopback provider received zero requests before confirmation and exactly one after confirmation. Replacing the clipboard while the card was open still refined the displayed draft. Editing and copying the result produced the expected text on the Windows clipboard.
- Escape before confirmation closed the card without a request. Switching apps closed the suggestion. A whitespace-only clipboard showed a prompt to copy text and made no request.
- The locked Windows x64 Cargo check and release build passed. On Windows, 20 host tests passed and the optional public issuer probe was skipped. All four standalone review gate tests and 22 renderer and tray tests passed. The portable ZIP contains the verified x64 release executable and the standard launch files.
- The Windows test harness opened the app's own tray menu directly. The Shell notification-icon gesture and live Pi and WeChat sessions were outside this check.
