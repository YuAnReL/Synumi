---
name: synumi-workflow
description: Create or revise importable Synumi .synumi workflows from a user's request. Use when authoring Synumi v0.2.0 workflow graphs, JavaScript steps, branches, adjustable parameters, or a revision of an exported Synumi workflow.
---

# Author a Synumi workflow

Read the [shared workflow specification](references/workflow-format.md) and [input catalog](references/input-capabilities.json) before designing or revising the graph. Follow the specification's links to the relevant Input contract. For an existing export, inspect its graph, scripts and dependency lock first.

## Deliver an importable workflow

1. Write UTF-8 `workflow.json` and each referenced script in a draft directory. [Checklist](assets/checklist/workflow.json) uses standalone JavaScript. [Statistics](assets/statistics/workflow.json) includes a locked npm dependency.
2. Run `python scripts/package_workflow.py <draft-dir> <output.synumi>` from the skill folder. Use `python3` if needed. The helper validates the package without executing the workflow. If packaging is unavailable, supply the named source files and the command.
3. When Synumi is available, import the draft and prepare any dependencies. Use **Test acquisition** for bound entries and **Test draft** for execution. Report what you verified and any steps requiring a compatible model, real input or permission.
4. Deliver the `.synumi` file with its inputs, parameters, output and recommended launch setting. Explain how to import it in **Dashboard → Workflows → Import**, configure any local bindings and publish it to the workflow list.
