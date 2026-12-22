use super::{AuthorKind, Field, Modality, Node, NodeKind, PatchOperation, Route, Wire, Workflow};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

/// Only static rules, schema paths, numeric positions and typed enums may cross
/// the model boundary. No parser messages, identifiers or proposed content.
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

impl ValidationIssue {
    pub(super) fn new(code: &'static str, path: impl Into<String>, hint: &'static str) -> Self {
        Self {
            code,
            path: path.into(),
            hint,
            field: None,
            target: None,
            action: None,
            expected: None,
            actual: None,
            rejected_graph: None,
        }
    }

    pub(super) fn with_type(mut self, expected: &'static str, value: Option<&Value>) -> Self {
        self.expected = Some(expected);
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
            )
        }
    }
}

// Serde's untagged legacy readers intentionally hide the nested failure.
// On rejection only, locate a malformed element using the same typed readers.
fn check_list<T: DeserializeOwned>(
    value: &Value,
    path: &str,
    hint: &'static str,
) -> Result<(), ValidationIssue> {
    let items = value
        .as_array()
        .ok_or_else(|| ValidationIssue::invalid(path, "Supply a JSON array.").with_type("array", Some(value)))?;
    for (index, item) in items.iter().enumerate() {
        if T::deserialize(item).is_err() {
            let issue = ValidationIssue::invalid(format!("{path}[{index}]"), hint);
            return Err(if item.is_object() {
                issue
            } else {
                issue.with_type("object", Some(item))
            });
        }
    }
    Ok(())
}

pub(super) fn definition_error(raw: &str) -> ValidationIssue {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return ValidationIssue::invalid(
            "definition",
            "Return a complete JSON graph. Check quotes, escapes and closing brackets.",
        );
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
    check_list::<Node>(&value["nodes"], "definition.nodes",
        "Check id, name, type and required fields for this node type. Use the specified Input format for the graph version.")
        .and_then(|_| check_list::<Route>(&value["routes"], "definition.routes",
            "Use from and to node IDs and an optional branch exit."))
        .and_then(|_| check_list::<Wire>(&value["wires"], "definition.wires",
            "Use from, to and field. Use vision for images or video."))
        .err()
        .unwrap_or_else(|| ValidationIssue::invalid("definition",
            "Check parameter and dependency types. Keep script sources, launch settings and extra keys outside the graph."))
}

pub(super) fn arguments_error(raw: &str) -> ValidationIssue {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return ValidationIssue::invalid(
            "arguments",
            "Return valid JSON for arguments, with no prose or trailing commas.",
        );
    };
    if let Some(operations) = value.get("operations") {
        if let Err(issue) = check_list::<PatchOperation>(
            operations,
            "arguments.operations",
            "Use a supported op with its exact fields. Supply the entire node for set_node.",
        ) {
            return issue;
        }
    }
    if let Some(condition) = value
        .get("suggested_launch_condition")
        .filter(|v| !v.is_null())
    {
        if super::LaunchCondition::deserialize(condition).is_err() {
            return ValidationIssue::invalid(
                "arguments.suggested_launch_condition",
                "Choose open_form or match_input.",
            );
        }
    }
    ValidationIssue::invalid("arguments",
        "Use only documented action fields. Revisions must be strings. Check sample, expectation and requirements types.")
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
