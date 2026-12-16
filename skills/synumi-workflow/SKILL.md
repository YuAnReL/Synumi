---
name: synumi-workflow
description: Create or revise importable Synumi .synumi workflows from a user's request. Use when authoring Synumi v0.2.0 workflow graphs, JavaScript steps, branches, adjustable parameters, or a revision of an exported Synumi workflow.
---

# Author a Synumi workflow

Read [the Synumi workflow format](references/workflow-format.md) before writing the graph. Use the user's language for names, prompts, parameter labels, and delivery notes.

For new workflows, read [the scripted Input contract](references/scripted-input.md) and use graph version 5. Use version 8 for document Input. Choose a `file` source and a `document` modality. Connect the document field directly from Input to each LLM that needs the batch. Each connected LLM consumes all documents in one request and emits text. See the [document extraction example](assets/document-llm/workflow.json). Preserve version 7 for [legacy raw-file workflows](assets/document/workflow.json). Users can choose to match existing data or open the built-in form in Synumi. Read [the interactive Input contract](references/interactive-input.md) when maintaining a version 6 workflow with custom form fields. Use versions 3 and 4 for older importers.

1. Establish where each run gets its input, which fixed steps it follows, and how the result reaches the user. Ask about an ambiguity only when an assumption would change the workflow materially. Default to the selected or focused text and a visible result when the request leaves those choices open.
2. Declare the required modalities and put input selection and fallback in the Input script. Use JavaScript for deterministic processing such as filtering and formatting. Use an LLM for interpretation or writing. Use Branch nodes for decisions after Input. Expose adjustable workflow settings as parameters. When revising, preserve unaffected node IDs, scripts, and parameter values.
3. Write UTF-8 `workflow.json` and each referenced `scripts/<name>.js` into a draft directory. For an existing `.synumi` export, inspect its graph, scripts, and dependency lock before revising. [The checklist example](assets/checklist/workflow.json) uses standalone JavaScript. [The statistics example](assets/statistics/workflow.json) uses a locked npm ES-module package.
4. Build the importable package with `python scripts/package_workflow.py <draft-dir> <output.synumi>` from the skill folder. Use `python3` if that is the Python command on the host. The helper checks the bundle and referenced files without running them. If you cannot create the archive, provide the named source files and the packaging command.
5. When Synumi is available, import the draft and prepare its dependencies, then test with representative input and a sample for each relevant branch. Check that the selected model accepts the declared modalities before trying a media workflow. Describe any checks that still need the app, a model, or a real input.

When authoring scripted Input, declare the required modalities and bind only the entries the workflow uses. Write the acquisition rules and the returned diagnostics as part of the Input script. Each missing required modality needs an explanation tied to the conditions that were evaluated. Test a match and an expected skip before testing downstream nodes.

Deliver the `.synumi` file with a brief description of its inputs, editable parameters, and output. In Synumi, open **Dashboard → Workflows → Import**, bind local data entries for scripted Input, and use **Test acquisition** and **Test draft**. The user selects **Freeze workflow** to make it available in the workflow list. A package carries the graph, scripts, and parameter values. The user configures the provider, any local input file, and any optional direct shortcut in Synumi.
