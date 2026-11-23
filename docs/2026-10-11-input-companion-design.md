# Input companion design

Date: 2026-10-11

Status: frontend/backend architecture with a standalone Electron shortcut companion; the first connector targets Codex in Windows VS Code. Complete live Electron shortcut validation, automatic submission control, and other targets remain unverified.

Update: the user accepted an explicit refinement shortcut instead of automatic submit interception, and selected **Electron rather than a VS Code extension** as its host. The flow reviews the existing draft, applies approved wording, and leaves native sending to the user. See the [Electron report](2026-10-11-electron-companion.md). Automatic-submit requirements below describe the earlier target; they are not claims about shortcut mode.

This document defines the next direction for Word Refiner. The [development plan](2026-10-11-input-companion-development.md) defines the experiments and implementation sequence. The [README](../README.md) describes the existing VS Code prototype, which remains available.

## Purpose and experience

Word Refiner helps people who use English as a second language write clearer coding-assistant prompts. Users continue typing in their existing Codex or Claude Code input. They do not move to another chat, copy a suggestion, or start an app-server manually.

The intended interaction is:

1. The user submits a draft through the client's normal input.
2. The frontend holds that submission and reads the draft.
3. An editing model suggests minimal English corrections.
4. A review card appears immediately above the input where positioning is supported. It shows the suggestion and an expandable original.
5. The user chooses **Send refined**, **Send original**, or **Don't send**.
6. The frontend validates that the draft and destination are still the ones reviewed, applies the selected text, and submits once through the native client.
7. The frontend reports delivery only when it has sufficient evidence of acceptance.

Unchanged suggestions still require a choice. Cancelling leaves the unsent draft available for editing. Model failure offers **Send original** and **Don't send**. Failure to hold, review, or apply the draft must not silently release a submission requiring review.

The coding model receives the selected user message without Word Refiner's editing instructions, review decisions, or UI markers. The editing request contains user prose, not the coding conversation or repository context. A native client may still add its normal IDE context according to its own settings; composer replacement alone does not disable that behavior.

## Architecture

The application has two parts: frontend integrations and a shared backend. An input companion is the frontend role and user experience. It can use a native plugin API or a platform connector, depending on the client.

The diagram shows local adapters; remote-hosted adapters need the bridge described below.

```mermaid
flowchart LR
    subgraph InputMachine[Machine where the user types]
        Codex[Existing Codex input]
        Claude[Existing Claude Code input]
        Connector[Codex companion connector: research]
        Mod[Claude Code mod: documented candidate]
        Review[Frontend review UI and draft lifecycle]
        Backend[Shared local backend]
        Codex <--> Connector
        Claude <--> Mod
        Connector <--> Review
        Mod <--> Review
        Review <--> Backend
    end
    Backend --> Editor[Configured editing model]
    Codex --> CodexAgent[Native Codex conversation]
    Claude --> ClaudeAgent[Native Claude Code conversation]
```

Native APIs take priority when they expose the required lifecycle. For Codex, investigate operating-system accessibility and input APIs without changing installed client bundles. A terminal needs an adapter that understands the actual prompt control; a launcher or stream of keystrokes alone does not provide that understanding.

| Component | Responsibility |
| --- | --- |
| Client adapter | Identify eligible composer input, hold submission, bind the review to its destination, apply the choice, preserve native fields, and observe acceptance. |
| Platform connector | Access the supported input control, track focus and control identity, and position an external card. No English-editing policy belongs here. |
| Review frontend | Display original and suggestion, collect an explicit decision, manage cancellation, and explain stale or failed reviews. A native plugin may provide this UI. |
| Shared backend | Protect literals, call the configured editing provider, validate output, manage review state and approvals, and provide optional local history. |
| Editing provider | Run an isolated editing request using its own authentication and model configuration. The target coding assistant does not determine the provider. |

The new frontend must not depend on private Codex webview symbols. The existing app-server adapter and bubble bridge are prototype integrations, not prerequisites for the companion.

## What plugins can provide

Codex's documented `UserPromptSubmit` hook can inspect and block submission, but exposes no prompt replacement field. Packaging the same hook in a plugin does not add a composer API. Hook trust remains a separate installation requirement. These are documented capabilities, not evidence that an external companion can edit the existing input. [Codex hooks](https://learn.chatgpt.com/docs/hooks#userpromptsubmit)

OpenAI's documented plugin UI uses MCP tool-linked resources. We have not found a documented universal Codex API for inserting a pre-submit card and replacing an arbitrary composer draft. Plugins with lifecycle hooks also have distribution restrictions: they can be installed manually in Codex desktop but are not eligible for the public plugin directory. [Plugin UI](https://developers.openai.com/plugins/build/chatgpt-ui), [plugin packaging](https://developers.openai.com/plugins/build/plugins)

Claude Code mods are a stronger native candidate. Their `prompt.submit` handler can pass changed text to `next`, updating the prompt, transcript, and prompt history. Returning `drop` before calling `next` cancels submission and restores the draft. An awaited UI choice can precede that decision. [Mod events](https://code.claude.com/docs/en/plugins/mods/events)

Claude's `AbovePrompt` render site can place a card above the input. Custom mod UI is supported in the terminal and supported Desktop Code sessions; VS Code runs mod hooks but does not draw their UI, and Desktop WSL sessions do not support mods. The documented minimums are CLI 2.1.287 and Desktop's bundled Claude Code 2.1.286, subject to policy and availability. These are research findings, not integrations implemented here. [Mod interface](https://code.claude.com/docs/en/plugins/mods/interface), [mod availability](https://code.claude.com/docs/en/plugins/mods/overview)

## Support is a set of verified capabilities

| Target | Current evidence | Remaining work |
| --- | --- | --- |
| Codex in VS Code | Existing transport adapter and bubble bridge; Windows accessibility probe also read, replaced, and restored an unsent draft. | Prove submission control, native draft-state behavior, and other environments without the bridge. |
| Codex terminal | An earlier offline review-menu probe did not establish complete pre-submit integration. | Identify the native prompt and prove all companion capabilities. |
| Codex desktop | No companion integration implemented. | Test each available OS/client combination, including remote projects. |
| Codex hooks/plugins | Documented capture and blocking; no documented prompt replacement. | Determine whether any supported API closes the composer-access gap. |
| Claude Code terminal / supported Desktop Code | Documented native mod events and UI. | Verify an installed runtime, event origin, timeout behavior, and review delivery. |
| Claude Code VS Code | Mod hooks documented; custom mod UI unavailable. | Find a supported review frontend and prove the full flow. |

macOS, Windows, and Linux are deployment targets, not a present compatibility claim. Support must identify the client, interface, version, OS, and display environment. Accessibility APIs do not imply that a particular client exposes a writable composer or a cancellable submission.

## Local and remote execution

The companion UI, platform connector, and default backend run on the machine where the user types. The coding agent and project may run locally, in WSL, or over SSH. Refinement does not require Word Refiner to know a private Codex instance ID or start a second coding session: the frontend returns the selected text to the existing input.

A workspace extension or terminal plugin may execute on the remote machine. Its loopback address then refers to that machine. Such an integration needs an explicit authenticated bridge to the user's local service; remote deployment must not expose an unauthenticated review endpoint. A remote project is identified by an environment identity and project scope, not by pretending its path exists on the input machine.

Frontend activation should start or discover the backend automatically. First-time setup can still require installation, client enablement, provider authentication, or OS permissions. Those requirements must be stated accurately; a plugin package alone cannot remove them.

## Review lifecycle and approval binding

The proposed lifecycle is:

```text
draft -> held -> refining -> awaiting decision -> approved
approved -> applying -> submitting -> accepted
submitting -> delivery unknown / rejected
held / refining / awaiting decision / approved -> cancelled / stale / error
applying -> cancelled / stale / error
```

Each composer has at most one active review. Repeated submit actions while held do not queue duplicate sends. Separate conversations retain separate identities and can continue their unrelated activity.

An approval is single-use and bound to:

- The request ID, draft revision, and exact selected text.
- The client instance, input control, and conversation identity where available.
- The project/environment scope and a fingerprint of native attachments or other relevant draft state.
- An expiry and the active review lifecycle.

If a public conversation ID is unavailable, use an opaque frontend identity with invalidation on destination changes. Never guess a thread ID from text or reuse approval after switching chats.

Before applying, read the current draft and verify its revision, control, destination, and attachments. A changed draft invalidates approval and needs a new review. Applying must not overwrite newer edits. Read the selected text back before submission, and invalidate the operation on intervening changes. Whether the native API can make this sequence sufficiently reliable is a verification requirement, not an assumed atomic operation.

Programmatic replacement and submission need a scoped, single-use re-entry guard. It must not disable review globally or bypass the next human draft. If submission outcome is unknown, preserve that state and do not automatically retry: a retry could duplicate a message.

Editing the draft precedes submission. Acceptance and transcript synchronization remain separate observations. The frontend must not fabricate a delivered bubble or patch an installed transcript renderer. The target behavior is one native message containing the selected text; it must be checked against native history and, where observable, the coding model's received text.

## Eligible input and protected content

Only a human draft in a supported chat composer is eligible. Title generation, agent traffic, tool continuations, structured question replies, search boxes, and terminal command prompts must not trigger refinement. A normal typed prompt answering a question remains eligible. Classification uses control identity and documented event metadata rather than words such as “title” or “agent.” Programmatic native submissions need an origin check; a submit event alone is insufficient evidence of human input.

English corrections preserve meaning, tone, constraints, questions, and uncertainty. The editor must not answer the request, add instructions, or translate non-English prose. Reuse the existing protected-literal validation for fenced code, inline code, URLs, and paths; extend coverage only with meaningful tests. Preserve Markdown, whitespace, attachments, and client commands. If an embedded native range cannot be updated correctly, refuse that replacement.

Non-text context stays with the frontend. Attachments are not sent to the editing model merely because they accompany a draft. Native IDE context is controlled separately from the plaintext being refined.

## Review UI and recovery

The preferred card is anchored above the actual input. It shows progress while refining, then the suggestion, **Show original**, and the three explicit actions. **Send refined** remains visible for unchanged text. Dismissal, Escape, expiry, and interruption cancel the held submission.

External positioning must follow window movement, scrolling, resizing, and display scaling. If the input is no longer identifiable, suspend or cancel the review rather than attach it to another window. The card needs keyboard access, readable contrast, screen-reader labels, and reduced-motion support. IME composition and the client's newline shortcut must continue working.

On cancellation, retain the user's latest unsent draft. If applying selected text has already begun, restore the snapshot only when the same input still contains the text Word Refiner applied; never overwrite subsequent user edits. Failed replacement blocks sending. An editing-model error can still permit an explicit **Send original** after destination validation.

## API, storage, and compatibility

The implemented review protocol 3 (`contracts/review-protocol.json` in the earlier tree) was a review transport. The server accepted an already-prepared suggestion and delegated the UI to VS Code. [Retirement record](2026-11-23-retire-legacy-codex-integration.md)

Introduce a separately versioned draft API only after composer feasibility is established. Proposed operations cover draft creation/refinement, cancellation, explicit decisions, and delivery reporting. Proposed fields include frontend capabilities, draft revision, opaque target identity, scope, expiry, and acceptance evidence. These fields and endpoints are not implemented by this document.

Preserve authenticated, bounded loopback transport, request matching, protected-token validation, and transactional approvals. Keep credentials out of responses and ordinary logs. Read only an eligible focused control, avoid collecting global typing history, and make retained prompt history configurable. Existing stored messages must survive migration. Remote bridging requires equivalent authentication and scope checks.

Existing hook launchers, settings, protocol 3, and the current VS Code flow remain compatible. Do not activate both review paths for the same draft. A later opt-in companion migration must restore any existing private UI patch through its exact restoration mechanism and choose one review owner. This documentation task changes no installed client or active settings.

## Decisions still requiring evidence

The [Windows composer experiment](2026-10-11-codex-composer-access.md) demonstrated exact draft readback, replacement, and restoration through accessibility. Submission blocking, card positioning, native draft-state updates, and acceptance observation remain additional gates. Other clients and platforms still require composer-access experiments.

The [submission-hold experiments](2026-10-11-submission-hold-experiments.md) held keyboard and mouse activation in a controlled Windows receiver, but accessibility invocation bypassed those hooks. The bundled Codex runtime blocked explicit prompt-hook denials and continued after hook crash, timeout, or invalid output. Neither result establishes the complete approval boundary; native failure handling and input-origin binding remain required evidence.

An integration that can only read text is not ready. One that can replace text but cannot stop the original submission is not ready either. A manual shortcut may be a useful experiment, but it does not satisfy the selected automatic-submit experience. If a required capability fails, record the limitation and revisit the integration rather than describing a partial prototype as cross-client support.
