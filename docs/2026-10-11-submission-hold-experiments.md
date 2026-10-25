# Submission-hold experiments

Date: 2026-10-11

Result: Windows input hooks held keyboard activation in a controlled receiver. Mouse holding passed some runs but was intermittent on repetition. Accessibility invocation bypassed the hooks. Codex's prompt hook blocked explicit denials, but hook failure allowed the synthetic request to reach a fake model endpoint.

The complete Codex companion submission gate remains unverified. This report continues the [composer-access experiment](2026-10-11-codex-composer-access.md) and [development plan](2026-10-11-input-companion-development.md).

## Scope

Two isolated native experiments tested different boundaries:

- A temporary Windows Forms window received synthetic Windows input. It had its own composer, Send button, unrelated controls, and an in-memory receiver. It was not Codex's UI.
- The configured bundled Codex runtime, reporting `codex-cli 0.160.0`, ran ephemeral synthetic prompts in WSL. Its custom provider pointed to a fake HTTP receiver on loopback. No model was connected.

No action was submitted through the existing Codex chat, and no editing model was called. Installed Codex assets, active settings, and registered hooks were unchanged. Temporary test hooks were supplied through command-line configuration; trust bypass applied only to those test invocations.

## Windows input interception

The harness installed `WH_KEYBOARD_LL` and `WH_MOUSE_LL` hooks scoped to its own foreground window and relevant controls. A nonzero callback return suppressed matching events before the target received them. Unrelated actions were passed through. These are public Windows APIs; their callbacks run in the installing process. [Keyboard hook](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc), [mouse hook](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelmouseproc)

| Native test | Observed result |
| --- | --- |
| Enter with the gate off | Receiver saw one submission, establishing the baseline. |
| Two Enter activations with the gate armed | Both held; receiver count stayed unchanged. |
| Shift+Enter and Ctrl+Enter | Reached the test input with their modifiers; no submission. |
| Enter in an unrelated input | Passed through without triggering the receiver. |
| Mouse click on Send | Press/release held on successful runs; two repeats stopped with a hold-count assertion failure. |
| Click on an unrelated button | Passed through and performed its local action. |
| Space on the focused Send button | Held without a receiver submission. |
| UI Automation `InvokePattern.Invoke` on Send | Reached the receiver while the input hooks remained armed. |
| Send after the test gate was explicitly disabled | Reached the receiver once. |

On successful runs, the harness held three keyboard activations and one mouse press. Three intentional receiver events occurred: baseline Enter, accessibility invocation, and the final released click. No other submission reached that receiver in those runs.

These tests generated native OS input; manual physical input in Codex was not tested. The harness uses its own control focus and bounds, so it does not establish a race-free mapping from a Chromium accessibility snapshot to a live Codex event.

Two repeats stopped at the mouse-hold stage. The more specific diagnostic reported zero intercepted mouse presses while the test window remained foreground; the cause was not classified. The harness now reports only tagged test-click coordinates on such a failure. A subsequent run passed. Mouse interception therefore needs further investigation, and an interrupted or failed run cannot establish interception behavior.

The accessibility result is a concrete bypass: invocation does not require a keyboard or mouse event. It also shows why observing physical input cannot prove coverage of every native submit path. Separately, Windows documents that a timed-out low-level hook can be silently removed. Keep callbacks short and move refinement/UI work outside them; that improves behavior but does not provide a guaranteed submission boundary. [Hook timeout behavior](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc)

## Native Codex prompt-hook boundary

The second experiment compared a successfully invoked `UserPromptSubmit` hook against a fake provider. The receiver rejected requests with a synthetic HTTP 400 response and retained counts only. Therefore a runtime exit code of 1 in a forwarded case is an expected receiver rejection, not evidence that the hook blocked submission.

| Hook case | Requests reaching fake provider | Interpretation |
| --- | ---: | --- |
| Successful hook with no denial | 1 | Baseline forwarding works. |
| Valid `decision: block` | 0 | Explicit denial blocks before provider dispatch. |
| Simulated service error caught and converted to explicit denial | 0 | A handled availability error can block. |
| Hook process exits with code 1 | 1 | Process failure does not block on this runtime. |
| Hook exceeds its one-second timeout | 1 | Timeout does not block on this runtime. |
| Unsupported decision value | 1 | Invalid output does not block on this runtime. |

Each case recorded that `UserPromptSubmit` actually ran. The observed input keys were `cwd`, `hook_event_name`, `model`, `permission_mode`, `prompt`, `session_id`, `transcript_path`, and `turn_id`. The observed payload did not provide an input-control identity or human-origin trigger. These results establish behavior in this CLI execution path, not every desktop, editor, or SSH configuration.

Official documentation supports explicit prompt blocking and does not provide prompt replacement. It also notes that subagent hooks use the parent session ID. A native backup check therefore still needs verified origin classification and conversation binding; a matching prompt hash and workspace alone are insufficient. [Codex hooks](https://learn.chatgpt.com/docs/hooks#userpromptsubmit)

## Consequences for the companion

The demonstrated read/write capability remains useful. Input interception can start review on common activation paths and keep the draft in place during the normal interaction. It must not be presented as a complete approval guarantee.

A candidate layered integration would use the local companion for draft editing and UI, plus a supported native prompt check before provider dispatch. To satisfy the project's required behavior, that check must reliably reject unavailable or unapproved review, preserve unrelated agent traffic, and bind a single-use decision to the actual conversation and draft. The tested command-hook behavior does not yet satisfy those requirements under crash or timeout.

Read-only inspection of the real Codex window also found **Stop** at the composer's action position during an active turn. Geometry alone cannot identify Send; blocking that position indiscriminately could prevent interruption. Button labels, current draft state, configured shortcuts, IME composition, accessibility actions, and destination changes need separate verification.

Gate D remains open. Before installing a live interceptor, resolve:

1. The native approval boundary's behavior when its handler fails or disappears.
2. Human composer input versus background or structured submissions.
3. Native conversation/draft identity and stale-approval rejection.
4. Reliable selection of Send while preserving Stop and other controls.
5. The real client's complete draft state and final accepted message after replacement.

No companion gate was activated as part of these experiments.

## Reproduction and validation

Run the controlled Windows receiver from Windows with Python and Windows PowerShell, or WSL with working interop:

```bash
python3 tools/probe_submission_hold.py
```

This briefly opens its own test window, generates tagged input only for that window, removes its hooks on completion, and restores prior focus/cursor position when the test still owns them. It does not interact with a Codex control. The [C# harness](../tools/probe_submission_hold.cs) and [PowerShell host](../tools/probe_submission_hold.ps1) are research code, not a production input connector.

Run the bundled-runtime experiment from WSL/Linux/macOS:

```bash
python3 tools/probe_codex_prompt_gate.py
```

Use `--runtime PATH` to select another runtime. The default comes from this project's existing settings. It uses temporary fixtures, ignores user configuration, supplies a loopback-only provider with synthetic credentials, and prints derived metadata. It does not change the project's hook registration or require a separate CLI installation when the configured bundled runtime is available. [Runtime command options](https://learn.chatgpt.com/docs/developer-commands), [provider configuration](https://learn.chatgpt.com/docs/config-file/config-reference)

The existing [composer probe](../tools/probe_codex_composer.py) now reports nearby button metadata, including recognized labels and invocation support. It does not invoke those buttons. Unrecognized labels are redacted.

Validation performed: the final native Windows harness run passed its receiver assertions and reproduced the accessibility bypass, with two earlier mouse-stage failures recorded above; all six Codex hook cases ran against the fake endpoint; actual Codex button inspection remained read-only; Python compilation and repository reference/whitespace checks passed. No real interactive Codex submit test or live provider call was performed. Existing application suites were not rerun because production hook, adapter, and review behavior were unchanged.
