# Windows Terminal selection refinement

Windows Terminal exposes selected screen text through UI Automation. Drag to select a draft and press the regular refinement shortcut. The review opens on the selection and the suggestion can be edited and copied for manual paste.

The Windows connector recognizes the Terminal window by its native class and executable, then reads a single nonblank range from the focused text pane in that process. The capture holds only the selected text. It uses the existing window identity and UI Automation path, and a hash of the original selection lets review verification detect stale text before and during review. The Windows connector and the existing review flow both guard copy-only captures against writeback.

Terminal returns empty grid cells as ASCII spaces. For multiline selections Synumi removes trailing ASCII spaces from each selected line, including the last one, and keeps line breaks, blank lines and indentation. The text API represents typed trailing spaces and empty cells identically, so this cleanup also removes deliberate trailing ASCII spaces in multiline selections.

Existing Windows settings and shortcuts work with this capture path. The feature covers selected screen text in Windows Terminal, including when it hosts Pi Agent. Access to an unselected Pi draft would require Pi's editor integration. Console Host and other terminal emulators need their own validation. A future macOS connector would need a corresponding Accessibility selection reader for each supported terminal.

## Validation

- A read-only UI Automation probe on Windows Terminal 1.25.3131.0 matched 51 single-line samples and found the full three lines in 34 multiline samples, including the terminal's trailing padding. Clearing the selection returned zero characters. The clipboard sequence did not change during these tests.
- A separate check against the real Windows Terminal integration fixture confirmed the native class, process, focused-pane control type and UI Automation path used by the connector.
- The locked Windows x64 Cargo check and release build passed. Windows ran six connector tests and 20 host tests, with the optional public issuer probe skipped. All four standalone review gate tests and 22 renderer and tray tests passed. The portable ZIP contains the standard x64 executable and launch files.
- An isolated Synumi build and loopback provider were started for a manual shortcut and clipboard check. The full live shortcut-to-copy flow still awaits a completed manual run.
