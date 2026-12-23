use super::{AuthorKind, Field, Modality, NodeKind, PatchOperation, Workflow};
use serde::Serialize;
use serde_json::Value;

mod schema;
mod graph;
pub(super) use graph::PatchOrigins;
pub(super) use schema::{action_error, envelope_error, ACTIONS};

/// Only static rules, schema paths, numeric positions and typed enums belong
/// in persisted issues. The one-use reply for correction is carried separately.
#[derive(Debug, Serialize)]
struct RejectedGraph {
    nodes: Vec<(usize, &'static str, Vec<Modality>)>,
    wires: Vec<(Option<usize>, Option<usize>, Field)>,
    truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct ValidationIssue {
    pub code: &'static str,
    path: String,
    hint: &'static str,
    stage: &'static str,
    scope: &'static str,
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    op: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    allowed: Vec<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    related_paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    origin_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    json_error: Option<JsonDiagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<Field>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<AuthorKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expected: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    actual: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rejected_graph: Option<Box<RejectedGraph>>,
}

#[derive(Debug, Serialize)]
struct JsonDiagnostic {
    reason: &'static str,
    line: usize,
    column: usize,
    pos: usize,
}

// serde_json exposes locations but not its internal syntax error enum. Map only
// known messages to fixed diagnostics. Never forward a deserializer's data.
fn syntax_reason(error: &serde_json::Error) -> (&'static str, &'static str) {
    let message = error.to_string();
    let reason = message.split(" at line ").next().unwrap_or_default();
    match reason {
        "expected `:`" => ("expected_colon", "Insert a colon after the property name."),
        "expected `,` or `}`" => ("object_separator", "Expected a comma between properties or } to close the object."),
        "expected `,` or `]`" => ("array_separator", "Expected a comma between items or ] to close the array."),
        "key must be a string" => ("unquoted_key", "Enclose each property name in double quotes."),
        "expected value" => ("expected_value", "Supply a JSON value at this position. Remove any introductory prose."),
        "expected ident" => ("invalid_literal", "Check the spelling of true, false or null."),
        "trailing comma" => ("trailing_comma", "Remove the comma before the closing bracket or brace."),
        "trailing characters" => ("extra_content", "Remove everything after the first complete JSON value."),
        "invalid escape" => ("invalid_escape", r#"Use a valid JSON escape. Encode a literal backslash as \\."#),
        "invalid number" | "number out of range" => ("invalid_number", "Use a finite number in JSON notation."),
        "invalid unicode code point" | "lone leading surrogate in hex escape" | "unexpected end of hex escape" =>
            ("invalid_unicode", "Check the four hex digits in each Unicode escape and any surrogate pair."),
        "recursion limit exceeded" => ("nesting_limit", "Reduce the nesting depth of the JSON."),
        "EOF while parsing a string" => ("unterminated_string", "Close the string with a double quote and check escapes."),
        "EOF while parsing an object" => ("incomplete_object", "Complete the object and close it with }."),
        "EOF while parsing a list" => ("incomplete_array", "Complete the array and close it with ]."),
        "EOF while parsing a value" => ("incomplete_value", "Finish the missing or incomplete JSON value."),
        s if s.starts_with("control character ") =>
            ("control_character", r#"Escape control characters inside strings. Use \n for a newline."#),
        _ => ("invalid_json", "Check the JSON syntax near this location."),
    }
}

impl ValidationIssue {
    pub(super) fn new(code: &'static str, path: impl Into<String>, hint: &'static str) -> Self {
        let revision = code == "workflowAgentRevisionChanged";
        Self {
            code,
            path: path.into(),
            hint,
            stage: if revision { "revision" } else { "schema" },
            scope: "reply",
            reason: if revision { "stale_revision" } else { "invalid_value" },
            op: None,
            allowed: Vec::new(),
            related_paths: Vec::new(),
            origin_path: None,
            json_error: None,
            field: None,
            target: None,
            action: None,
            expected: None,
            actual: None,
            rejected_graph: None,
        }
    }

    pub(super) fn reason(mut self, reason: &'static str) -> Self {
        self.reason = reason;
        self
    }

    pub(super) fn related(mut self, path: String) -> Self {
        self.related_paths.push(path);
        self
    }

    pub(super) fn outgoing(index: usize, item: usize, op: &'static str, field: &'static str) -> Self {
        let parent = format!("arguments.operations[{index}]");
        let mut issue = Self::invalid(format!("{parent}.{field}[{item}].from"),
            "Each outgoing edge must use the source of its enclosing operation.")
            .reason("source_mismatch").related(format!("{parent}.from"));
        issue.op = Some(op);
        issue
    }

    pub(super) fn syntax(mut self, reason: &'static str) -> Self {
        self.stage = "syntax";
        self.reason(reason)
    }

    pub(super) fn json_syntax(
        path: &'static str, source: &str, body: &str, error: serde_json::Error,
    ) -> Self {
        // The parser counts UTF-8 bytes within the extracted JSON. Report Unicode
        // positions in the original response, including leading lines and fences.
        let start = if body.is_empty() { source.len() } else { source.find(body).unwrap_or(0) };
        let offset = if error.is_eof() {
            body.len()
        } else {
            let line_start = body.split_inclusive('\n').take(error.line().saturating_sub(1))
                .map(str::len).sum::<usize>();
            (line_start + error.column()).saturating_sub(1).min(body.len())
        };
        let prefix = &source[..source.floor_char_boundary(start + offset)];
        let (reason, hint) = syntax_reason(&error);
        let mut issue = Self::invalid(path, hint).syntax(reason);
        issue.json_error = Some(JsonDiagnostic {
            reason,
            line: 1 + prefix.bytes().filter(|&b| b == b'\n').count(),
            column: 1 + prefix.rsplit('\n').next().unwrap_or_default().chars().count(),
            pos: prefix.chars().count(),
        });
        issue
    }

    pub(super) fn with_type(mut self, expected: &'static str, value: Option<&Value>) -> Self {
        self.expected = Some(expected);
        self.reason = if value.is_none() { "missing_field" } else { "wrong_type" };
        self.actual = Some(match value {
            None => "missing",
            Some(Value::Null) => "null",
            Some(Value::Bool(_)) => "boolean",
            Some(Value::Number(_)) => "number",
            Some(Value::String(_)) => "string",
            Some(Value::Array(_)) => "array",
            Some(Value::Object(_)) => "object",
        });
        self
    }

    pub(super) fn with_graph(mut self, graph: &Workflow) -> Self {
        self.scope = "candidate";
        self.stage = "graph";
        self.locate_conflict(graph);
        let index = |id: &str| graph.nodes.iter().position(|node| node.id == id);
        let nodes = graph
            .nodes
            .iter()
            .enumerate()
            .take(32)
            .map(|(i, node)| {
                let (kind, modes): (_, &[Modality]) = match &node.kind {
                    NodeKind::Input { modalities, .. } => ("input", modalities),
                    NodeKind::Llm { modalities, .. } => ("llm", modalities),
                    NodeKind::Output { .. } => ("output", &[]),
                    NodeKind::Branch { .. } => ("branch", &[]),
                    NodeKind::Program { .. } => ("program", &[]),
                };
                (i, kind, modes.iter().take(8).copied().collect())
            })
            .collect();
        let wires = graph
            .wires
            .iter()
            .take(64)
            .map(|wire| (index(&wire.from), index(&wire.to), wire.field))
            .collect();
        self.rejected_graph = Some(Box::new(RejectedGraph {
            nodes,
            wires,
            truncated: graph.nodes.len() > 32 || graph.wires.len() > 64,
        }));
        self
    }

    pub(super) fn invalid(path: impl Into<String>, hint: &'static str) -> Self {
        Self::new("workflowAgentInvalid", path, hint)
    }

    pub(super) fn missing_wire(index: usize, field: Field, target: &NodeKind) -> Self {
        let (target, hint) = match target {
            NodeKind::Output { .. } => ("output",
                "Wire text from the final text producer to Output. A route alone carries no data."),
            NodeKind::Branch { .. } => ("branch",
                "A branch testing a file requires v7 and an incoming file wire."),
            NodeKind::Llm { modalities, .. }
                if field == Field::Text && modalities.contains(&Modality::Image) => ("llm",
                "The LLM declares text input but has no text wire. Instructions and text output do not require text input. For an image-only task, remove text from the LLM modalities and keep the vision wire. If the task needs text, wire it from a node that supplies text."),
            _ => ("llm",
                "Add an incoming wire for the indicated LLM field. A route alone carries no data."),
        };
        Self {
            field: Some(field),
            target: Some(target),
            ..Self::new(
                "workflowInvalidWire",
                format!("definition.nodes[{index}]"),
                hint,
            ).reason("missing_wire")
        }
    }
}

pub(super) fn definition_error(raw: &str) -> ValidationIssue {
    let value = match serde_json::from_str::<Value>(raw) {
        Ok(value) => value,
        Err(error) => return ValidationIssue::json_syntax("definition", raw, raw, error),
    };
    if !value["version"]
        .as_u64()
        .and_then(|v| u8::try_from(v).ok())
        .is_some_and(super::definition::supported_graph_version)
    {
        return ValidationIssue::new(
            "workflowInvalidVersion",
            "definition.version",
            "Specify a supported numeric graph version from 3 to 8.",
        );
    }
    if !value["name"].is_string() {
        return ValidationIssue::new(
            "workflowInvalidName",
            "definition.name",
            "Supply the workflow name as a string.",
        );
    }
    schema::definition(&value)
        .unwrap_or_else(|| ValidationIssue::invalid("definition",
            "Check parameter and dependency types. Keep script sources, launch settings and extra keys outside the graph."))
}

pub(super) fn arguments_error(raw: &str) -> ValidationIssue {
    let value = match serde_json::from_str::<Value>(raw) {
        Ok(value) => value,
        Err(error) => return ValidationIssue::json_syntax("arguments", raw, raw, error),
    };
    schema::arguments(&value)
}

impl Workflow {
    // Authoring can reject impossible connections without changing which
    // historical definitions can be loaded. Path-dependent inputs still need a trial.
    pub(super) fn validate_candidate_wires(&self) -> Result<(), ValidationIssue> {
        for (index, wire) in self.wires.iter().enumerate() {
            let source = self.nodes.iter().find(|node| node.id == wire.from);
            let hint = match source.map(|node| &node.kind) {
                Some(NodeKind::Input { modalities, .. })
                    if !modalities.iter().any(|mode| mode.field() == wire.field) =>
                {
                    "Input does not declare this field. Wire it from a node that produces it, or remove the wire and the corresponding LLM modality."
                }
                Some(NodeKind::Llm { .. }) if wire.field != Field::Text => {
                    "An LLM only produces text. Wire media directly from its original source."
                }
                _ => continue,
            };
            return Err(ValidationIssue {
                field: Some(wire.field),
                ..ValidationIssue::new("workflowInvalidWire", format!("definition.wires[{index}]"), hint)
            });
        }
        for (index, node) in self.nodes.iter().enumerate() {
            let required = match &node.kind {
                NodeKind::Output { .. } => &[Modality::Text][..],
                NodeKind::Llm { modalities, .. } => modalities.as_slice(),
                _ => continue,
            };
            for mode in required {
                let field = mode.field();
                if !self
                    .wires
                    .iter()
                    .any(|wire| wire.to == node.id && wire.field == field)
                {
                    return Err(ValidationIssue::missing_wire(index, field, &node.kind));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_syntax_reports_safe_unicode_positions_and_distinguishes_schema_errors() {
        for (raw, reason, line, column, pos) in [
            ("{\"a\":1,}", "trailing_comma", 1, 8, 7),
            ("{\"a\":1} {}", "extra_content", 1, 9, 8),
            ("{\"a\":\"x\\q\"}", "invalid_escape", 1, 9, 8),
            ("{\"a\":\"中🙂", "unterminated_string", 1, 9, 8),
            ("{\"a\":\"中🙂\n\"}", "control_character", 1, 9, 8),
            ("{\"a\":\n", "incomplete_value", 2, 1, 6),
            ("{\"a\":1", "incomplete_object", 1, 7, 6),
            ("{\"a\": [1", "incomplete_array", 1, 9, 8),
            ("{\"secret\":\"PRIVATE\",\n\"kind\" 0}", "expected_colon", 2, 8, 28),
            ("{\"a\":}", "expected_value", 1, 6, 5),
            ("", "incomplete_value", 1, 1, 0),
        ] {
            let issue = json!(definition_error(raw));
            assert_eq!(issue["json_error"], json!({ "reason":reason,"line":line,"column":column,"pos":pos }), "{reason}");
            assert!(!issue.to_string().contains("PRIVATE"));
        }
        let schema = json!(arguments_error(r#"{"operations":[{"op":"PRIVATE"}]}"#));
        assert_eq!(schema["path"], "arguments.operations[0].op");
        assert_eq!(schema["reason"], "unsupported_value");
        assert!(schema.get("json_error").is_none());
        assert!(!schema.to_string().contains("PRIVATE"));
    }

    fn image_form() -> Value {
        json!({
            "version":6,"name":"Read receipt",
            "nodes":[
                {"id":"src","name":"Upload","type":"input","mode":"interactive","modalities":["image"],
                 "fields":[{"modality":"image","methods":["file"],"required":true,"label":"Image"}]},
                {"id":"read","name":"Read","type":"llm","instructions":"Read the image","modalities":["image"]},
                {"id":"out","name":"Show","type":"output","action":"show"}
            ],
            "routes":[{"from":"src","to":"read"},{"from":"read","to":"out"}],
            "wires":[{"from":"src","to":"read","field":"vision"},{"from":"read","to":"out","field":"text"}]
        })
    }

    #[test]
    fn node_diagnostics_distinguish_bad_encoding_from_unsupported_input_methods() {
        let mut v = image_form();
        let load = |graph:&Value| serde_json::from_value::<Workflow>(graph.clone()).unwrap();
        let old = load(&v);
        assert_eq!(old.form_fields()[0].methods.len(),3);
        old.validate().unwrap();
        let p = "definition.nodes[0].fields[0].methods";
        v["nodes"][0]["fields"][0]["methods"] = json!("screenshot");
        assert!(serde_json::from_value::<Workflow>(v.clone()).is_err());
        let bad = json!(definition_error(&v.to_string()));
        assert_eq!(bad["path"],p);
        assert_eq!(bad["expected"],"array");
        v["nodes"][0]["fields"][0]["methods"] = json!(["file","PRIVATE"]);
        let unknown = json!(definition_error(&v.to_string()));
        assert_eq!(unknown["path"],format!("{p}[1]"));
        assert_eq!(unknown["allowed"],json!(["file","paste","screenshot"]));
        assert!(!unknown.to_string().contains("PRIVATE"));
        for (method,reason) in [("typing","unsupported_value"),("file","duplicate_method")] {
            v["nodes"][0]["fields"][0]["methods"][1] = json!(method);
            let draft = load(&v);
            let issue = json!(draft.validate_detailed().unwrap_err().with_graph(&draft));
            assert_eq!(issue["stage"],"graph");
            assert_eq!(issue["reason"],reason);
            assert_eq!(issue["path"],format!("{p}[1]"));
            assert_eq!(issue["allowed"],unknown["allowed"]);
        }
        v["nodes"][0]["fields"][0]["required"] = json!("yes");
        let patch = json!({"operations":[{"op":"set_node","node":v["nodes"][0]}]});
        assert_eq!(json!(arguments_error(&patch.to_string()))["path"],
            "arguments.operations[0].node.fields[0].required");
    }

    #[test]
    fn links_duplicate_nodes_branches_scripts_and_edges_without_ids() {
        let check = |graph:Value| {
            let draft:Workflow = serde_json::from_value(graph).unwrap();
            let issue = json!(draft.validate_detailed().unwrap_err().with_graph(&draft));
            assert_eq!(issue["scope"],"candidate");
            assert!(!issue.to_string().contains("PRIVATE"));
            issue
        };
        let mut graph=image_form();
        graph["nodes"][1]["id"]=json!("src");
        assert_eq!(check(graph)["related_paths"][0],"definition.nodes[0].id");
        let mut graph=image_form();
        graph["nodes"][1]=json!({"id":"read","name":"read","type":"branch","default":"PRIVATE",
            "cases":[{"exit":"PRIVATE","when":{"op":"empty_text"}}]});
        let issue=check(graph);
        assert_eq!(issue["path"],"definition.nodes[1].cases[0].exit");
        assert_eq!(issue["related_paths"][0],"definition.nodes[1].default");
        let mut graph=image_form();
        graph["nodes"][0]["script"]=json!("scripts/PRIVATE.js");
        graph["nodes"][1]=json!({"id":"read","name":"read","type":"program","script":"scripts/PRIVATE.js"});
        assert_eq!(check(graph)["related_paths"][0],"definition.nodes[1].script");
        let mut graph=image_form();
        let first = graph["wires"][0].clone();
        graph["wires"].as_array_mut().unwrap().push(first);
        assert_eq!(check(graph)["related_paths"][0],"definition.wires[0]");
    }

    #[test]
    fn rejected_image_graph_exposes_modalities_and_edges_without_model_strings() {
        let mut graph = image_form();
        graph["nodes"][1]["modalities"] = json!(["image", "text"]);
        graph["nodes"][1]["instructions"] = json!("PRIVATE");
        graph["nodes"][1]["name"] = json!("PRIVATE");
        let draft: Workflow = serde_json::from_value(graph).unwrap();
        let issue = draft
            .validate_candidate_wires()
            .unwrap_err()
            .with_graph(&draft);
        let out = json!(issue);
        assert_eq!(
            out["rejected_graph"]["nodes"][1],
            json!([1, "llm", ["image", "text"]])
        );
        assert_eq!(out["rejected_graph"]["wires"][0], json!([0, 1, "vision"]));
        assert_eq!(out["field"], "text");
        assert!(!out.to_string().contains("PRIVATE"));
        assert!(!out.to_string().contains("src"));
    }

    #[test]
    fn missing_text_on_image_model_allows_both_input_contracts() {
        let mut graph = image_form();
        graph["nodes"][1]["modalities"] = json!(["text", "image"]);
        let parse = |value: &Value| serde_json::from_value::<Workflow>(value.clone()).unwrap();
        let issue = parse(&graph).validate_candidate_wires().unwrap_err();
        assert_eq!(issue.field, Some(Field::Text));
        assert!(issue.hint.contains("image-only"));

        let image_only = parse(&image_form());
        image_only.validate().unwrap();
        image_only.validate_candidate_wires().unwrap();

        graph["nodes"][0]["modalities"] = json!(["image", "text"]);
        graph["nodes"][0]["fields"].as_array_mut().unwrap().push(json!({
            "modality":"text","methods":["typing"],"required":true,"label":"Question"
        }));
        graph["wires"].as_array_mut().unwrap().push(json!({"from":"src","to":"read","field":"text"}));
        let mixed = parse(&graph);
        mixed.validate().unwrap();
        mixed.validate_candidate_wires().unwrap();

        graph["nodes"][1]["modalities"] = json!(["text"]);
        graph["wires"].as_array_mut().unwrap().pop();
        let issue = parse(&graph).validate_candidate_wires().unwrap_err();
        assert_eq!(issue.field, Some(Field::Text));
        assert!(!issue.hint.contains("image-only"));
    }

    #[test]
    fn candidate_rejects_an_undeclared_input_field_before_preview() {
        let mut graph = image_form();
        graph["nodes"][1]["modalities"] = json!(["image","text"]);
        graph["wires"].as_array_mut().unwrap().push(json!({"from":"src","to":"read","field":"text"}));
        let draft: Workflow = serde_json::from_value(graph).unwrap();
        // Existing definitions still load. The Agent should correct new proposals.
        draft.validate().unwrap();
        let issue = draft.validate_candidate_wires().unwrap_err();
        assert_eq!(issue.code, "workflowInvalidWire");
        assert_eq!(issue.path, "definition.wires[2]");
        assert_eq!(issue.field, Some(Field::Text));
    }

    #[test]
    fn candidate_allows_optional_script_output_and_branch_forwarding() {
        let mut graph = image_form();
        graph["version"] = json!(5);
        graph["nodes"][0] = json!({"id":"src","name":"Input","type":"input","modalities":["image","text"],
            "requires":["image"],"sources":{"copy":"clipboard"},"script":"scripts/input.js"});
        graph["scripts"] = json!({"scripts/input.js":r#"async function run(input) {
            const image = await input.read("copy", "image");
            const note = await input.read("copy", "text");
            return {status: "ready", data: {...image.data, ...note.data}};
        }"#});
        graph["nodes"].as_array_mut().unwrap().push(json!({"id":"check","name":"Check","type":"branch",
            "cases":[{"when":{"op":"present","field":"text"},"exit":"present"}],"default":"missing"}));
        graph["routes"] = json!([
            {"from":"src","to":"check"},{"from":"check","to":"read","exit":"missing"},
            {"from":"check","to":"out","exit":"present"},{"from":"read","to":"out"}
        ]);
        graph["wires"].as_array_mut().unwrap().extend([
            json!({"from":"src","to":"check","field":"text"}),
            json!({"from":"check","to":"out","field":"text"}),
        ]);
        let draft: Workflow = serde_json::from_value(graph).unwrap();
        draft.validate().unwrap();
        draft.validate_candidate_wires().unwrap();
    }

    #[test]
    fn an_llm_cannot_forward_the_image_it_consumes() {
        let mut graph = image_form();
        graph["nodes"].as_array_mut().unwrap().push(json!({"id":"verify","name":"Verify","type":"llm",
            "instructions":"Verify the result","modalities":["image","text"]}));
        graph["routes"][1]["to"] = json!("verify");
        graph["routes"].as_array_mut().unwrap().push(json!({"from":"verify","to":"out"}));
        graph["wires"][1]["to"] = json!("verify");
        graph["wires"].as_array_mut().unwrap().extend([
            json!({"from":"read","to":"verify","field":"vision"}),
            json!({"from":"verify","to":"out","field":"text"}),
        ]);
        let mut draft: Workflow = serde_json::from_value(graph).unwrap();
        draft.validate().unwrap();
        let issue = draft.validate_candidate_wires().unwrap_err();
        assert_eq!(issue.field, Some(Field::Vision));
        draft.wires[2].from = "src".into();
        draft.validate_candidate_wires().unwrap();
    }
}
