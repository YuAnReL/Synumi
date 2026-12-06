# Custom refinement style

The built-in styles cover common tones. A custom style lets users describe their preferred wording and tone in their own words, including combinations such as “Use short sentences and a calm, direct tone.”

## Settings and implementation

In the shared Windows and macOS Settings page, choose **General → Refinement → Refinement style → Custom style**. Enter a style description and select **Save general settings**. The field accepts multiple lines and is localized in English, Simplified Chinese, and Traditional Chinese. The host trims surrounding whitespace and accepts 1–1,000 characters for the selected custom style. The saved description stays available when switching to a preset.

The Tauri host stores the active choice and optional description in the existing refinement preferences. Existing profiles load without migration. When the custom style is active, the Rust refinement engine sends the description as a separate field alongside the masked draft. The editing instructions limit the description to wording and tone, preserve the current language rules and protected content, and keep the draft as the text to edit. The same flow applies when language conversion is enabled. Suggestions go through the existing review before they can be applied.

## Validation

- The 32 renderer and tray tests and four standalone review tests passed. Windows ran all 20 refinement tests and passed 27 Tauri host tests, with the optional public issuer probe skipped. The backend tests used the Windows target because the WSL environment lacked Linux OpenSSL development support.
- The locked Windows x64 check and isolated build passed. The embedded WebView2 Settings page rendered the custom option in all three languages, rejected empty and oversized descriptions, saved a multiline description with translation enabled, and restored it after restarting and after switching to a preset.
- Validation used synthetic text and loopback fixtures. Native macOS, live model output, and live-editor writeback were outside this validation.
