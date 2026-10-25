# Completed output items in subscription streams

Date: 2026-10-18 (Asia/Shanghai).

## Problem and evidence

After the composer capture fix, the user reached “Refinement unavailable” with `invalid_model_output`. An unchanged synthetic Chinese draft passed a local loopback test, so Chinese input alone did not reproduce this failure.

The user authorized at most two synthetic live requests for diagnosis and verification. The first used the current ChatGPT subscription and GPT-6 Luna with reasoning `none`. It returned HTTP 200, `text/plain`, normal text-stream events, `response.output_item.done`, and a successful `response.completed` with an empty `output` array. The old parser read only that final array, so it rejected the response after 3,411.23 ms. No composer input was read or modified. Only allowlisted structure, counts, validation results, and timings were recorded; raw response text and credentials were not saved or printed.

The [official Responses streaming reference](https://developers.openai.com/api/reference/resources/responses/streaming-events) documents completed output items in `response.output_item.done` and response-level completion in `response.completed`. The observed omission of repeated terminal output is empirical subscription-route behavior; the documentation example normally repeats the output.

## Change and invariants

`backend/providers/openai_chatgpt.py` now retains output item identities and their completed values within one bounded HTTP stream. A stable response ID is required before item events. Added and done items must match by index, ID, type, and role. Duplicate IDs, duplicate events, index gaps, unfinished items, unsupported output types, and changed response identities are rejected.

Only after a matching `response.completed` may its explicitly empty output array be filled from the completed items. If the terminal response repeats output, it must agree with those items. The same existing completed-message, assistant-role, JSON-object, single-refinement-field, nonempty-text, size, and protected-token checks then run. Refusals, multiple assistant messages, incomplete/failed requests, deltas without completed items, truncated streams, and damaged protected content still fail. No model retry or automatic approval is added. HTTP size/deadline limits, token transport, account handling, configuration, and review decisions are unchanged.

The usual response with a full terminal output remains supported, including the existing completed-only synthetic fixtures. Reasoning items retain their output positions but do not become refinement text. No database migration or protocol change is needed.

## Validation

- A synthetic item stream with omitted terminal output fails against the pre-task parser and succeeds against the new parser.
- Python suite: `python3 -m unittest discover -s tests -v` — 95 passed.
- Electron Node: `npm --prefix frontend/ui/electron test` — 30 passed.
- VS Code Node: `npm --prefix frontend/ui/vscode test` — 66 passed.
- Native Windows Python provider, refinement, and worker tests — 37 passed.
- Regression cases cover omitted/repeated/conflicting terminal output, unchanged Chinese, protected literals, reasoning indices, missing/late/changed response identities, mismatched item IDs/indices, duplicates, unfinished items, multiple messages, tools, refusals, invalid JSON/schema, and failed/truncated streams.
- The second and final authorized live request used the new source with the same synthetic mixed English/Chinese input and protected inline literal. It succeeded in 9,588.84 ms, returned changed wording, and preserved the Chinese and literal. The terminal output was again empty; one completed assistant message supplied valid refinement JSON. Usage was 218 input tokens and 51 output tokens. This is backend refinement time, excluding composer capture, account loading, and worker startup.
- The active native build's provider was compared byte-for-byte with the pre-task source, backed up under ignored `data/`, and atomically synchronized after a concurrent-change check. The installed module matches the tested source. A fake item stream through that exact packaged Windows worker passed JSON, Chinese, and protected-literal validation with zero live model calls. Each refinement uses a new Python worker, so restarting Electron or signing in again is unnecessary. An already-open failure card still needs to be cancelled before starting a new review.
- `python3 tools/package_extension.py` generated the compatibility VSIX after tests; it was not installed. Focused source/test diffs, documentation links, whitespace checks, and `git diff --check` passed.

No third live request was made. These checks establish synthetic real-provider refinement, not a live-editor Apply action. No renderer/browser behavior changed in this task, so browser checks were not required.
