# Scripted Input

Scripted Input uses version 5 for ordinary text and media, version 8 for documents and version 7 for legacy whole-file workflows. Check version support before delivering a package to an older Synumi build.

## Author the node

For existing data use **Run when input matches**. For per-run entry choose **Always open, then enter input**. The generated form offers typing and pasting text, uploading or pasting an image or taking a screenshot, uploading or recording audio, and uploading video or documents. The user can stage up to eight attachments, including multiple documents, one audio clip and one shared image/video slot. Use [version 6](interactive-input.md) for a text/media form with custom controls. Use version 8 for documents. Launch settings stay local.

An interactive screenshot reaches scripted Input through `await input.read("$form", "image")`. A previously copied screenshot uses a declared clipboard alias and the image modality. Never declare `screenshot` or `$form` as an entry kind. Neither matching nor an Input script can capture the screen.

Use one Input node with a relative `script` path and a `sources` map from script aliases to entry kinds. The entry kinds are `focused_text`, `selected_text`, `clipboard`, `file`, and `microphone`. Use `selected_text` for a workflow that requires an actual selection. It yields empty input when there is no selection. Aliases use the same identifier rules as node IDs. The app binds each alias to a local entry of the specified kind. Keep absolute file paths, local entry IDs, permissions, and captured data out of the package.

Choose the required modalities before selecting acquisition methods. Text can use `focused_text`, `selected_text`, `clipboard`, or `file`. Images can use `clipboard` or `file`. Audio can use `file` or `microphone`. Video and documents use `file`.

`modalities` declares allowed outputs. `requires` declares the modalities that must all be present for a run to start. Use `text`, `audio`, `image`, `video`, or `document` (v8 only). Existing v7 inputs may still use `file`. Image and video share the `vision` field. A workflow may allow both and require at most one. The host checks the actual media type. For an either-or requirement, encode the alternatives in the script and require one usable field before returning `ready`.

The Input script is standalone JavaScript with `async function run(input, parameters)`. Use the resolved workflow parameters as the second argument. `input.read(alias, modality)` reads a bound entry. Omit the modality when the entry and node share exactly one supported modality. The host reads each resolved entry and modality once per attempt and reuses that snapshot on repeat calls. When matching external input, `input.lastCopyAgeMs` gives the age of the latest observed copy event or `null` when there was no event. Apply the 15-second policy with `<= 15_000`.

Synumi supplies submitted text, documents or media through `input.read("$form", modality)`. Use that built-in source without declaring a local entry. A form run also supplies its submitted modality as the fallback for a read through a configured alias. An `ok` read includes `source`, which identifies the actual alias or `$form`. Use `input.hasFormInput` to skip conditions that apply only to external sources, and apply the same content checks to all data. During a form run Synumi leaves external sources unread, `input.lastCopyAgeMs` is `null`, and form data carries no focused-input provenance.

A read returns `{ status: "ok", data }` or `{ status: "unavailable", code, reason }`. Use the latter for a normal miss such as stale clipboard content or an unreadable format. A permission, binding, or read failure rejects with a host error that can be handled explicitly if the workflow has a valid fallback. Input scripts get their data through these reads. Put later processing and external actions in the regular workflow nodes.

- Return `{ status: "ready", data }` when the data meets the workflow's requirements. The desktop host validates the payload and required modalities before starting the workflow.
- Return `{ status: "no_match", missingModalities, failedChecks }` when the rules yield no eligible input. List each missing required modality and at least one evaluated condition that explains the skip. Each check has a `condition` and a `reason`, plus `source` and `modality` where applicable. A rule applying to the entire input may have neither. A condition can fail with `missingModalities: []` when all required modalities were available but did not satisfy the rule.
- The host reports an `error` result for an unhandled read error, invalid script result, or execution timeout. Ordinary mismatches produce input diagnostics and end the attempt before downstream nodes run.

Write reasons in the user's language using actual observations. For a missed time condition, report the observed copy age or absence of a copy event. Report the clipboard's format only after checking it. Use concise reasons without copied text, file contents, or absolute paths.

## Microphone input

For a voice recording, use `"sources":{"voice":"microphone"}`, `"modalities":["audio"]` and `"requires":["audio"]` in a version 5 scripted Input. Read `await input.read(input.hasFormInput ? "$form" : "voice", "audio")`. Return the ordinary `audio` field. The built-in source needs no path or device identifier. Recordings use mono PCM WAV and stop after two minutes or 16 MiB, whichever comes first.

Choose **Always open, then enter input** to record at run time. The user starts recording explicitly. A form can also accept an audio file. Matching and listing workflows never activate the microphone. An external read without an explicit recording returns `unavailable` with code `recording_required`. Report a missing audio input or use a declared fallback. To check the actual source, record under **Input configuration**. This checks only Input with that recording. An Agent trial uses a supplied audio sample.

## Document input (version 8)

Declare `"sources":{"report":"file"}`, `"modalities":["document"]` and `"requires":["document"]`. Choose a form or bind a fixed file locally. For a single file, `result.data.document` is an immutable, locally parsed object with `format`, `status`, ordered `blocks` and `warnings`. When the form supplies multiple documents, that same field is a frozen array of those objects in attachment order. Use `const docs = Array.isArray(document) ? document : [document]` to inspect each one separately. Each file retains its own block numbering and warnings. Return the original `document` value unchanged, including the original array for a batch. File names and paths are unavailable to Input. The available formats are PDF text by page, DOCX body paragraphs and tables, all visible XLSX sheets, and UTF-8 text. Inspect warnings when status is `partial`. The host rejects a copy, a reordered array, a single element substituted for the entire batch, an unavailable document, or a request to read raw bytes. Keep any independent user question in `text`, declared separately. Use an explicit document wire from Input to each LLM that declares document. The engine renders all documents together in order for that step. Keep the original value intact. Do not copy document bodies into text, instructions, parameters or samples. Acquisition checks stay local. A full test or run sends the connected data to the selected provider.

```js
async function run(input) {
  const source = input.hasFormInput ? "$form" : "report";
  const result = await input.read(source, "document");
  if (result.status === "ok") return { status: "ready", data: result.data };
  return {
    status: "no_match", missingModalities: ["document"],
    failedChecks: [{ source, modality: "document", condition: "Readable document", reason: result.reason }]
  };
}
```

## File input

For existing version 7 workflows only, preserve the original file contract. Bind a source such as `{"document":"file"}` and read it with `await input.read(input.hasFormInput ? "$form" : "document", "file")`. Return the original file object in ready data. You may combine it with submitted text. Use metadata for matching and a downstream Program for reading or parsing the contents. A file can be 1 byte to 16 MiB. Empty, missing or oversized files cannot satisfy a required field. When the workflow only needs the old text or media conversion, keep its existing modality and version. Do not include an attachment or local path in the package.

## Example

This node uses an image copied during the last 15 seconds and falls back to a locally bound image file.

```json
{
  "id": "input",
  "name": "Image input",
  "description": "Use a recent copied image or a locally selected image file.",
  "type": "input",
  "script": "scripts/input.js",
  "sources": { "clipboard": "clipboard", "file": "file" },
  "modalities": ["image"],
  "requires": ["image"]
}
```

```js
async function run(input, parameters) {
  const failedChecks = [];
  const age = input.lastCopyAgeMs;
  if (age != null && age <= 15_000) {
    const copied = await input.read("clipboard", "image");
    if (copied.status === "ok") return { status: "ready", data: copied.data };
    failedChecks.push({
      source: "clipboard",
      modality: "image",
      condition: "The clipboard contains an image.",
      reason: copied.reason,
    });
  } else {
    failedChecks.push({
      source: "clipboard",
      modality: "image",
      condition: "A copy was observed within the last 15 seconds.",
      reason: age == null ? "No copy event was observed." : `The last copy was ${age} ms ago.`,
    });
  }

  const file = await input.read("file", "image");
  if (file.status === "ok") return { status: "ready", data: file.data };
  failedChecks.push({
    source: "file",
    modality: "image",
    condition: "The bound file can be read as an image.",
    reason: file.reason,
  });
  return { status: "no_match", missingModalities: ["image"], failedChecks };
}
```

Test a recent image, fallback to the file, and both conditions missing. Include clipboard text or video in an image workflow test. Verify the diagnostic points to the failed image condition and that only a usable image starts the workflow.
