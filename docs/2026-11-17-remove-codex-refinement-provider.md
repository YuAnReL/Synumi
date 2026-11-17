# Remove the Codex CLI refinement provider

Launching a separate Codex CLI process for each refinement added startup time to the shortcut flow. The editing backend now uses the ChatGPT account connection and the HTTP API providers already available in Settings. The shipped settings select ChatGPT account with GPT-6 Luna and reasoning off.

The removal deletes the CLI editing worker, including its subprocess-specific proxy setup. Python validates the selected provider before it generates a suggestion. Electron requires supported provider metadata before it passes a draft to its Python worker. The settings menu offers ChatGPT account, OpenAI API, OpenRouter, OpenAI compatible, and Claude / Anthropic compatible.

An old settings file that selects `codex` or relies on the former implicit Codex default opens with a migration message and a proposed ChatGPT account configuration. The user can choose any supported provider and select **Save provider**. Saving validates the selection, checks the file revision, backs up the original file, and replaces it atomically. A draft cannot use the old settings while migration is pending. Existing HTTP provider settings load normally.

The Windows Codex input profile still reads and writes drafts in the original window after the user's choice. The legacy app-server adapter still forwards native Codex requests and responses, and its executable discovery now lives in the adapter. An optional `codex_path` in the adapter's project settings identifies the native executable it wraps. Legacy submit-time refinement can use an HTTP API provider with a key in the process environment. Existing history and approval data use the same schema.

On Windows, validation covered the Python suite, the Electron Node suite, the legacy review server suite against a synthetic loopback API, and the native Electron renderer smoke test. The smoke test verifies the provider list and requires an explicit save when the migration message appears. The checks used synthetic data and did not exercise a live model or a real editor. Portable deployments need a rebuild to include the removal.
