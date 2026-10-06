# Word Refiner Message Review

Refine each submitted Codex message with an LLM, compare both versions in a VS Code dialog, and choose **Send refined**, **Send original**, or **Don't send**.

Direct mode reviews text entered in the chat composer. Title generation, temporary and subagent threads, tool responses, and structured replies to Codex's question UI pass through without refinement or a dialog. Plain text typed into the composer, including follow-ups while Codex is working, still requires review. Version 0.3.1 discovers the Python runtime in the project's `hooks/` directory. Install the updated companion and reload the window when upgrading from the earlier directory layout.

Open the Word Refiner project in the same workspace environment as Codex. After installing this update, run **Developer: Reload Window**, then **Word Refiner: Enable Direct Refinement**, and reload once more. The command saves the previous `chatgpt.cliExecutable` application setting and selects the project's `hooks/codex_adapter.py`. Run **Word Refiner: Start Message Review** to confirm the local service is ready.

The adapter waits before forwarding the draft to Codex's app-server. **Send refined** replaces the outgoing text with your approved revision; **Send original** keeps the typed text. Cancellation, dismissal, expiry, or an unavailable review service prevents forwarding. Every message needs a separate choice. Attachments and other request settings stay intact. The sidebar may initially show the typed wording even though Codex receives the revision.

This uses Codex's [development-only executable setting](https://learn.chatgpt.com/docs/developer-settings), so the integration is experimental. The setting can affect other VS Code windows and its path must be accessible in their execution environment. The adapter reviews only this project's directory; other projects pass through. It currently supports one text item per request, and cannot rewrite embedded text elements safely.

Run **Word Refiner: Disable Direct Refinement**, then reload, to restore the previous setting. When direct mode is disabled, the existing `hooks/word_refiner.py capture --review --refine` hook retains **Copy refined text**, **Send original**, and **Don't send**. Copying blocks the original for you to paste and submit separately. Hook registrations must point to `hooks/word_refiner.py`; Codex may require a new trust decision for the changed command path. In direct mode, the hook consumes a single-use approval instead of asking you twice. See the project's README for hook setup and trust.

The extension uses a local loopback service and has no npm dependencies. LLM refinement uses your existing Codex sign-in through the runtime bundled with the Codex extension. It must be installed in the workspace environment and requires a trusted VS Code workspace containing `hooks/word_refiner.py`.
