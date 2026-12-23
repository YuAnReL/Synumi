# Synumi workflow format

Use the user's language for names, prompts, labels and explanations. Establish the source of each run's input, the fixed processing steps and how the result reaches the user. Ask only when an ambiguity changes behavior. For an unspecified text source prefer selected or focused text. Default to a visible result. Preserve unrelated nodes, scripts, settings and parameter values when revising a workflow.

## Choose input and launch

Use the [input catalog](input-capabilities.json) for the exact combinations. Each `entries` row describes a script source and its readable modalities. Each `forms` row lists the controls for a modality and the field to wire. A row with `attachment_version` requires that version of scripted Input. Other rows support custom form fields.

- For user input on each run, choose **Always open, then enter input**. Use [interactive Input](interactive-input.md) version 6 for text and media. Combine required and optional fields on one Input. For example, “take a screenshot” needs a user-initiated image control. “Record my voice” needs a user-initiated audio control.
- For existing data, choose **Run when input matches** and use [scripted Input](scripted-input.md) version 5. “Use the screenshot I copied” reads an image from the clipboard. Put selection rules and fallbacks in the Input script. A scripted workflow can also use the built-in form.
- For parsed documents use [document Input](scripted-input.md#document-input-version-8) version 8. Choose a form for per-run uploads or matching for a fixed binding. Preserve version 7 only for [existing whole-file workflows](../assets/document/workflow.json). Use versions 3 and 4 for older importers with standalone and npm programs respectively.

Local acquisition is independent of model support. Keep the requested controls when the model is unknown or text-only. Explain which downstream steps need another model. Matching and preview cannot start screen capture or recording. Launch conditions, model selection, local bindings and shortcuts stay outside the graph. Respect the user's existing choices.

Every image form field offers file selection, drag and drop, paste and screen capture (`"methods":["file","paste","screenshot"]`). All four use `vision`. A Program receives `input.vision.path` and can forward the image with `return {vision: input.vision}`. An image-only LLM declares `"modalities":["image"]` and receives a `vision` wire. Add `text` and its wire only for actual text input. Synumi encodes the image for the selected API. Keep provider request fields and base64 payloads out of the graph.

Use a root such as `{"version":5,"name":"Title","nodes":[...],"routes":[...],"wires":[...],"parameters":{...}}`. Omit `parameters` when the workflow has no adjustable values. Node IDs, branch exit names, parameter keys, and script basenames use 1–64 ASCII letters, digits, underscores, or hyphens. Node IDs are unique. Names are non-empty, single-line labels.

## Graph and data

- Use exactly one Input and one Output. Every node is reachable from Input. All paths end at that same Output, and the graph is acyclic.
- `routes` determine execution order. Each entry has `from` and `to` node IDs. Every non-Branch node has one outgoing route except Output, which has none. Branch routes carry an `exit` and have one route per declared exit. The runner follows one path per run.
- `wires` carry one named field, with entries such as `{"from":"input","to":"summarize","field":"text"}`. A wire may skip steps along an execution path. Only nodes that ran can supply data. Give each receiving node at most one active source per field on a given path. For a Branch wired directly to an immediate target, that wire is active only on a matching exit.
- Data is a dictionary with optional `text`, `audio`, `vision` and (v8) `document` fields. Legacy version 7 has a `file` field. Fields do not automatically carry through to the next node. `text` is a string, even when it contains serialized JSON, Markdown, or CSV. A program reading JSON should parse and validate the shape requested in the upstream prompt. `audio` and `vision` are objects such as `{"path":"input.wav"}`. Vision covers both pictures and video.

## Node types

Every node declares `id`, `name`, and `type`, with the following fields for its type. Write a short `description` for every node you author, including Input and Output. Explain the node's purpose in the user's language. Synumi displays this description next to the node. Use a string or a locale map with an `en` fallback, with at most 512 UTF-8 bytes per description. Existing workflows can omit the field.

| Type | Fields and behavior |
|---|---|
| `input` | Version 6 uses `mode: "interactive"`, `modalities`, `fields`, and an optional `script`. Versions 5, 7 and 8 use `script`, `sources`, `modalities`, and `requires`. Versions 3 and 4 use `source` and `modalities`. Their legacy `focused_text` falls back to recent clipboard text, `clipboard` reads recent text, and `file` uses a local file selected in Synumi. Image and video share `vision`. |
| `llm` | `instructions` is the prompt. `modalities` lists the fields the model consumes, using `image` or `video` for the expected vision media. Wire all fields it requests. Check the actual provider and model support before using audio, pictures, or video. Route media to different nodes when their requirements differ. The node emits only `text`. Write its prompt for the shape the next node expects. |
| `program` | `script` is a relative path such as `scripts/format.js`. The synchronous `run(input, parameters)` returns a dictionary with the fields it produces. Use a standalone script for workflows without npm dependencies. With npm dependencies, export the function from an ES module and use static imports. |
| `branch` | `cases` is an ordered array of `{"when":condition,"exit":"name"}`. The first match wins. `default` names a separate exit used when all cases miss. At least one case is required. Branch can send on the data it receives, through explicit wires. |
| `output` | `action` is `show`, `copy`, `write_back`, or `review`. Every path supplies non-blank `text`. `show` displays it and `copy` writes it to the clipboard. `write_back` requires writable focused input and user confirmation. `review` asks for confirmation and offers copy when the captured input cannot be edited. |

Supported conditions are `{"op":"present","field":"text|audio|vision|file"}` using one real field name, `{"op":"empty_text"}` for missing or blank text, `{"op":"equals","value":"literal"}`, and `{"op":"contains","value":"literal"}`. Combine them with `{"op":"all","conditions":[...]}`, `{"op":"any","conditions":[...]}`, or `{"op":"not","condition":{...}}`. Text comparisons are case-sensitive. If a condition depends on parsed JSON or a setting, first use JavaScript to produce a value that the Branch can check.

## Document input (version 8)

Use a `file` source to acquire a `document`. The Input result contains the parsed document and may also contain an independent question in `text`. See [the document Input example](scripted-input.md#document-input-version-8). On clients supporting document inference, wire `document` directly from Input to each LLM declaring `document`, exactly once per consumer. A wire can skip intermediate steps. Each such LLM requires a live batch, uses the model's text capability and emits only `text`. No independent text input is needed unless declared. Never wire documents to Program, Branch or Output, use document conditions, send raw files or request writeback.

Each connected LLM receives the complete batch in one request. The JSON input's `document` string has a `documents` XML root containing `document` elements with one-based `id`, `format` and `status`. Use these IDs for attribution. There are no filenames. Text and DOCX use `body`, PDF preserves `page` numbers, XLSX preserves `sheet` names and cell coordinates in Markdown tables. Check `partial` status and warnings before drawing conclusions. Require complete documents in the Input script when omissions are unacceptable. `text` and `parameters` stay separate. The encoded JSON input is limited to 1 MiB. Never split the batch or insert raw material into the prompt. See [the document LLM example](../assets/document-llm/workflow.json).

## Whole files (version 7)

For legacy workflows, use the scripted Input contract with a file source alias and include `file` in Input modalities. A `file` wire carries one read-only snapshot from Input or Branch to Program or Branch. A Branch can test `{"op":"present","field":"file"}`. Use a separate text wire for an optional user question. Never wire a file to LLM or Output. A Program cannot return a file. Output actions are `show`, `copy` and `review`.

In a synchronous Program, pass the actual `input.file` object, which has `name` (basename) and `size` (bytes). Copying those fields loses read access. Do not pass a path. Avoid putting private content in logs, exceptions or network requests. History can contain derived text and generated artifacts. Retest with a newly chosen file.

- `synumi.readFileText(input.file)` decodes strict UTF-8 up to 1 MiB, removing a leading BOM. Use `JSON.parse` for JSON or a compatible CSV library for CSV.
- `synumi.readFileBytes(input.file, offset, length)` returns a Uint8Array copy. Use a zero-based byte offset and a length from 1 to 262144 within the file. Clamp the final chunk to the remaining bytes.
- `synumi.extractDocument(input.file, options)` reads PDF text by page, DOCX body paragraphs and tables in order, or XLSX rows. The result has `format`, `status`, `blocks`, `warnings`. Inspect the actual format. PDF accepts `{pages:[1,3]}` (increasing, one-based, default all). Blocks have page and text. DOCX accepts no selection and returns paragraph text or a table's rows of strings with a body index. For XLSX use `{sheet:"Orders",range:"A2:D20"}` or default to the first visible sheet and its populated rectangle. Each row has sheet, row and cells. Each cell has one-based column, raw string value or null, kind and a formula flag. No formula evaluation, external lookups, rendering, macros or OCR.
- Incomplete extraction throws by default. Only use `allowPartial:true` when the user permits omissions. For `status:"partial"` show warnings with the affected pages or cells and carry them through to the final result. Encrypted, empty and unreadable content can still fail. Budget up to 512 PDF pages, 10,000 selected cells and 1 MiB of extracted blocks. Select a smaller range or reduce locally before returning text (128 KiB). Never silently truncate.

## User-adjustable parameters

Each entry in the root `parameters` object has a stable key, `type`, `label`, and typed `default`. Add a `description` when the purpose or units need clarification. Labels and descriptions can be strings or maps keyed by locale with an `en` fallback.

Types are `boolean`, `text`, `number`, and `choice`. Only `choice` defines `choices`, an array of `{"value":"key","label":"Display name"}` entries. The default must be one of the listed values. Omit `value` for a new setting. A saved `value` overrides the default even when it is false, zero, or an empty string. Preserve existing values unless the user asks to change them. For an explicit reset, set `value` to the default.

For multi-line text, include `"multiline":{"max_chars":1000}`. The limit supports 1–1,024 characters, and leading and trailing whitespace is trimmed for execution. An optional `when` object such as `{"parameter":"style","equals":"custom"}` makes the field visible and required when the named choice parameter has the specified choice value. While hidden, the workflow keeps the stored value and omits the key from the execution parameters.

In JavaScript, the second argument contains the resolved values. An LLM receives them in the `parameters` object alongside its input text. Reference the keys in its prompt so the values have a defined effect. Keep parameters independent of provider credentials.

## JavaScript and testing

Use JavaScript for deterministic processing, LLMs for interpretation or writing and Branch nodes for decisions. Expose user-adjustable settings as parameters. For matching, test a successful acquisition and a skip and explain missing modalities and failed checks. Check representative branches and summarize the paths actually verified. A supplied media sample cannot verify native capture.

The host provides `synumi.workspace`, `synumi.readText(path)`, `synumi.writeText(path, text)`, `synumi.readBase64(path)`, `synumi.writeBase64(path, encoded)`, and synchronous `http(url, {method, headers, body})`, which returns `{status, text, base64}`. Relative paths are resolved inside this run’s workspace. File reads and writes, including media paths passed to an LLM, are confined to the workspace during trials and normal runs. Use workspace files for intermediates. Synumi handles user-selected input files through the Input node. Draft tests with real actions disabled block program HTTP calls and clipboard delivery. LLM steps still call the configured provider.

For PNG results in **Always open, then enter input** workflows, route the final Program directly to a `show` Output and wire its `text`. Write each PNG with `synumi.writeBase64(name, encoded)` in that Program and return, for example, `{text:"Two images", files:["left.png","right.png"]}`. Keep the text non-blank. The form shows only the listed images in array order in its standard result strip. Users can save one or all. The optional `files` list is local to this result, never a wire or a layout setting. Omit it for intermediates and clients without PNG result support. Older clients reject this return shape. Draft tests keep generated files in the run record.

Use up to 16 distinct PNG basenames, each with a stem of 1–100 ASCII letters, digits, underscores or hyphens, excluding reserved Windows device names. Each PNG can be up to 16 MiB. Keep the set within 32 MiB and 32 million pixels combined, with neither dimension above 16,384 pixels. Limit processing to fit the script time and memory budgets.

Use ordinary JavaScript for exact calculations, validation, and format changes. Test each downstream parser with the actual upstream text it will get. Include an example that exercises the default exit. For workflows that use media, confirm which file type reaches each model step. Synumi inherits the global provider unless the user picks a saved profile for the workflow.

## Package

A `.synumi` file is a ZIP containing one `workflow.json` at its root and the referenced `scripts/<name>.js` files. Keep JavaScript in the files and exclude inline `scripts` and `dependencies` maps, a parent directory, credentials, samples, editor sessions, and local configuration. The limit is 1 MiB for the definition, 64 KiB for each script, and 8 MiB for the archive.

Version 4 requires `dependencies/package.json` and `dependencies/package-lock.json`. Versions 5, 6, 7 and 8 include them when program nodes use npm. Declare exact direct versions. The lockfile uses npm lockfile version 3 and records registry URLs and SHA-512 integrity values for the full dependency tree. An external authoring tool can generate the lock in the dependencies directory with `npm install --package-lock-only --ignore-scripts --registry=https://registry.npmjs.org/`. The share file carries metadata and source. Synumi prepares local package files after import.

Use pure JavaScript ES modules from the public npm registry. Give each program a synchronous `export function run(input, parameters)` and use static imports. Choose libraries with an explicit ESM entry, relative JavaScript modules, and portable dependencies. A workflow runs with the versions in its own lockfile. Synumi loads module source from the local cache, while the script accesses files through the workspace APIs above.
