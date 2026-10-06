# Word Refiner

Help people who use English as a second language improve their Codex messages while preserving their meaning.

This version captures messages you type in the Codex chat composer, uses an LLM to refine their English, and lets you compare the original and revised text before choosing what to send. Direct mode replaces the outgoing message with your approved revision, removing the copy-and-paste step. A live VS Code submission verified this flow on October 5, 2026: the approved revision reached Codex, and the hook consumed its approval without a second review.

## Project layout

~~~text
hooks/                       Python hook, adapter, and supporting modules
  word_refiner.py            Hook entry point, capture, review, and command line
  codex_adapter.py           App-server adapter for direct replacement
  direct_refinement.py       Approval and submission handling
  submission_filter.py       User draft and background request classification
  refinement.py              English editing rules and protected content
  model_provider.py          Isolated LLM requests through the bundled runtime
  debug_snapshot.py          Exact prompt snapshots for debug mode
  word-refiner-hooks.json    Generated hook configuration for this workspace
.codex/hooks.json            Hook registration discovered by Codex
vscode-extension/            VS Code review interface and local server
word-refiner-settings.json   Model, context, and debug settings
tests/                      Python tests
examples/                   Example hook payload and project trust settings
tools/                      Companion packaging script
data/                       Captured messages and debug snapshots (generated)
dist/                       Installable companion packages (generated)
~~~

The Python modules form the `hooks` package. Invoke the entry point with `python3 hooks/word_refiner.py` or `python3 -m hooks.word_refiner`. Settings, the review endpoint, and saved messages resolve relative to the project root, even when Codex launches the hook from another directory.

## Review before Codex continues

1. Submit a message in the Codex sidebar.
2. Word Refiner saves the original text, asks the LLM to refine your prose, and opens a VS Code dialog showing both versions. The coding conversation waits for your decision.
3. Choose **Send refined** to send the revision directly to the coding conversation.
4. You can also choose **Send original** immediately to keep your current wording, or **Don't send** to block it.

Closing the dialog, pressing Escape, or waiting five minutes after review opens also blocks the message. If the review extension or local storage is unavailable, the adapter returns an error without forwarding the draft. If only the model request fails, the dialog reports that refinement is unavailable and offers **Send original** or **Don't send**. Every reviewed draft requires its own choice. Saved drafts remain in local storage so you can recover them with `python3 hooks/word_refiner.py messages`.

Direct mode distinguishes composer drafts from other app-server traffic. Title and description generation, temporary threads, subagent threads, tool continuations, and structured answers submitted through Codex's question UI pass through unchanged, without an editing-model call, a review dialog, or a captured message. Assistant questions themselves also pass through. Plain text you type into the composer still gets refined, even if it answers a question or mentions titles or agents. Follow-up messages sent while Codex is working still require review.

`hooks/submission_filter.py` checks the installed client's `turnTrigger`, thread origin, `threadSource`, and `ephemeral` metadata. It also recognizes the complete `<send_user_message_question_reply>` JSON envelope used for asynchronous question replies. It does not search ordinary drafts for title-generation keywords. Thread metadata is retained across start, resume, fork, read, and thread-started notifications. Requests without a trigger are reviewed only in a known ordinary conversation, covering `turn/steer` and older clients. Chats started through code review or a ChatGPT handoff also allow subsequent composer drafts. These rules target the installed VS Code client's protocol. Reload VS Code after updating the Python files so the running adapter loads the filter.

Direct mode omits the automatic IDE wrapper by default. **Send refined** sends your revised message, and **Send original** sends your original request text; neither adds the active-file list, open tabs, or a Word Refiner label. The raw incoming prompt stays available in local storage and debug snapshots. Set `"include_ide_context": true` in `word-refiner-settings.json` to preserve the IDE wrapper again. This affects future submissions; existing conversation history still contains previously sent context and discussion of refinement. Start a new chat to test the clean-message flow separately from that history.

The [official OpenAI hook documentation](https://learn.chatgpt.com/docs/hooks#userpromptsubmit) supports blocking at `UserPromptSubmit`, but does not provide a prompt replacement field. Direct mode instead places `hooks/codex_adapter.py` between the VS Code extension and its bundled [Codex app-server](https://learn.chatgpt.com/docs/app-server). The adapter waits for your choice, then replaces only the text in the outgoing `turn/start` or `turn/steer` request. It preserves the remaining request fields and attachments. Other requests keep flowing while review is open, so work already running can continue.

This integration uses the development-only [`chatgpt.cliExecutable` setting](https://learn.chatgpt.com/docs/developer-settings). It remains experimental, although protocol routing, a real runtime startup handshake, and direct replacement in a live sidebar submission have passed. The sidebar may initially display the original wording even though Codex receives the approved revision. The application setting can affect other VS Code windows; the adapter reviews only this project's directory and forwards other projects unchanged. Its WSL path must be accessible to the Codex extension using that setting.

The existing project hook recognizes a short-lived, single-use approval for the selected text and conversation. It consumes that approval instead of opening a second review. The adapter marks its runtime with `WORD_REFINER_REVIEW_OWNER=adapter`: composer review happens before forwarding, and the hook allows background input without a matching user approval. Hook payloads do not carry the same origin metadata, and subagent hooks can share the parent session ID, so a missing approval alone cannot identify a user draft. Background input does not overwrite the user-prompt debug snapshots. Direct mode currently supports one text item per reviewed submission, with image and skill items preserved. Changing text with embedded `text_elements`, including removing its wrapper, is blocked because the character offsets would need updating. Enabling `include_ide_context` allows **Send original** to forward such a request unchanged. Interactive terminal sessions and other transports are not integrated by this adapter. Hook-only mode also skips structured question replies, but cannot apply the full thread-origin filter without the adapter.

The companion uses VS Code's [modal message API](https://code.visualstudio.com/api/references/vscode-api#window.showInformationMessage). It runs in the same workspace environment as the Python hook, including WSL/Remote, and communicates over authenticated local loopback HTTP. It has no npm dependencies. The LLM request uses your existing Codex sign-in and the runtime already bundled with the Codex extension; no separate CLI installation or API key is required. Refinement requests use that account's model access and usage allowance.

## LLM settings and editing rules

`word-refiner-settings.json` selects the `codex` provider, the bundled runtime's absolute `codex_path`, a `model`, and `timeout_seconds` (1–120, default 60). `include_ide_context` defaults to false and controls whether direct submissions retain the automatic IDE wrapper. This workspace uses its existing configured model, `gpt-6.1-sol`. Update the path if the extension version or execution environment changes, or remove `codex_path` to discover an installed runtime automatically. Only this provider is implemented in this version.

Each refinement runs in a temporary directory as an ephemeral, read-only request. It disables hooks to prevent recursive refinement, and disables the coding, browser, plugin, and delegation features used by ordinary agent tasks. The [official command reference](https://learn.chatgpt.com/docs/developer-commands) documents ephemeral sessions, structured output, and reuse of authentication when user configuration is ignored.

For the current IDE payload format, only prose under **My request** goes to the editing model; the IDE context stays intact in local storage. The editing instructions ask for minimal corrections without answering the request or adding facts, tasks, or constraints. Non-English prose stays unchanged. Fenced code, inline code, URLs, and common file paths are replaced with temporary tokens and restored afterward. A suggestion that drops, duplicates, or reorders those tokens is rejected. Meaning preservation still requires your review. The refinement model is called before the review dialog, so cancelling afterwards does not undo that model request.

## Enable direct refinement in this VS Code workspace

Requires Python 3.10 or later, VS Code 1.96 or later, and the Codex extension. Keep `/mnt/d/word-refiner` open in the WSL/Remote window where the collector runs. The Codex extension already supplies the runtime; you do not need a separate CLI installation or a `codex` terminal command.

1. Build the companion extension from this project's terminal:

   ~~~bash
   python3 tools/package_extension.py
   ~~~

   Install `dist/word-refiner-review-0.3.1.vsix` through the Extensions view's **Install from VSIX...** action. In a WSL/Remote window, install it in the workspace environment. The [VS Code installation guide](https://code.visualstudio.com/api/working-with-extensions/publishing-extension#packaging-extensions) also supports `code --install-extension PATH_TO_VSIX`.

2. Run **Developer: Reload Window** to load the updated companion, then **Word Refiner: Enable Direct Refinement** from the Command Palette. This starts the local review service, saves the previous executable setting, and selects this project's adapter. Run **Developer: Reload Window** again to restart Codex with the adapter.

3. Version 0.3.1 moves the Python hook and adapter into `hooks/`. This workspace's hook configuration already points to the new location. When setting up another copy of the project, generate it in the same environment:

   ~~~bash
   python3 hooks/word_refiner.py hook-config --refine
   ~~~

   `hooks/word-refiner-hooks.json` contains this workspace's generated configuration. Put its command group into `.codex/hooks.json`, preserving other hooks. Update an existing Word Refiner command instead of adding a second registration. The command ends in `hooks/word_refiner.py capture --review --refine`, with a 450-second hook timeout. Moving the project requires regenerating its absolute paths. `--output NEW_FILENAME` saves a new file and refuses to overwrite an existing one.

4. Ensure Codex trusts the project so it loads the hook. This workspace already has the following entry in the active WSL configuration at `/home/dream/.codex/config.toml`:

   ~~~toml
   [projects."/mnt/d/word-refiner"]
   trust_level = "trusted"
   ~~~

   For another project, add or update its existing entry in **Codex Settings > Open config.toml**. [Project trust](https://learn.chatgpt.com/docs/config-file/config-basic) lets Codex load project hooks; each hook still needs its own trust review.

5. Open the Codex sidebar's **Hooks** settings, reload hooks if needed, and review, trust, and enable the command ending in `hooks/word_refiner.py capture --review --refine`. Moving the script changes the command definition, so an earlier trust decision may need renewing. **UserPromptSubmit** is the event name, not a settings button. The adapter reviews before forwarding even when the hook is disabled; the hook also retains the earlier copy-and-paste mode when direct refinement is disabled.

6. Submit a sentence such as **Can you helps me understand this?** and wait for the suggestion. Choose **Send refined**. The coding conversation should continue with the revision without another review or a paste step. Run `python3 hooks/word_refiner.py messages` to see the suggestion and the `sent_refined` decision. When the trusted hook runs, it also updates the saved turn ID from the temporary review ID to Codex's actual turn ID. This checks the live editor integration separately from the automated tests.

If no dialog appears, check that version 0.3.1 is installed in this WSL/Remote environment and direct mode was enabled before reloading. Run **Word Refiner: Start Message Review** to confirm the service is ready. If a review expires, close its dialog and submit again.

To restore the previous Codex executable, run **Word Refiner: Disable Direct Refinement**, then **Developer: Reload Window**. With the existing refinement hook enabled, the dialog returns to **Copy refined text**, **Send original**, and **Don't send**. Copying blocks the original; paste the revision into Codex and approve that new submission with **Send original**. If the companion cannot load, remove `chatgpt.cliExecutable` from user settings manually.

## Captured messages

### Inspect the original prompt in debug mode

Set `"debug": true` in `word-refiner-settings.json`, then reload the VS Code window after updating the Python adapter code. Debug mode saves exact UTF-8 text in these local files:

| File | Captured text |
| --- | --- |
| `data/debug/original-prompt.txt` | The incoming prompt before refinement, including any IDE wrapper. |
| `data/debug/approved-prompt.txt` | The text selected in the direct review, before forwarding; by default this contains only your message. |
| `data/debug/codex-prompt.txt` | The prompt received by the trusted Codex hook after forwarding. |

Each file contains its latest snapshot, with whitespace and line breaks preserved. Open them in VS Code to compare the full prompts. The received IDE wrapper is already present before Word Refiner processes the original; only the request body goes to the editing model. Debug mode keeps the current refinement and approval flow. Set `"debug": false` to stop creating snapshots. Earlier snapshots remain available until you remove them. The existing `data/` ignore rule keeps them out of version control.

~~~bash
python3 hooks/word_refiner.py messages
python3 hooks/word_refiner.py messages --limit 100 --session YOUR_SESSION_ID
~~~

Output is JSON Lines from `data/messages.sqlite3`. Each submission has its own row containing the original prompt, optional `refined_prompt`, refinement status/error, session ID, turn ID, working directory, UTC capture time, review decision, and review time. Review states are `pending`, `sent_refined`, `approved`, `copied`, `cancelled`, `error`, or `captured` for capture-only mode. `sent_refined` records approval for forwarding, rather than confirmation that the backend completed the turn. Existing databases are upgraded without removing earlier messages. Direct approvals are stored in the same database, expire after two minutes, and are consumed once. The temporary service descriptor is `data/review-server.json`; its token belongs to the running companion and should not be committed.

With direct mode disabled, generate the hook with `--review` and omit `--refine` for review without LLM editing. For capture without review, omit both flags; that mode saves messages immediately and lets processing continue even if saving fails. You can test capture locally with a separate database:

~~~bash
python3 hooks/word_refiner.py capture --db /tmp/word-refiner-demo.sqlite3 < examples/user-prompt.json
python3 hooks/word_refiner.py messages --db /tmp/word-refiner-demo.sqlite3
~~~

For shorter reviews, `capture --review --review-timeout SECONDS` accepts 1–300 seconds. The companion's endpoint defaults to the database directory's `review-server.json`; `--review-endpoint PATH` overrides it when using a separate database.

## Validate

~~~bash
python3 -m unittest discover -s tests -v
npm --prefix vscode-extension test
~~~

The 56 Python and 16 Node tests use temporary databases, fake model processes, and local loopback servers. They exercise direct replacement, attachment preservation, backend routing while review is pending, background-thread filtering, question replies, active-turn steering, interruption, single-use approvals, executable-setting backup and restoration, hook/copy handoff, clipboard failures, model errors, protected content, IDE context preservation, cancellation, expiry, database migration, and concurrent capture. The dialog and VS Code configuration APIs are simulated. A separate check has also passed the adapter's initialization and configuration handshake with the installed Codex runtime. On October 6, 2026, a protocol check read an existing chat's metadata and created an ephemeral title thread, verified their filter decisions, and sent no model turn. A real refinement request has corrected a sample sentence. A live sidebar submission on October 5, 2026 recorded `sent_refined`, updated the saved turn ID to Codex's actual turn ID, and consumed the single-use approval. The revised wording also appeared as the incoming message in the coding conversation.
