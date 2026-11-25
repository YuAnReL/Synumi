# Windows feedback when draft capture fails

## What happened in WeChat

With WeChat 4.2.0.53 focused on File Transfer Assistant, the Windows accessibility tree exposed a window and panes. The focused UI Automation element was a keyboard-focused Window backed by `Qt51514QWindowIcon` and lacked Text and Value patterns. The Win32 focus handle belonged to the same Qt window class, and MSAA returned the client role for focus. The connector waits for a focused UI Automation Edit or Document or a supported native Edit. This composer failed that check, stopping capture before any model request. The baseline stayed quiet because the host required a draft snapshot to show a failure.

Copy suggestion requires a readable, verifiable selection in an editable control. The tested WeChat composer exposed no such selection or supported write interface.

## Behavior and implementation

The Tauri host records the foreground window when the shortcut fires. The Windows connector checks that window before capture, and the host cancels the pending request if focus moves to another app. When capture fails while the source is still active, the localized error card appears near the source window without taking focus. The card expires after about four seconds and closes early if the user switches apps. The shortcut stays quiet when Synumi verifies there is no text to refine.

A capture failure ends the job before the model or review stages. Successful captures pass through protected-content validation. Writeback requires explicit Apply and verification of the input and original text. Copy suggestion uses the verified selection when available. Existing profiles work with this change. The Windows connector owns window identification and validation. A future macOS connector can distinguish unavailable capture, no eligible draft and stale focus using its own accessibility and window APIs.

## Validation

- In the interactive Windows session, the baseline showed no popup for the synthetic WeChat draft. The isolated build showed the Simplified Chinese message without stealing focus. WebView2 hid the editor and Apply button for this notice. The notice expired with WeChat active and closed early on app switch. The loopback service received zero WeChat requests.
- In a synthetic WinForms Edit, the loopback provider received the selected sentence and returned a suggestion. The input kept the original until Enter explicitly applied the review, and the surrounding paragraph was preserved. The same shortcut stayed quiet in the verified empty Edit.
- The locked Windows-target Cargo check and isolated release build passed. On Windows, 17 host tests and 5 connector tests passed. The public issuer probe was skipped as configured. All 3 standalone review gate tests and 21 Node renderer and tray tests passed.
