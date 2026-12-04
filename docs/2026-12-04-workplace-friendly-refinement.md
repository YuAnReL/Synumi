# Workplace-friendly refinement

Workplace messages often need to raise a problem or give direct feedback. The **Workplace friendly** style softens frustration, sarcasm, and blame while keeping the issue, its impact, and the sender's request clear. It emphasizes next steps already in the draft and preserves accountability, refusals, deadlines, and urgency.

For example, “This is ridiculous. The report is still missing, and I need it by noon.” could become “The report is still outstanding. Please send it by noon.”

## Settings and implementation

In Windows and macOS, choose **Settings → General → Refinement → Refinement style**, select **Workplace friendly**, and select **Save general settings**. The Settings renderer shows the option in English, Simplified Chinese, and Traditional Chinese. The Rust host accepts `workplace_friendly` in the existing `refinement.style` preference, so existing profiles require no migration.

The shared refinement engine adds the workplace guidance to the editing instructions for the configured provider. The guidance applies to English refinement with language conversion off and to the chosen target language with conversion on. The refinement request still uses the shared protected-content validation and the desktop presents the result for review before Apply.

## Validation

- All 31 renderer and tray tests, 18 refinement backend tests, and four standalone review gate tests passed. On Windows, 26 Tauri host tests passed and the optional public-network probe was skipped.
- The locked Windows x64 Cargo check and release build passed. An isolated Windows WebView2 build rendered all three labels, saved the style with language conversion enabled, and restored the saved choice after restarting with a Simplified Chinese profile.
- The checks used synthetic input and local services. Native macOS behavior and wording from live model providers were outside this validation.
