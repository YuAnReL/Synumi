use super::{AuthorKind, Field, Modality, Node, NodeKind, PatchOperation, Route, Wire, Workflow};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

/// Only static rules, schema paths and numeric positions may cross the model
/// boundary. Never include a parser message, script, user text or rejected reply.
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
        }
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
        .ok_or_else(|| ValidationIssue::invalid(path, "Supply a JSON array."))?;
    for (index, item) in items.iter().enumerate() {
        if T::deserialize(item).is_err() {
            return Err(ValidationIssue::invalid(format!("{path}[{index}]"), hint));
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
