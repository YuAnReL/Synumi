# ChatGPT responses without a Content-Type header

Two Windows HTTP clients received HTTP 200 with a complete ChatGPT event stream and no `Content-Type` header. Synumi rejected the response before reading the body. The first event was `response.created` with `status: in_progress` and `output: []`. A later `response.completed` carried the result, and replaying the same body through the existing parser and refinement validation succeeded.

The Rust refinement backend now passes a successful ChatGPT response with no `Content-Type` header to the existing server-sent events parser. The parser still requires a complete `response.completed` event and a valid assistant result. The refinement engine validates the result and protected text before returning a suggestion. An explicit incompatible media type is rejected. API-key providers still require JSON.

The ChatGPT account transport sends `stream: true` as required by the Sign in with ChatGPT flow. The desktop displays the finished suggestion after validation. Existing account and model settings require no migration. [OpenAI account inference documentation](https://developers.openai.com/siwc/token-sharing-open-source/models-and-inference)

All 13 backend tests passed on Windows. Loopback cases covered an initial empty output array, a keepalive, missing or truncated completion, unframed JSON, explicit incompatible or empty media types, and protected text removed from the final result. The locked Windows Tauri host check also passed.

An isolated Windows program linked to the updated refinement library made one live request with the configured ChatGPT account, `gpt-6-luna`, and a fixed synthetic draft. The validated suggestion matched the expected revision. The live log recorded the result and timing without recording credentials or response headers. The live check exercised the refinement backend, and the loopback test verified the missing-header branch directly.
