use super::*;

// All fields here come from the host or the accepted draft. In particular,
// diagnostics about a rejected proposal cannot replace the accepted graph.
fn core(
    request: &AuthorRequest,
    capabilities: &[Modality],
    notes: &Requirements,
    context: &Value,
) -> Value {
    let mut input = json!({
        "instruction":request.instruction, "turn":request.turn,
        "requirements":notes.values().collect::<Vec<_>>(),
        "user_input_modalities":request.input_modalities, "user_input_source":request.input_source,
        "model_input_capabilities":capabilities,
        "input_entry_capabilities":input_entry_capabilities(),
        "input_form_capabilities":input_form_capabilities(request.draft.as_ref()),
        "current_form_fields":request.draft.as_ref().map(|draft| draft.form_fields().iter()
            .map(|field| json!({"modality":field.modality,"methods":field.methods,"required":field.required}))
            .collect::<Vec<_>>()),
        "tool_context":context["state"], "recent":[],
        "context_coverage":{"workflow":"none","omitted":[],"history":context["history"]},
    });
    for key in [
        "validation_error",
        "failure_evidence",
        "changes",
        "input_bindings",
        "attached_input_file",
    ] {
        if !context[key].is_null() {
            input[key] = context[key].clone();
        }
    }
    if let Some(draft) = &request.draft {
        let images = draft
            .form_fields()
            .into_iter()
            .find(|f| f.modality == Modality::Image);
        if let Some(field) = images {
            use super::super::FormMethod;
            let upload = field.methods.contains(&FormMethod::File);
            input["image_input"] = json!({
                "can_upload_existing_image":upload,"can_paste_image":field.methods.contains(&FormMethod::Paste),
                "can_capture_screenshot":field.methods.contains(&FormMethod::Screenshot),
                "preview_exercises_picker":false, "preview_exercises_capture":false,
                "selected_source":request.input_source,
                "file_method_missing_for_selected_file":request.input_source == Some(Input::File) && !upload
            });
        }
    }
    input
}

fn fragment(text: &str, offset: usize, bytes: usize) -> Value {
    let end = text.floor_char_boundary(bytes.min(text.len()));
    json!({"content":&text[..end],"offset":offset,
        "next_offset":(end < text.len()).then_some(offset + end)})
}

fn focus(draft: &Workflow, context: &Value, bytes: usize) -> Option<Value> {
    let fault = &context["failure_evidence"];
    let change = context["changes"]
        .as_array()
        .and_then(|items| items.iter().rev().find(|item| item["status"] == "applied"));
    let target = fault["node"].as_str().or_else(|| change?["node"].as_str());
    let mut path = fault["script"]
        .as_str()
        .or_else(|| change?["script"].as_str());
    let mut view = json!({});
    if let Some(node) = draft.nodes.iter().find(|n| Some(n.id.as_str()) == target) {
        view["node"] = json!(node);
        view["wires"] = json!(draft
            .wires
            .iter()
            .filter(|w| w.from == node.id || w.to == node.id)
            .collect::<Vec<_>>());
        view["routes"] = json!(draft
            .routes
            .iter()
            .filter(|r| r.from == node.id || r.to == node.id)
            .collect::<Vec<_>>());
        if let NodeKind::Program { script } = &node.kind {
            path = Some(script);
        }
    }
    if let Some((path, source)) = path.and_then(|path| draft.scripts.get_key_value(path)) {
        let start = fault["line"]
            .as_u64()
            .and_then(|line| {
                source
                    .split_inclusive('\n')
                    .scan(0usize, |n, s| {
                        let offset = *n;
                        *n += s.len();
                        Some(offset)
                    })
                    .nth(line.saturating_sub(1) as usize)
            })
            .map_or(0, |n| {
                source.floor_char_boundary(n.saturating_sub(bytes / 3))
            });
        view["script"] = json!(path);
        view["total_bytes"] = json!(source.len());
        view["source"] = fragment(&source[start..], start, bytes);
    }
    (!view.as_object()?.is_empty()).then_some(view)
}

fn add_graph(
    input: &mut Value,
    draft: &Workflow,
    context: &Value,
    fits: &impl Fn(&Value) -> bool,
) -> bool {
    input["context_coverage"]["workflow"] = json!("full");
    input["current_workflow"] = json!(draft);
    if fits(input) {
        return true;
    }
    input.as_object_mut().unwrap().remove("current_workflow");
    let readable = context["state"]["reads_remaining"]
        .as_u64()
        .unwrap_or(0)
        > 0;
    input["context_coverage"]["omitted"].as_array_mut().unwrap().push(json!({
        "field":"current_workflow","reason":"budget","readable":readable,
        "read":readable.then_some("read_workflow by node, script or parameter with tool_context.revision")
    }));
    input["context_coverage"]["workflow"] = json!("index");
    input["workflow_index"] = workflow_index(draft);
    if !fits(input) {
        input["workflow_index"] = json!({"name":draft.name,
            "nodes":draft.nodes.iter().map(|n|&n.id).collect::<Vec<_>>(),
            "scripts":draft.scripts.keys().collect::<Vec<_>>(),
            "parameters":draft.parameters.keys().collect::<Vec<_>>()});
        if !fits(input) {
            return false;
        }
    }
    for bytes in [6144, 2048, 512, 128] {
        let Some(detail) = focus(draft, context, bytes) else {
            break;
        };
        input["context_coverage"]["workflow"] = json!("partial");
        input["workflow_detail"] = detail;
        if fits(input) {
            return true;
        }
        input.as_object_mut().unwrap().remove("workflow_detail");
        input["context_coverage"]["workflow"] = json!("index");
    }
    true
}

// Resolve a host-supplied path such as arguments.operations[1] in both
// string-encoded and nested replies. A rejected patch is never applied here.
fn rejected_field(previous: &CompletedReply, path: &str) -> Option<Value> {
    let body = output_json_body(&previous.settings, &previous.text).ok()?;
    let mut field: Value = serde_json::from_str(body).ok()?;
    for part in path.split('.') {
        if let Some(raw) = field.as_str() {
            field = serde_json::from_str(raw).ok()?;
        }
        field = if let Some((key, index)) = part.split_once('[') {
            field.get_mut(key)?.get_mut(index.strip_suffix(']')?.parse::<usize>().ok()?)?.take()
        } else {
            field.get_mut(part)?.take()
        };
    }
    Some(field)
}

// Keep the full, unmodified response whenever possible. A compact retry may
// need a slice of the decoded field whose coordinates the parser reported.
fn add_previous_reply(input: &mut Value, previous: &CompletedReply, fits: &impl Fn(&Value) -> bool) {
    let raw = &previous.text;
    input["previous_reply"] = json!({"content":raw,"complete":true,"path":"reply","start_pos":0});
    if fits(input) {
        return;
    }

    let issue = &input["validation_error"];
    let pos = issue["json_error"]["pos"].as_u64().unwrap_or(0) as usize;
    let syntax = issue["json_error"].is_object();
    let target = if issue["scope"] == "candidate" {
        issue["origin_path"].as_str()
    } else {
        issue["path"].as_str()
    };
    let mut path = target.unwrap_or("reply").to_owned();
    let mut field = (path != "reply").then(|| rejected_field(previous, &path)).flatten();
    // Missing values have no excerpt. Include the nearest containing operation
    // or node for scalar errors too, without discarding a useful smaller value.
    if !syntax && field.as_ref().is_none_or(|v| !v.is_object() && !v.is_array()) {
        while let Some((parent, _)) = path.rsplit_once('.') {
            let Some(value) = rejected_field(previous, parent) else {
                path = parent.to_owned();
                continue;
            };
            input["previous_reply"] = json!({"path":parent,"complete":false,"value":value});
            if fits(input) {
                return;
            }
            if field.is_none() {
                path = parent.to_owned();
                field = Some(value);
            }
            break;
        }
    }
    if let Some(value) = &field {
        if !syntax {
            input["previous_reply"] = json!({"path":path,"complete":false,"value":value});
            if fits(input) {
                return;
            }
        }
    }
    let (source, scope) = match field.as_ref().and_then(Value::as_str) {
        Some(text) => (text, path.as_str()),
        None => (raw.as_str(), "reply"),
    };
    let center = source.char_indices().nth(pos).map_or(source.len(), |(i, _)| i);
    for bytes in [8192, 2048, 512, 128, 32] {
        let start = source.ceil_char_boundary(center.saturating_sub(bytes / 2)
            .min(source.len().saturating_sub(bytes)));
        let end = source.floor_char_boundary((start + bytes).min(source.len()));
        input["previous_reply"] = json!({
            "content":&source[start..end], "complete":false, "path":scope,
            "start_pos":source[..start].chars().count()
        });
        if fits(input) {
            return;
        }
    }
    input.as_object_mut().unwrap().remove("previous_reply");
    input["context_coverage"]["omitted"].as_array_mut().unwrap()
        .push(json!({"field":"previous_reply","reason":"budget","readable":false}));
    if !fits(input) {
        input["context_coverage"]["omitted"].as_array_mut().unwrap().pop();
    }
}

pub(super) fn packed_input(
    request: &AuthorRequest,
    capabilities: &[Modality],
    notes: &Requirements,
    context: &Value,
    previous: Option<&CompletedReply>,
    fits: impl Fn(&Value) -> bool,
    compact: bool,
) -> Option<Value> {
    let mut input = core(request, capabilities, notes, context);
    let optional = [
        "test_case",
        "selected_trial",
        "selected_run",
        "dependency_error",
        "previous_activity",
    ];
    // Reserve room for disclosure before trying larger representations.
    for field in optional
        .into_iter()
        .filter(|k| !context[*k].is_null())
        .chain((!request.recent.is_empty()).then_some("recent"))
    {
        let report = context[field]["id"]
            .as_str()
            .filter(|_| matches!(field, "selected_trial" | "selected_run"));
        let readable = report.is_some()
            && context["state"]["reads_remaining"]
                .as_u64()
                .unwrap_or(0)
                > 0;
        input["context_coverage"]["omitted"]
            .as_array_mut()?
            .push(json!({
                "field":field,"reason":if compact {"compact"} else {"budget"},
                "readable":readable,"report":report.filter(|_|readable)
            }));
    }
    let last = &context["last_result"];
    if !last.is_null() {
        input["last_result"] = last.clone();
    }
    let mut packed = pack_current(input, request.draft.as_ref(), context, &fits)?;
    if let Some(previous) = previous {
        add_previous_reply(&mut packed, previous, &fits);
    }
    for field in optional.into_iter().filter(|k| !context[*k].is_null()) {
        let mut candidate = packed.clone();
        candidate[field] = context[field].clone();
        candidate["context_coverage"]["omitted"]
            .as_array_mut()?
            .retain(|v| v["field"] != field);
        if fits(&candidate) {
            packed = candidate;
        }
    }
    if !compact {
        for turn in request.recent.iter().rev() {
            let mut candidate = packed.clone();
            candidate["recent"].as_array_mut()?.insert(0, json!(turn));
            if candidate["recent"].as_array()?.len() == request.recent.len() {
                candidate["context_coverage"]["omitted"]
                    .as_array_mut()?
                    .retain(|v| v["field"] != "recent");
            }
            if !fits(&candidate) {
                break;
            }
            packed = candidate;
        }
    }
    fits(&packed).then_some(packed)
}

// Keep the newest effective change and the current error. A long history
// should lose detail before the accepted draft loses its script sources.
fn pack_current(
    mut core: Value,
    draft: Option<&Workflow>,
    context: &Value,
    fits: &impl Fn(&Value) -> bool,
) -> Option<Value> {
    let place = |mut input: Value| {
        let valid = match draft {
            Some(graph) => add_graph(&mut input, graph, context, fits),
            None => fits(&input),
        };
        valid.then_some(input)
    };
    let first = place(core.clone());
    if first
        .as_ref()
        .is_some_and(|x| x.get("workflow_index").is_none())
    {
        return first;
    }
    if let Some(changes) = core["changes"].as_array_mut() {
        let latest = changes.iter().rposition(|v| v["status"] == "applied");
        for (i, event) in changes.iter_mut().enumerate() {
            if Some(i) != latest {
                if let Some(fields) = event.as_object_mut() {
                    fields.remove("diff");
                    fields.remove("request");
                    if let Some(issue) = fields.get_mut("issue").and_then(Value::as_object_mut) {
                        issue.remove("rejected_graph");
                    }
                }
            }
        }
        core["context_coverage"]["history"]["detail"] = "summary".into();
        if let Some(input) = place(core.clone()) {
            if first.is_none() || input.get("workflow_index").is_none() {
                return Some(input);
            }
        }
    }
    if first.is_some() {
        return first;
    }
    let last = &context["last_result"];
    let content = last["content"].as_str()?;
    let start = last["offset"].as_u64()? as usize;
    for bytes in [2048, 512, 128] {
        if content.len() <= bytes {
            continue;
        }
        let part = fragment(content, start, bytes);
        core["last_result"]["content"] = part["content"].clone();
        core["last_result"]["next_offset"] = part["next_offset"].clone();
        if let Some(input) = place(core.clone()) {
            return Some(input);
        }
    }
    None
}
