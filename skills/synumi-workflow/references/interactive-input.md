# Interactive Input

Use graph version 6 to collect text and media from the user each run. Declare one Input with `mode: "interactive"` and one field per modality. Omit `sources`, `source` and `requires`. Each field lists its modality, label, whether it is required, and allowed methods. Labels and optional hints can be strings or localized maps with an English fallback.

Choose methods from the [input catalog](input-capabilities.json). Only rows without an `attachment_version` are available in a custom form. Every image field offers file selection, drag and drop, paste and screen capture. Use `["file", "paste", "screenshot"]` even when the user mentions only one method. For other modalities, include the requested methods.

The `screenshot` method opens Synumi's region selector when the user clicks the button. The user can annotate and double-click to return a PNG, then explicitly submit the form. Wire `vision` to a consumer of `image`. The same field accepts an existing image. The `microphone` method offers explicit recording and local playback. The resulting WAV is submitted through the `audio` field.

Use a unique field for each declared modality. A form can use one of image or video, which share the `vision` field. Select **Always open, then enter input** in the editor to use a version 6 form. The form checks that required fields are present before enabling Run, and the host validates submitted data. Use Show, Copy, or Review for version 6 output.

```json
{
  "id": "input",
  "name": "Take a screenshot and optionally add a question",
  "type": "input",
  "mode": "interactive",
  "modalities": ["image", "text"],
  "fields": [
    { "modality": "image", "label": "Screenshot", "required": true, "methods": ["file", "paste", "screenshot"] },
    { "modality": "text", "label": "Question", "required": false, "methods": ["typing", "paste"] }
  ]
}
```

For additional conditions, add `script: "scripts/check.js"` on the Input node. The same `async function run(input, parameters)` and return values as [scripted Input](scripted-input.md) apply. The only readable alias is `provided`, which returns a single submitted modality. Use `await input.read("provided", "text")` for text. `lastCopyAgeMs` is null. Return a structured `no_match` for unmet conditions and explain how to correct them. The form keeps the user's entries so they can revise and submit again.

Each modality declared on an LLM must be present when it runs. For an optional question, supply a suitable default in the Input script or branch on presence before the LLM. For optional media, route the missing case to a node that can run without it. The [screenshot example](../assets/screenshot/workflow.json) uses an [Input script](../assets/screenshot/scripts/input.js) to return the required image and a default question when the user leaves the text blank.

Keep attachments out of the workflow package. Test with and without optional fields, by leaving a required field empty, and by exercising any conditions in the optional script.
