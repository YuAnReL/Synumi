# Shortcut guide and tray menu

The refinement shortcut already handles recent clipboard text when Synumi cannot read the focused input. The separate tray command offered a second entry point with its own confirmation and could read older clipboard text. The tray now offers Settings, How to refine, and Quit. The host accepts clipboard drafts only through the shortcut and uses the focused window to track the review.

The guide covers three ways to start. Users can place the cursor in a supported input, select the text to refine, or copy the text and press the shortcut within 15 seconds when the input cannot be read. It shows the configured shortcut and explains when Enter applies the suggestion and when it copies the suggestion for manual paste. It is available in English, Simplified Chinese, and Traditional Chinese.

Existing settings and welcome markers require no migration. Users can reopen the guide through How to refine in the tray. The Windows clipboard listener and focus checks implement the existing shortcut policy. A future macOS version can reuse the guide and apply the same policy through its own clipboard and accessibility APIs.

## Validation

The Node bridge and tray suites passed 24 tests. The Windows host passed 24 tests, including draft precedence, stale and unreadable clipboard text, copy-only review, and cancellation. The optional public issuer probe was skipped. All four standalone review gate tests and the locked Windows Cargo check passed.

On Windows, an isolated build opened the first-launch guide and reopened it from each localized tray menu. Its embedded WebView2 rendered all three instructions and the configured shortcut without clipping. Each tray showed the three expected actions. Clipboard behavior was covered by automated tests with synthetic text.
