# Browser input context verification

Date: 2026-10-18 (Asia/Shanghai).

## Problem and rationale

The user reported that the focused-input shortcut in Chrome immediately showed “Review paused” with a changed-context message. The generic Windows connector hashed the entire closest document, including unrelated prose, every peer's runtime ID, and presentation classes. An owned Chromium fixture reproduced the same failure by adding an unrelated text section while leaving the target input unchanged. This establishes a false-positive cause; it does not establish the exact DOM change on the user's unspecified website.

The fix retains fresh verification before showing or applying a result, while binding the input's destination and local semantic context instead of the whole page's presentation. Source text alone still reaches the isolated editing worker. There are no live provider calls or new runtime dependencies.

## Resulting behavior and implementation

`frontend/platforms/windows/focused-input.ps1` retains the exact process/start time, HWND owner, target runtime ID and full ancestor path, writer method, original text, foreground checks, one explicit write, and verified readback. A replaced input or changed source remains stale. Existing password, read-only, size, embedded-object and trusted-companion checks remain in place. Native Codex capture still delegates to its specialized connector with no generic fallback.

The generic context digest now contains:

- Semantic ancestor group/document names, the target's label/type/automation ID, and direct headings along its ancestor path.
- Read-only document ValuePattern metadata when available. Chromium exposes the document URL there; no address bar or browser profile is read.
- Nearby controls in the closest accessible group, otherwise a pane inside the document, otherwise the native window. For an input directly under a document, only direct semantic peers are included; unrelated containers and ordinary prose are excluded.
- Nearby control type, automation ID, accessible name, and selection-item state. Password names remain redacted and other text-field values are not requested. CSS classes and peer runtime IDs are excluded. The target's own full runtime-ID ancestry remains mandatory.

Transient tooltip, status and progress controls remain outside the digest. A semantically unchanged peer label/button can be recreated without invalidating the target. Local attachment metadata, form labels/selection-item state, document titles, and direct context headings still invalidate review when they change. Context remains local and is serialized as structured parts before hashing, bounded to 1,024 parts and visited local controls, 262,144 characters and three seconds, plus a direct-heading scan limited to 2,048 children in the same time budget.

The generic snapshot context version becomes 2. Version 1 pending snapshots are rejected rather than reinterpreted. Snapshots are ephemeral; restarting the companion clears old reviews and needs no database migration. Provider settings, model choice and account credentials are unchanged. The legacy Codex snapshot and shared review protocols are unchanged.

`frontend/ui/electron/native-input-smoke.js` and its owned HTML fixture cover dynamic page refresh, presentation changes, recreated peers, fields without a semantic group, and updates during synthetic inference. The Send counter uses document event delegation so recreating a button cannot invalidate that assertion.

## Validation

All checks used temporary state, fake inference or owned synthetic windows. No live model call or real draft was used.

- `python3 -m unittest discover -s tests -v`: 95 passed.
- `npm --prefix frontend/ui/vscode test`: 66 passed.
- `npm --prefix frontend/ui/electron test`: 42 passed.
- Windows `native-input-smoke.js`: passed with actual UIA and native text controls. Covers single-line, multiline, plain contenteditable, grouped and ungrouped dynamic pages, unchanged peer recreation, changed context/headings/attachments/text, replaced target, old snapshot rejection, protected/read-only/size guards, hide/return, retained manual edits, one fake inference and explicit Apply without Send. Native Windows Forms multiline text still keeps displayed paragraphs and Chinese text.
- Windows `native-smoke.js`, launched with the owned `Code.exe` fixture: passed. Confirms specialized Codex delegation, legacy compatibility, exact context/attachment checks, strict Apply and trusted review-window transitions remain intact.
- Early native runs stopped safely when Edge became foreground. An isolated diagnostic recorded only foreground process/window identity and confirmed `foreground_changed`; subsequent complete fixture runs passed. No assertions or write protections were relaxed to avoid that interruption.
- The URL-only SPA diagnostic found that Chromium's accessible document URL stayed unchanged after `history.replaceState`. That case is documented as an unsupported generic guarantee, not counted as a passing navigation check. The regression verifies that changed accessible conversation headings reject Apply even when the field is reused.
- Playwright is unavailable; no optional Playwright suite was run. The native Windows checks used actual owned Electron/Chromium windows, rather than a simulated DOM-only accessibility provider.

The portable Windows app was packaged into `dist/electron-browser-context-fix/Word Refiner-win32-x64/`. All 30 bundled frontend/backend runtime files matched source byte-for-byte; test harnesses were excluded. `python3 tools/package_extension.py` also rebuilt the compatibility VSIX with the updated helper; it was not installed.

The local companion configuration was backed up and atomically switched from the focused-inputs build to this build, then the app was restarted and its new executable path verified. Saved provider/model settings and the encrypted account file were verified byte-for-byte unchanged. No VS Code reload occurred. Focused diffs against pre-task snapshots, documentation references, whitespace checks and `git diff --check` passed.

## Remaining limitations

Generic accessibility does not expose a universal conversation ID. In the owned Chromium test, `history.replaceState` changed the DOM URL while the document ValuePattern retained its initial URL. URL-only navigation that reuses the same input, title and semantic anchors cannot be guaranteed detectable. Changed form/conversation headings are still checked; reliable app-specific conversation and attachment binding requires a specialized connector. Local context not exposed by accessibility, or placed outside its input region, also needs an application-specific profile.

A very broad accessible group may still include dynamic content and conservatively pause; changing an ancestor runtime ID still invalidates even if the visible input looks similar. This avoids retargeting a review to a different control. These checks do not provide an atomic cross-process compare-and-set.

The user's actual Chrome website has not been inspected. Owned Electron/Chromium validation establishes this reproduced failure and regression behavior, not compatibility with every browser/site combination. No Playwright installation or browser dependency download is part of this change.
