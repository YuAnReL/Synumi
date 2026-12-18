# Shared workflow authoring specification

The Dashboard Agent and the portable Skill both described how to choose a workflow version and acquire input. The Python packager and Rust engine maintained separate lists of input controls. This made it possible to ship a working control while an authoring tool still rejected it or recommended another source.

## What to edit

The [Skill references](../skills/synumi-workflow/references/) are the source for both authors.

- [Workflow format](../skills/synumi-workflow/references/workflow-format.md) covers authoring decisions, graph versions, nodes, launch guidance, delivery and verification. Its linked scripted and interactive Input contracts describe each acquisition path.
- [Input capabilities](../skills/synumi-workflow/references/input-capabilities.json) defines the entry kinds and their readable modalities, permitted form methods, wire fields and version-specific attachments. A custom form can use the rows without an attachment version. Version 7 raw files remain available only for legacy edits.
- Keep the Dashboard's tool protocol, local context and synthetic preview arguments in the Rust authoring adapter. Keep external file generation, packaging and handoff in the [Skill entry point](../skills/synumi-workflow/SKILL.md).

The backend embeds the references at build time. Rust deserializes the embedded catalog into typed records once and uses them for entry enumeration, acquisition, form validation, wire fields and authoring requests. The Python packager resolves the same catalog relative to its own installed directory. Both validators reject multiple required modalities targeting the same data slot. The receiving model's supported inputs and the current draft's local restrictions still come from the running app.

The catalog describes implemented controls. New native actions still require implementation, permission checks and tests. Neither an imported workflow nor a change to an installed Skill alters a running application's permissions.

## Compatibility and distribution

The graph format, saved settings and package layout are unchanged. Existing clients can keep their packages. Rebuild the desktop app after specification changes. Distribute the complete Skill directory from the matching revision, including the references beside the scripts. A local development link follows the checked-out files, including branch changes. Standalone copies and compiled applications stay at their released revision.

## Verification

- The backend passed 77 tests. Checks cover embedding the Skill references, transporting the catalog, reading advertised entries, isolating raw files and distinguishing form controls from model capabilities.
- The frontend built successfully and passed 79 tests. Locked desktop checks passed on Windows and Apple Silicon macOS. Host tests passed on Windows (59, with the optional public metadata probe ignored) and macOS (52).
- The Skill validator passed. All 10 packaging tests passed on both platforms. On Windows the locally linked Skill packaged all five bundled examples. An isolated WebView2 release build imported each example.
- A loopback provider compared the actual instructions and input data from two Dashboard Agent requests with the linked Skill. The screenshot draft opened in form mode and displayed the optional question. The test also checked the manual launch hint and missing-sample response.
- The Windows distribution ZIP was extracted and the executable matched the normal release build. Interactive verification used an isolated application identifier. No live model call, native capture or editor reload was performed.
