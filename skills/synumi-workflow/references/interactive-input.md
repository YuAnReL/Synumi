# Interactive Input

Use graph version 6 when selecting the workflow should open a form. Each field lists its modality, label, whether it is required, and how the user can supply it. An optional hint is displayed near the field. Labels and hints can be strings or localized maps with an English fallback.

| Modality | Methods |
| --- | --- |
| `text` | `typing`, `paste` |
| `image` | `paste`, `file`, `screenshot` |
| `audio` or `video` | `file` |

Use a unique field for each declared modality. A form can use one of image or video, which share the `vision` field. The shortcut list offers form workflows without checking the current selection or clipboard. The app validates the data when the user presses Run. Use Show, Copy, or Review for output from a form.

```json
{
  "id": "input",
  "name": "Enter a note",
  "type": "input",
  "mode": "interactive",
  "modalities": ["text"],
  "fields": [
    { "modality": "text", "label": "Note", "required": true, "methods": ["typing", "paste"] }
  ]
}
```

For additional conditions, add `script: "scripts/check.js"` on the Input node. The same `async function run(input, parameters)` and return values as [scripted Input](scripted-input.md) apply. The only readable alias is `provided`, which returns a single submitted modality. Use `await input.read("provided", "text")` for text. `lastCopyAgeMs` is null. Return a structured `no_match` for unmet conditions and explain how to correct them. The form keeps the user's entries so they can revise and submit again.

Keep attachments out of the workflow package. Test by submitting a representative value, by leaving a required field empty, and by exercising any conditions in the optional script.
