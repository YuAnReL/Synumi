# Workflow validation feedback in the Dashboard Agent

## Problem

An authoring model can return malformed JSON, use the wrong node fields, omit a data wire, or propose a change against an old revision. Some failures ended the turn immediately. Others gave the model only a message key. Repeating the original description gave the model little guidance about which part of the proposal needed to change.

## How corrections work

The provider client separates successful completion of the response from decoding its JSON. All Dashboard Agent providers share the workflow action decoder and validator. The host checks a proposed draft or patch against the accepted state before updating the graph, launch condition, sample or revision.

On rejection the next authoring request includes a temporary `validation_error` object. It identifies the first detected problem with a code, a zero-based path and a correction hint. Some issues also identify the action, target type and required data field. For example, a missing text wire to Output at `definition.nodes[2]` prompts the model to supply the wire and shows an example of a complete pair of text wires. Routes determine execution order and do not supply data.

Diagnostics use fixed rules and numeric positions. They omit raw replies, parser messages, scripts and user text. The model receives the normal request context and must resubmit a complete action. The rejected proposal is discarded. Context compaction preserves the diagnostic separately from the last trial result. A valid action clears the diagnostic. A finish response alone cannot turn a rejected draft or patch into an accepted change.

The Tauri conversation loop can request up to two corrections per user message. Each rejected attempt that triggers a correction consumes one of the six action slots and leaves room for a replacement. The existing two-trial limit still applies. Users see progress in their interface language and can stop the turn. Extra requests can increase cost and latency. If repairs run out, the host surfaces the error and retains any valid work already accepted.

## Scope and compatibility

Only completed model replies qualify for this mechanism. Authentication errors, rate limits, timeouts and interrupted streams follow provider error handling. The existing context-limit fallback is independent. Standalone expectation generation and normal workflow execution do not enter this repair loop.

New Agent proposals require incoming wires for declared LLM inputs and text at Output. Existing graph loading, package formats, settings and frozen workflows need no migration. Structural checks cannot verify every branch or guarantee a model will correct an error. Use representative samples to test the resulting behavior.

## Verification

- Windows passed 83 backend tests and 60 desktop host tests. One optional metadata probe was ignored. The renderer passed 80 tests and built successfully. The locked host check and Windows release build passed. The extracted ZIP files matched the packaging directory by hash.
- On Apple Silicon macOS, 84 backend tests, 53 host tests and the locked host check passed in an isolated checkout.
- An isolated Windows WebView2 build used a loopback provider to exercise malformed JSON followed by a missing wire, stale patch recovery, repeated failures, an incorrect finish claim, an interrupted stream and cancellation during correction.
- With a synthetic first reply missing the final text wire, a local Qwen3.8 0.6B community model using the OpenAI-compatible endpoint supplied a valid replacement on its first correction. A separate run used the local model from the first request and passed without correction. Both manual previews of a synthetic Chinese sentence produced English output containing “black cat”.
- No remote model, macOS UI or live editor writeback was tested. The local tests do not establish success rates for other providers or prompts.
