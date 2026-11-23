# Synumi desktop and README localization

Synumi offers its desktop interface and README in English, Simplified Chinese and Traditional Chinese.

## Interface

**Settings → General → Interface language** applies and saves a selection immediately. **System language** uses the first supported language in WebView2's preferred-language list and falls back to English. Regional editions use the matching base language. Chinese script and region determine which Chinese catalog to use.

The same message catalog covers Settings, the tray, the shortcut guide and Review. Page text, tooltips, labels for assistive technology and app-authored status messages use the catalog. The draft editor derives its direction from the draft itself.

The Rust host stores `ui_language` in the existing `preferences.json` and serializes language saves with other preference writes. Existing profiles with an absent or unsupported selection use **System language**. Draft translation, style and shortcut preferences have separate controls. The Review state carries a stable message key for the renderer alongside the existing English notice text.

## README

The root README is in Simplified Chinese and links to the English and Traditional Chinese editions under `docs/readme/`. Each edition links to the other two and includes the quick start, supported inputs, privacy, build instructions, architecture, compatibility and validation. The worked example stays in English to show what Synumi refines.

## Validation

- The Node bridge and tray suite covers catalog completeness, locale matching, fallback from unsupported languages, language save failure, pending Settings edits and the Review and tray language paths.
- The locked Windows x64 Cargo check and release build succeeded using the existing WSL cross-toolchain. The three standalone Rust Review gate tests passed.
- An isolated Windows WebView2 test verified all three language choices, fallback from a previously saved unsupported value, rejection of a removed choice, and persistence of the Traditional Chinese guide after restart. It also checked that the guide fit in all three languages and that the Japanese draft target persisted.
- A local check resolved 25 relative links across all three README editions. `git diff --check` passed.

Windows and WebView2 system text, the detailed diagnostics returned by some provider and account operations, and the linked developer guides can still appear in English. The validation used a test profile and did not require live editor or model access.
