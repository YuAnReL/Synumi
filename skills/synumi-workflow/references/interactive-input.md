# Interactive Input

Graph version 6 preserves workflow definitions with custom form fields. Each field lists its modality, label, whether it is required, and how the user can supply it. An optional hint is displayed near the field. Labels and hints can be strings or localized maps with an English fallback.

| Modality | Methods |
| --- | --- |
| `text` | `typing`, `paste` |
| `image` | `paste`, `file`, `screenshot` |
| `audio` | `file`, `microphone` |
| `video` | `file` |

The `microphone` method offers explicit recording and local playback. The resulting WAV is submitted through the existing `audio` field. Include `file` as a second method to also allow uploads.

Use a unique field for each declared modality. A form can use one of image or video, which share the `vision` field. Select **Always open, then enter input** in the editor to use a version 6 form. The form checks that required fields are present before enabling Run, and the host validates submitted data. Use Show, Copy, or Review for version 6 output.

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
