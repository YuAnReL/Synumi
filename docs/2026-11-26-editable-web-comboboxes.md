# Editable web combo boxes on Windows

Edge exposes the Google Search field as a UI Automation `ComboBox`. Synumi's capture and read checks previously accepted text exposed as `Edit`, `Document`, or a supported native editor. The Windows connector now also considers combo boxes across applications. [Microsoft's ComboBox conventions](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-supportcomboboxcontroltype)

The same control-type check is used during capture and verification. For a combo box, the focused element must expose a text document through `TextPattern` and a writable string through `ValuePattern`. The connector compares both views of the draft and checks that replacing the text can preserve the field's structure. This covers editable ARIA combo boxes and HTML inputs with `datalist` when they expose these capabilities. Fixed-choice controls can expose a settable value even though they lack an editable text document.

An autocomplete list can disappear as Review takes focus. The context check excludes only separate lists that UI Automation explicitly associates with the current combo box. It still checks the input's identity, original text, writer, and surrounding context. Apply requires explicit approval and a matching draft. The connector confirms the resulting text by reading it back. The browser keeps control of search submission.

Existing settings and portable profiles work without migration. The implementation uses Windows UI Automation. A macOS connector would need to verify the equivalent focused element, editable text, and writable attribute through macOS Accessibility.

## Validation

- On Windows in Edge InPrivate, Google Search generated and applied the correction with its autocomplete list open and closed. Escape kept the original draft. Apply left the browser on the Google homepage.
- The [browser fixture](../frontend/ui/tauri/test/web-inputs.html) covered a plain search field, an ARIA combo with suggestions that close when it loses focus, and a `datalist` input. All successfully wrote back after Apply. The ARIA combo also preserved the prefix when only the selected sentence was refined. The mock provider received no requests for the read-only combo, fixed-choice select, selection button, password, or combo with an embedded button. A draft changed by the page during review remained intact when the review was rejected as stale.
- The locked Windows x64 Cargo check and release build passed. On Windows, 17 host tests and 5 connector tests passed. The optional public issuer probe was skipped. All 21 renderer and tray tests passed.

The browser checks used synthetic drafts and a loopback model fixture. Other browsers and combo boxes that expose different accessibility structures still need live verification.
