# Codex composer accessibility experiment

Date: 2026-10-11

Result: reading, replacing, and restoring an unsent Codex draft succeeded through Windows accessibility. Submission interception and native delivery remain unverified.

This is the first experiment in the [input companion development plan](2026-10-11-input-companion-development.md). It establishes a useful capability on the current setup, not a complete companion or support for every Codex version.

## Environment and scope

| Item | Observed setup |
| --- | --- |
| Visible client | Codex sidebar in the project's Windows VS Code window. |
| VS Code version | 1.140.0, reported by the Windows process. |
| Project environment | WSL2, Ubuntu-26.04. |
| Probe location | Python launched from WSL; Windows PowerShell accessed the Windows UI. |
| Native accessibility APIs | Microsoft Active Accessibility and UI Automation, using Windows/.NET libraries already present. |
| Codex UI build | Not independently established by this experiment. Multiple extension versions are installed. |
| Running workspace app-server | A read-only process-path check found a runtime under the 26.930.51102 extension installation. That does not establish the UI bundle version. |

No prompt was submitted, no editing-model request was made, and no installed client files or global settings were changed. The probe did not use the existing app-server adapter or private bubble bridge to read or write the draft. Existing integrations were not reconfigured.

## Procedure and evidence

The first UI Automation scan exposed only 14 window-shell controls, with no editable field. A standard `AccessibleObjectFromWindow` request for the project's client area returned success. After that request, UI Automation exposed the application's content, including editable controls. This is an observation about this session; it is not a guarantee that every Chromium client initializes accessibility identically. [Microsoft's accessibility API](https://learn.microsoft.com/en-us/windows/win32/api/oleacc/nf-oleacc-accessibleobjectfromwindow)

The probe located a visible Edit control with the accessible class token `ProseMirror`, beneath a Document named `Codex`. The same window also exposed a source-editor input and a terminal input, which were excluded. This selector uses public accessibility metadata and must still be tested against client changes, multiple chats, and question controls.

Both ValuePattern and TextPattern returned the same composer text. ValuePattern reported that the control was writable. The user confirmed that a synthetic draft was in this Codex sidebar. The entered short test sentence matched the approved sample after trimming whitespace; the probe preserved the exact captured whitespace for restoration.

The successful round trip performed these operations:

1. Read the synthetic original and verify that exactly one target matched.
2. Recheck the target identity and exact draft before writing.
3. Use ValuePattern to replace the draft with this synthetic text:

   ```text
   Word Refiner probe: can you help me?
   Second line: café 😀
   Keep `x = 1`, C:\demo\file.py and https://example.invalid/path.
   ```

4. Read back the replacement through both value and text interfaces. Both matched exactly, including line breaks and Unicode.
5. Recheck the target and restore the exact original draft, including its spacing.
6. Run another read-only inspection, confirming that the synthetic original remained present.

The API writes the control's value; we used it without injecting JavaScript, accessing a private client function, pressing keys, or using the clipboard. [Microsoft ValuePattern.SetValue](https://learn.microsoft.com/en-us/dotnet/api/system.windows.automation.valuepattern.setvalue?view=windowsdesktop-9.0)

| Capability | Result | Limit of the evidence |
| --- | --- | --- |
| Access Windows UI from this WSL environment | Passed | Through Windows PowerShell interop; a Linux-only accessibility process was not tested. |
| Locate this Codex input | Passed for the observed single-input state | Full destination and human-input classification are not established. |
| Read current draft | Passed | Both interfaces agreed; the synthetic replacement was also read back exactly. |
| Replace draft through native accessibility | Passed | One synthetic multiline/Unicode example on this setup. |
| Restore original | Passed | Exact comparison, with original whitespace preserved. |
| Refuse ambiguous targets | Observed | A separate scan found two matching controls; round-trip mode stopped before writing. |
| Hold submission while reviewing | Unverified | No submit action or keyboard interception was attempted. |
| Update the client's complete submission state | Unverified | Accessibility readback does not prove which text a later native submission would send. |
| Preserve attachments, caret, and undo history | Unverified | No attachment, selection, or undo experiment was performed. |
| Native bubble/history and model receipt | Unverified | No message was sent. |
| macOS, Linux UI, CLI, and desktop app | Unverified | This experiment tested Windows VS Code only. |

## Repeatable probe

The research tool is [probe_codex_composer.py](../tools/probe_codex_composer.py), with [Windows accessibility operations](../tools/probe_codex_composer.ps1). Run from this repository on Windows with Python and Windows PowerShell, or from WSL with working Windows PowerShell interop:

```bash
python3 tools/probe_codex_composer.py
```

Inspection is the default. It prints metadata and capability results, not draft contents or window titles. The title filter defaults to `word-refiner`; use `--window-title-contains` or `--process-id` to select another project window. Exactly one matching VS Code window and one visible candidate composer are required.

For the synthetic round trip, leave either `Word Refiner probe: can you helps me?` or `can you helps me?` unsent in that input, then run:

```bash
python3 tools/probe_codex_composer.py --mode round-trip
```

Only these known samples are accepted, ignoring case and surrounding whitespace for fixture recognition. Actual replacement and restoration compare exact text; the original spacing is retained. There is no general-purpose arbitrary-draft write mode.

The tool does not submit, click, press keys, or contact a model. It refuses ambiguous or changed targets. Cleanup restores only its own known replacement, so it cannot intentionally overwrite a newer user edit. The wrapper bounds execution to 30 seconds. If the process times out, restoration is unverified; inspect the remaining test draft before continuing. These checks do not make the read/compare/write sequence atomic.

## Validation and next experiment

Performed: native read-only inspections, a successful synthetic replacement/restoration with exact dual-interface readback, observed ambiguous-target refusal, a subsequent inspection of the restored draft, Python compilation, and repository whitespace/reference checks. Application test suites are not evidence for native composer access and were not required for this isolated research tool.

Next, investigate whether a supported API can hold both keyboard and button submission before the original reaches Codex. Also establish the active UI build, destination identity, attachment changes, and how native draft state reacts to accessibility replacement. A controlled receiver should precede any test that sends a real model turn.

Reading and writing are now demonstrated on this setup. They do not remove the remaining requirement to prove safe submission control.
