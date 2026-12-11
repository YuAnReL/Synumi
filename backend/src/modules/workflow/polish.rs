use super::{Field, Input, InputSource, Modality, Node, NodeKind, Parameters, Route, Wire, Workflow, SCRIPTED_INPUT_VERSION};
use serde_json::{json, Value};

const PROTECT_SCRIPT: &str = include_str!("builtins/polish-protect.js");
const RESTORE_SCRIPT: &str = include_str!("builtins/polish-restore.js");
const INPUT_SCRIPT: &str = include_str!("builtins/polish-input.js");
const INPUT_PATH: &str = "scripts/polish_input.js";

pub fn default_polish(legacy: &Value) -> Workflow {
    let mut workflow: Workflow = serde_json::from_str(include_str!("builtins/polish.json"))
        .expect("bundled polish definition must parse");
    workflow
        .scripts
        .insert("scripts/polish_protect.js".into(), PROTECT_SCRIPT.into());
    workflow
        .scripts
        .insert("scripts/polish_restore.js".into(), RESTORE_SCRIPT.into());
    workflow.scripts.insert(INPUT_PATH.into(), INPUT_SCRIPT.into());
    apply_legacy_values(&mut workflow.parameters, legacy);
    workflow
}

pub fn upgrade_polish_input(workflow: &Workflow) -> Option<Workflow> {
    if workflow.input()? != (Input::FocusedText, &[Modality::Text]) || workflow.scripts.contains_key(INPUT_PATH) {
        return None;
    }
    let mut draft = workflow.clone();
    let template = default_polish(&Value::Null);
    let (script, _) = template.scripted_input()?;
    let input = draft.nodes.iter_mut().find(|node| matches!(node.kind, NodeKind::Input { .. }))?;
    input.kind = NodeKind::Input { source: InputSource::Scripted(script.clone()), modalities: vec![Modality::Text] };
    draft.version = SCRIPTED_INPUT_VERSION;
    draft.scripts.insert(INPUT_PATH.into(), INPUT_SCRIPT.into());
    draft.validate().ok()?;
    Some(draft)
}

fn apply_legacy_values(parameters: &mut Parameters, legacy: &Value) {
    for (key, parameter) in parameters.iter_mut() {
        if let Some(value) = legacy.get(key).filter(|value| parameter.accepts(value)) {
            parameter.value = Some(if key == "custom_style" {
                json!(value.as_str().unwrap_or_default().trim())
            } else {
                value.clone()
            });
        }
    }
    if parameters["style"].selected().as_str() == Some("custom")
        && parameters["custom_style"].selected().as_str() == Some("")
    {
        parameters
            .get_mut("style")
            .expect("bundled style parameter")
            .value = None;
    }
}

/// Upgrades stock drafts on open. The next Freeze saves a separate revision.
pub fn upgrade_polish_draft(workflow: &Workflow) -> Option<Workflow> {
    if workflow.parameters.contains_key("custom_style")
        || workflow
            .parameters
            .get("style")?
            .choices
            .iter()
            .any(|choice| choice.value == "custom")
    {
        return None;
    }
    let index = workflow.nodes.iter().position(|node| node.id == "polish")?;
    let NodeKind::Llm { instructions, .. } = &workflow.nodes[index].kind else {
        return None;
    };
    let template = default_polish(&Value::Null);
    let updated = template.nodes.iter().find_map(|node| match &node.kind {
        NodeKind::Llm { instructions, .. } => Some(instructions),
        _ => None,
    })?;
    if instructions.as_str() != updated.rsplit_once('\n')?.0 {
        return None;
    }
    let choice = template.parameters["style"]
        .choices
        .iter()
        .find(|choice| choice.value == "custom")?;
    let mut draft = workflow.clone();
    draft
        .parameters
        .get_mut("style")?
        .choices
        .push(choice.clone());
    draft.parameters.insert(
        "custom_style".into(),
        template.parameters["custom_style"].clone(),
    );
    if let NodeKind::Llm { instructions, .. } = &mut draft.nodes[index].kind {
        instructions.clone_from(updated);
    }
    Some(draft)
}

/// Converts historical definitions to ordinary LLM and JavaScript nodes on read.
pub(super) fn upgrade_step(
    workflow: &mut Workflow,
    id: String,
    name: String,
    options: &Value,
    expose: bool,
) {
    let template = default_polish(options);
    let mut instructions = template
        .nodes
        .iter()
        .find_map(|node| match &node.kind {
            NodeKind::Llm { instructions, .. } => Some(instructions.clone()),
            _ => None,
        })
        .expect("bundled polish definition must include an LLM step");
    if expose {
        workflow.parameters = template.parameters;
    } else {
        let mut settings = template.parameter_values();
        if settings.remove("custom_style").is_some() {
            settings.insert("style".into(), template.parameters["style"].default.clone());
        }
        instructions = instructions.replace(
            "Use the workflow parameters.",
            &format!("Use these fixed editing settings {}.", json!(settings)),
        );
    }
    add_protection(workflow, &id);
    workflow.nodes.push(Node {
        id,
        name,
        description: None,
        kind: NodeKind::Llm {
            instructions,
            modalities: vec![Modality::Text],
        },
    });
}

fn add_protection(workflow: &mut Workflow, id: &str) {
    let (protect, restore, protect_script, restore_script) = (0..)
        .find_map(|index| {
            let protect = format!("synumi_polish_protect_{index}");
            let restore = format!("synumi_polish_restore_{index}");
            let protect_script = format!("scripts/{protect}.js");
            let restore_script = format!("scripts/{restore}.js");
            let conflict = [protect.as_str(), restore.as_str()]
                .into_iter()
                .any(|name| {
                    name == id
                        || workflow
                            .routes
                            .iter()
                            .any(|route| route.from == name || route.to == name)
                })
                || [protect_script.as_str(), restore_script.as_str()]
                    .into_iter()
                    .any(|path| {
                        workflow.scripts.contains_key(path)
                            || workflow.script_paths().any(|name| name == path)
                    });
            (!conflict).then_some((protect, restore, protect_script, restore_script))
        })
        .unwrap();
    for route in &mut workflow.routes {
        if route.to == id {
            route.to.clone_from(&protect);
        }
        if route.from == id {
            route.from.clone_from(&restore);
        }
    }
    for wire in workflow
        .wires
        .iter_mut()
        .filter(|wire| wire.field == Field::Text)
    {
        if wire.to == id {
            wire.to.clone_from(&protect);
        }
        if wire.from == id {
            wire.from.clone_from(&restore);
        }
    }
    for (from, to) in [(&protect[..], id), (id, &restore[..])] {
        workflow.routes.push(Route {
            from: from.into(),
            to: to.into(),
            exit: None,
        });
        workflow.wires.push(Wire {
            from: from.into(),
            to: to.into(),
            field: Field::Text,
        });
    }
    workflow
        .scripts
        .insert(protect_script.clone(), PROTECT_SCRIPT.into());
    workflow
        .scripts
        .insert(restore_script.clone(), RESTORE_SCRIPT.into());
    workflow.nodes.push(Node {
        id: protect,
        name: "Protect code and links".into(),
        description: None,
        kind: NodeKind::Program {
            script: protect_script,
        },
    });
    workflow.nodes.push(Node {
        id: restore,
        name: "Restore protected content".into(),
        description: None,
        kind: NodeKind::Program {
            script: restore_script,
        },
    });
}
