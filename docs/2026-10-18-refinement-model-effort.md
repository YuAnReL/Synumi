# Explicit model and reasoning effort for refinement

Date: 2026-10-18

## Purpose and selection

The user reported slow refinements and requested the smallest suitable model with its lowest reasoning effort. The active native Windows provider file had no model or effort override, so requests used the Codex runtime defaults.

The [official model documentation](https://learn.chatgpt.com/docs/models) identifies `gpt-6-luna` as the efficient choice for focused, repeatable tasks. The current native Codex model cache lists it as selectable and advertises `low`, `medium`, `high`, `xhigh`, and `max`. This installation therefore selects **`gpt-6-luna` with `low`**. The [API model page](https://developers.openai.com/api/docs/models/gpt-6-luna) also describes `none`, but that level is not advertised by the inspected Codex client. Account metadata availability does not by itself establish successful model inference or a speed improvement.

## Implementation and compatibility

`backend/providers/__init__.py` validates an optional `model_reasoning_effort` string. `backend/providers/codex.py` forwards it as an explicit `-c model_reasoning_effort="VALUE"` override alongside the existing `--model` argument. This is necessary because refinement requests intentionally use `--ignore-user-config`. The [Codex configuration reference](https://learn.chatgpt.com/docs/config-file/config-reference) documents the effort setting and its dependence on model/client capabilities.

Omitting either setting preserves its runtime default. The provider accepts the known effort names `none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`, and `ultra`; it does not claim that every model supports every value. Malformed values fail the existing local settings check before a model call. No dependencies, protocol fields, storage formats, editing instructions, protected-content validation, tools/hooks, sandbox settings, or approval behavior change.

The requested active provider settings are:

```json
{
  "provider": "codex",
  "model": "gpt-6-luna",
  "model_reasoning_effort": "low",
  "timeout_seconds": 60
}
```

Only the Electron companion's selected provider file is updated; the coding conversation's model configuration is independent. The native backend starts a new worker and reads this file for every shortcut use, so the next refinement can pick up the change without restarting Electron. The active portable build also needs the two updated provider modules; their source must match the pre-change repository files before replacement. Original runtime files and provider settings are backed up, with atomic replacement and a concurrent-change check.

## Validation and rollout

Regression coverage checks that the selected model and effort both reach the isolated subprocess, that omitted effort leaves its default alone, and that invalid settings are rejected.

Completed validation:

- `python3 -m unittest discover -s tests -v`: 79 passed.
- `npm --prefix frontend/ui/electron test`: 17 passed.
- `npm --prefix frontend/ui/vscode test`: 66 passed.
- Provider, refinement, and draft-worker tests under the configured native Windows Python: 21 passed.
- The installed native Codex runtime accepted the model and effort overrides in a local `features list` invocation, without a model request.
- After synchronizing the active portable backend, a native synthetic refinement using a fake model process confirmed `--model gpt-6-luna`, `-c model_reasoning_effort="low"`, isolated execution, and exact preservation of protected literals. A local prerequisite check passed with the proposed settings before they were saved.

The two active backend modules were checked against their pre-change hashes, backed up under ignored `data/electron-model-backups/`, and atomically replaced with the tested repository versions. The selected provider file was then updated atomically with only `model` and `model_reasoning_effort` changed. A byte-exact `provider.before-fast-refine.2026-10-18.<unique-id>.json` backup was retained beside it, a concurrent-change check guarded the write, and the saved settings passed the local backend check. Timeout remains 60 seconds. No Electron executable rebuild or app restart was needed.

No new live model generation or real composer mutation was performed, and latency has not been benchmarked. The next explicitly requested refinement reads the new settings. Renderer/browser smoke checks were not needed for these provider-only changes. Documentation references and whitespace were checked before completion.
