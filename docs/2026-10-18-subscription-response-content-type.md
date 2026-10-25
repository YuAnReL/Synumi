# Subscription response content-type compatibility

Date: 2026-10-18

## Failure and evidence

After enabling direct ChatGPT-plan refinement, the user saw `invalid_model_output`. An explicitly authorized diagnostic sent one synthetic mixed English/Chinese draft with a protected inline literal. It recorded only response structure and timing, without reading the user's composer or saving response text or credentials.

The request returned HTTP 200 with `Content-Type: text/plain` and no content encoding. The provider rejected the header after about 2.80 seconds, before reading any response-body bytes. That timing is not the complete model-generation latency, and no conclusion about the body format can be drawn from this trace. The diagnostic did not establish a protected-content failure. A separate fake stream reproduced the same rejection with that header and an otherwise valid completed SSE response.

The earlier hypothesis about a missing message `status` was withdrawn after reading the complete official example. Message-status checks are unchanged.

## Change and safety

`backend/providers/openai_chatgpt.py` now permits `text/plain` as well as `text/event-stream` to reach the existing SSE parser. Header compatibility alone never produces a suggestion: a terminal successful event, one completed assistant text response, strict refinement JSON, and the existing protected-literal and size validation are still required. Plain error text, ordinary JSON outside SSE, incomplete streams, refusals, unexpected tools, and damaged protected content remain failures. Other MIME types remain rejected. Redirect handling, time limits, credentials, selected model, and explicit Apply behavior are unchanged. No request retry or provider fallback was introduced.

## Validation and rollout

- Python suite: 90 tests passed, including new regressions for valid SSE under a plain-text header, invalid/plain errors, partial streams, protected-content corruption, and other MIME types.
- Electron Node suite: 27 passed. VS Code Node suite: 66 passed.
- Native Windows Python: 32 provider, refinement, and worker tests passed.
- An owned fake stream through the actual packaged Windows provider reproduced the header rejection before the change, then succeeded after synchronization; the synthetic Chinese prose and protected inline literal were preserved. These checks made no external model request.
- The active provider was checked byte for byte against the pre-change source, backed up under ignored `data/`, and atomically replaced with the tested source after a concurrent-change check. The resulting packaged module matches the repository source. No app restart, account change, or model-configuration change was needed.
- Focused source/test diffs and `git diff --check` were reviewed.

This is a Python-provider change; renderer/browser behavior was not modified. No new browser test was required. Only the one authorized real request was made. A successful real refinement after the fix has not yet been established; the server body must still pass the same validation on the next user-requested refinement.
