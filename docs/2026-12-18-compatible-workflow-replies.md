# Workflow replies from OpenAI-compatible models

## Problem

An unreadable first reply in the Dashboard could suggest that the user had omitted the input, processing steps or output. The same warning appeared if a later reply failed after Synumi had already accepted a draft. The provider can return an HTTP success and still produce incomplete JSON, a Markdown code block or an action with a different structure.

The previous authoring prompt asked every model to encode both the workflow and action arguments as strings inside JSON. In prompted JSON and JSON object modes, the compatible Chat Completions endpoint receives no action schema. This made a graph with many quoted fields particularly difficult for a small model to produce.

## Changes and compatibility

- For OpenAI-compatible services in prompted JSON and JSON object modes, the Agent requests nested objects and shows the action format for a new draft. A separate example covers a structurally valid draft awaiting a sample. Both the context budget and the actual request use the selected instructions.
- The authoring decoder accepts the original strings and normalizes nested objects for the existing action and graph validators. Missing scripts default to an empty list in these two modes. Graphs referencing missing scripts still fail validation. Revision, dependency and preview checks are unchanged.
- Provider code validates stream completion or the HTTP response envelope before decoding the final text. Only these two compatible modes can unwrap one complete unlabelled or JSON Markdown block. Extra prose, incomplete streams, refusals and multiple JSON values remain invalid. This also covers the model calls made during a workflow preview. JSON schema and other providers keep their existing formats.
- The Dashboard distinguishes failure before a draft is available from a failed follow-up with a retained draft. It still restores the original request on a failed submission. No new retries, settings changes, model dependencies, package migrations or automatic publishing are involved.

## Verification

The Windows backend suite passed 80 tests. The renderer build and 80 frontend tests passed. The locked Windows host check passed and 59 host tests passed with the optional public metadata probe skipped. The standard Windows release build succeeded. The GNU executable imports WebView2Loader.dll, so the local ZIP includes that DLL from the release directory. All extracted files matched the staging directory.

An isolated Windows WebView2 release build used llama.cpp on loopback with the [piskle Qwen3.8 0.6B community distillation](https://huggingface.co/piskle/Qwen3.8-0.6B-GGUF), Q8_0, thinking off, temperature zero and a 4,096-token output limit. A synthetic Chinese request asked for a form that translates text into English and displays the result. The previous backend returned an output error in prompted mode. During development, the model also produced fenced JSON, omitted an unused scripts array, copied a concrete example and returned an unrelated object on a follow-up. The final template uses task placeholders.

Both prompted JSON and JSON object modes opened a one-field draft without an invalid-response notice. A manual sample preview of “这是一只黑猫。” included “black cat” in both modes. External script actions were disabled and nothing was published. The standard instance was already running, so UI checks used a separate application identifier and test profile.

## Limits

These checks do not establish which response the original remote service returned. The local model still failed to produce valid arguments under strict JSON schema. A shorter translation request also produced a draft missing an output wire in a backend experiment. A valid graph alone cannot establish that the generated workflow meets the user's intent. Check a representative sample before publishing. No macOS UI, live editor writeback or remote provider was tested.
