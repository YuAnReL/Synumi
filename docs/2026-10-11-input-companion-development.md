# Input companion development plan

Date: 2026-10-11

Status: development plan with a standalone Electron shortcut companion; full live composer validation and other native connectors are outstanding.

Update: the user selected an explicit shortcut and an **Electron app instead of a VS Code extension**. The standalone frontend now hosts apply-only review and uses the shared backend and Windows connector; see the [Electron report](2026-10-11-electron-companion.md). Gate D and native submit/acceptance gates remain requirements for a future automatic mode, rather than blockers for reviewing and applying an unsent draft.

The [design](2026-10-11-input-companion-design.md) defines the product behavior. This plan starts with Codex composer access, then builds on demonstrated capabilities. Writing these documents does not establish access to an installed composer or compatibility with another client.

The [initial experiment report](2026-10-11-codex-composer-access.md) records successful Windows draft reading, replacement, and restoration. Submission control and native delivery remain unverified; the gates below retain their separate acceptance criteria.

The [submission-hold report](2026-10-11-submission-hold-experiments.md) records a controlled Windows interception test and six bundled-runtime hook cases. Accessibility invocation bypassed the input hooks, and crashed/timed-out/invalid native hooks allowed provider dispatch. Gate D remains open; the next implementation must resolve those failure paths rather than assuming OS interception or hook registration enforces approval.

## Starting point

This table records the historical starting point. The [Word Refiner VS Code extension was removed on 2026-10-25](2026-10-25-remove-vscode-extension.md). The [legacy Codex submission integration](2026-11-23-retire-legacy-codex-integration.md) was retired later. See the current repository README for supported commands and component boundaries.

| Existing component | Reuse and limitation |
| --- | --- |
| [Shared refinement](../backend/refinement/core.py) | Minimal editing, literal protection, and strict response validation; independent of client transport. |
| [Providers](../backend/providers/) | Provider boundary exists; only the Codex provider is implemented. Provider calls must remain isolated from the coding conversation. |
| Review service (`backend/reviews/service.py`) and storage (`backend/storage/`) | Suggestion preparation, local history, and approvals. Existing `sent_refined` means approval for forwarding, not confirmed delivery. |
| Review server (`backend/api/review-server.js`) | Authenticated loopback `POST /review`, workspace validation, bounded requests, and cancellation. VS Code supplies the UI callback and starts it in its workspace host. |
| Protocol 3 (`contracts/review-protocol.json`) and review client (`frontend/shared/review_client.py`) | Existing suggestion/decision transport; no standalone draft/refinement endpoint. Preserve compatibility. |
| Shared frontend assets (`frontend/shared/`) | Review rendering and diff helpers. An external native card may reuse logic without reusing its host. |
| [Electron companion](../frontend/ui/electron/) | Selected standalone host: tray, explicit shortcut, floating card, private worker transport, and native/WSL backend configuration. |
| [Draft editing worker](../backend/api/refine_draft.py) | Shared bounded JSON-in/JSON-out entry point, independent of the coding conversation and submit-time approvals. |
| Codex adapter (`frontend/adapters/codex/`) | Current hooks, app-server replacement, background classification, and acknowledgement handling. Keep available during research. |
| VS Code frontend (`frontend/ui/vscode/`, since removed) | Earlier nearby review pane; workspace execution could be remote. It did not expose Codex's composer. |
| [Claude Code namespace](../frontend/adapters/claude_code/) | Reserved; there is no mod implementation yet. |

Do not begin with a new chat UI, a mandatory gateway, or a large packaging rewrite. Select native frameworks and dependencies after the platform experiments identify actual requirements. Continue the repository's Python/CommonJS conventions for reusable logic and keep platform-specific code separate.

## Phase 1: prove Codex composer access

Start with the user's existing Codex VS Code input. Identify the machine running the visible UI: this repository is in WSL, which does not establish that a WSL process can access the host's desktop controls. Run the access probe on the input machine and record both UI host and project execution environment.

Use a temporary conversation and synthetic text. Initial inspection and replacement experiments must not submit a real model turn, patch installed assets, or change global Codex settings. Submission verification is a later, separately scoped experiment.

### Gate A: identify the correct input

Inspect the target application's accessibility/control tree with platform tools. Determine whether the composer exposes an editable control, a stable identity, its bounds, and focus state. Distinguish it from editors, search fields, terminals, dialogs, and structured question controls. Avoid scraping the entire desktop or logging real drafts.

Record what happens when the user switches conversations, opens another Codex window, moves focus, or reloads the host. An identity that survives incorrectly across these changes must not be used to bind approval.

### Gate B: read the complete draft

Read exact text, including offscreen lines and Unicode. Use examples containing line breaks, emoji, Markdown, inline code, a path, and a URL. Compare bytes or normalized API output deliberately; document any unavoidable normalization. Reconstructing text from keypresses or OCR is insufficient to establish exact draft access.

Attachments and native context should remain in their own controls. Determine how their changes invalidate a review without transmitting their contents to the editing model.

### Gate C: replace without submitting

Replace a synthetic draft while leaving it unsent. Verify that the client's real draft state changes, not just the visible text. Check native readback, caret/selection, undo behavior, multiline content, and attachment preservation. Observe whether typing after replacement uses the new draft normally.

Test a draft edit and a destination switch between the initial read and replacement. The probe must reject stale work. Determine whether supported APIs provide a reliable compare-and-apply mechanism or whether races remain unresolved.

### Gate D: hold all supported submit actions

Prove that the original draft cannot reach the coding agent while review is pending. Test the configured send shortcut, the send button, repeated activation, and submission during an existing turn. Enter may be a newline or IME confirmation; follow the client's actual input semantics.

Prefer a supported native pre-submit event. A global keyboard listener that misses button clicks does not satisfy this gate. Reading and replacing text do not prove submission interception. Use a controlled fake receiver where possible; document when the native client requires a later live test.

### Gate E: submit the approved text once

After Gates A–D, bind a synthetic decision to one draft and destination. Apply the selection, verify readback, and trigger one native submission. Check the displayed message and native history, and compare received text when a supported observation is available.

Distinguish requested submission, native acceptance, and model receipt. A cleared input or optimistic bubble alone is not enough to claim model delivery. Lost acceptance evidence produces **delivery unknown**, with no automatic retry. Verify that the one-use re-entry guard does not bypass the next human prompt.

### Record evidence per capability

Use a short experiment record containing:

- Date, client/interface/build, OS, display environment, and input-machine identity.
- Local, WSL, or SSH project location; probe location and any permissions needed.
- API/control used; results for identify, read, write, hold, positioning, and acceptance.
- Synthetic procedure, observed result, reproducible failure, and remaining uncertainty.

Each result is **passed**, **failed**, or **unverified**. Keep generated captures in ignored local data or temporary files, with credentials and real prompts excluded. Commit the procedure and conclusions, not raw user data. Do not extend one passing result to another interface or OS.

## Platform investigation

| Platform | Candidate to investigate | Required evidence |
| --- | --- | --- |
| Windows | UI Automation control/text/value patterns and supported input events. | The specific composer exposes readable text, a supported write path, stable focus/identity, and submission control. |
| macOS | AXUIElement attributes, writability, bounds, focus, and supported input handling. | The native app's actual control supports the required operations with declared permissions. |
| Linux | AT-SPI text/editable-text interfaces and supported input handling. | The control implements the interfaces; test X11 and Wayland separately, including positioning and submit interception. |
| Terminal interfaces | A documented client event or a verified terminal/prompt adapter. | Identify the completed human prompt without treating shell commands, password input, or question menus as drafts. |

Windows' TextPattern reads text but does not itself modify it; a control may expose a separate write mechanism. AT-SPI's EditableText interface provides text replacement for controls that implement it. Neither proves support in Codex. Apple AX documentation is a starting resource for the macOS probe, not a Codex compatibility result. [Windows TextPattern](https://learn.microsoft.com/en-us/dotnet/framework/ui-automation/ui-automation-textpattern-overview), [AT-SPI EditableText](https://gnome.pages.gitlab.gnome.org/at-spi2-core/libatspi/iface.EditableText.html), [Apple AX attribute access](https://developer.apple.com/documentation/applicationservices/1462085-axuielementcopyattributevalue), [Apple AX attribute changes](https://developer.apple.com/documentation/applicationservices/1460434-axuielementsetattributevalue)

Test desktop clients only where available. Keep VS Code local/WSL/SSH configurations distinct. A remote terminal plugin and a local desktop connector have different service-discovery needs. No platform receives a support label until its full required lifecycle passes.

## Phase 2: define the frontend contract

Once a connector passes the necessary gates, define a small internal interface. The following names are proposed Word Refiner operations, not existing Codex or Claude APIs:

| Operation | Result or obligation |
| --- | --- |
| `capabilities` | Declare exact read/write/hold/anchor/acceptance capabilities for this target. |
| `captureAndHold` | Return an opaque target, draft revision, plaintext, scope, and native-state fingerprint; hold only this submission. |
| `showReview` | Display progress and the explicit choices; connect dismissal to cancellation. |
| `applySelection` | Reject stale drafts, preserve native fields, and verify the applied text. |
| `submitOnce` | Consume one approval and return acceptance evidence or an unknown result. |
| `cancel` | Release review resources while keeping the submission blocked and preserving current user edits. |

Define lifecycle ownership, cancellation, and revision invalidation centrally. Put native controls, event mapping, attachments, and destination matching in the adapter. Avoid tying shared identity to a private thread ID or requiring a local filesystem path for a remote project.

Potential locations, to create only when implemented:

```text
frontend/adapters/codex/companion/     Codex input mapping and lifecycle
frontend/adapters/claude_code/plugin/ Native mod package and client mapping
frontend/platforms/                  Verified OS-specific connectors
frontend/ui/electron/                External card host and positioning
backend/api/                         Standalone draft-service entry point
contracts/                           Separately versioned draft contract
```

Keep the existing shared review logic reusable. Do not move current files again merely to reserve these paths.

## Phase 3: implement the shared local service

Extract a standalone service entry point with automatic startup/discovery from the frontend. It must call the existing editing core and configured provider, without importing private client internals or collecting project context.

Specify a new draft API separately from protocol 3. Its first contract should cover:

- Authenticated creation/refinement with request ID, draft revision, target identity, scope, and deadline.
- Suggestions and recoverable editing errors without automatic approval.
- Explicit original/refined/cancel decisions, selected-text validation, expiry, and invalidation.
- Cancellation on frontend disconnection and bounded concurrent requests.
- Acceptance, rejection, and unknown-delivery reporting independently of approval.

Continue binding service access to loopback with a per-instance secret and restricted endpoint descriptor. Remote plugins need a deliberate authenticated bridge; do not bind the service publicly to make SSH work. Scope requests to registered client/project identities and maintain bounded size/time limits.

Plan storage migration before changing status semantics. Preserve existing messages and keep legacy approval records distinct from confirmed delivery. Make prompt retention configurable, keep debug snapshots explicit, and avoid printing draft text or provider logs during routine diagnostics.

Service startup should not depend on a manually launched Codex app-server. Add other editing providers behind the existing boundary when requested; do not copy another assistant's credentials or assume its sign-in is usable by a provider.

## Phase 4: implement the Claude Code native adapter

Use a mod `prompt.submit` handler as the first native candidate. Establish the event's origin and eligibility from the installed runtime's documented types before assuming every event is a human composer draft. After a validated explicit decision, call `next` once with selected text; cancel before `next`. Keep editing instructions out of the native conversation. [Mod events](https://code.claude.com/docs/en/plugins/mods/events)

Use a supported native UI choice first, then evaluate the `AbovePrompt` card. The UI/state implementation must account for the documented host restrictions in the design. A remote plugin needs the local-service bridge; an in-process UI or model API does not automatically provide user-local backend deployment.

A critical release condition is timeout behavior. Claude documents that failed handlers can be skipped, allowing the original event to continue. A catch handler can attempt to drop before `next`, but it can also fail. The mod therefore cannot promise guaranteed blocking solely because it registers `prompt.submit`. Verify host behavior and a reliable supported mitigation before offering the full automatic-review guarantee. [Failure handling](https://code.claude.com/docs/en/plugins/mods/events)

The documented handler budget is 10 seconds, with mods API calls except `$.clock.sleep` excluded; catch handlers have a 1-second budget. Arbitrary waits for external events need special care. Validate the actual behavior of native UI waits, backend calls, cancellation, plugin unload, and expiry against the runtime, instead of holding an unresolved JavaScript promise indefinitely. [Execution limits](https://code.claude.com/docs/en/plugins/mods/reference)

There is no Claude integration implemented here, and no installed runtime verification has been completed. Policy and availability must be checked before selecting a build for the first experiment. [Mod troubleshooting](https://code.claude.com/docs/en/plugins/mods/troubleshoot#check-whether-mods-can-load)

## Acceptance and regression coverage

Use fake connectors, model processes, temporary storage, and controlled receivers for automated checks. Add tests for behavior that could send the wrong message or bypass review, not tests that merely mirror an interface implementation.

| Scenario | Required result |
| --- | --- |
| Refined, original, unchanged suggestion | One explicit choice; one selected native message. |
| Cancel, close, Escape, expiry, disconnect | No submission; latest unsent draft remains available. |
| Model failure | Original/cancel choices only; no automatic forwarding. |
| Review/storage/connector failure | Reviewed submission stays blocked; error is visible. |
| Draft edit, chat switch, attachment change, host reload | Old decision cannot apply or submit. |
| Repeated Enter, double-click, programmatic re-entry | At most one submission; next human draft still requires review. |
| Lost acknowledgement | Unknown delivery; no retry or fabricated success. |
| Title generation, agents, structured questions, shell commands | No capture, editing call, or review. |
| Typed answer in normal composer | Reviewed like any other human prompt. |
| Code, paths, URLs, Unicode, Markdown, native attachments | Selected prose changes only; protected/native content preserved. |
| IME, newline shortcut, keyboard-only use | Native input semantics and accessible review remain usable. |
| Local, WSL, SSH | UI/service placement and project identity are explicit and correct. |

Automated lifecycle tests do not prove OS accessibility, native state updates, input interception, or model receipt. Maintain a separate manual matrix for each supported client/build/platform. Test bubble/history behavior through native submission; do not reuse the private bridge as evidence for the new connector.

When runtime implementation begins, run the repository checks appropriate to its scope:

```bash
python3 -m unittest discover -s tests -v
npm --prefix frontend/ui/vscode test
```

UI changes also need the applicable browser/native-host checks. Runtime assets added to the VS Code package must appear in its explicit packaging list. A future standalone companion or mod requires its own packaging and installation validation; building an artifact does not activate it.

## Delivery sequence and completion criteria

1. **Composer-access report:** identify/read/write evidence for the existing Codex input, followed by hold and acceptance experiments. Record unsupported capabilities honestly.
2. **One complete integration:** a verified connector, synthetic editing provider, review card, stale-draft checks, cancellation, and exactly one native submission. Avoid adding platforms before this works.
3. **Shared service:** isolated real editing provider, versioned draft API, service discovery, optional history, and compatible storage migration.
4. **Claude native integration:** installed-runtime mod verification, origin filtering, review UI, and timeout/bypass resolution.
5. **Additional clients/platforms:** repeat the capability matrix, remote deployment, packaging, and setup verification for each target.

Every runtime change must document implemented behavior, actual validation, compatibility, and remaining limits. A client is ready only when it holds the original submission, presents the required choice, applies the selected draft safely, submits once, and reports acceptance honestly. Versions and interfaces outside that evidence remain unverified.

This plan does not activate a companion integration. Beyond the initial accessibility probe, submission-control experiments, service extraction, plugin implementation, installers, and active-client migration remain subsequent work.
