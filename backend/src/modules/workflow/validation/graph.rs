use super::{schema, NodeKind, PatchOperation, ValidationIssue, Workflow};
use crate::modules::workflow::{identifier, InputSource};

// Sources are keyed by identity, not final graph index. Multiple writes to the
// same target are ambiguous. This temporary list never enters a diagnostic.
pub(in crate::modules::workflow) struct PatchOrigins(Vec<(usize, &'static str, String)>);

impl PatchOrigins {
    pub(in crate::modules::workflow) fn new(ops: &[PatchOperation]) -> Self {
        Self(
            ops.iter()
                .enumerate()
                .filter_map(|(i, op)| {
                    let (field, key) = match op {
                        PatchOperation::SetNode { node } => ("node", &node.id),
                        PatchOperation::RemoveNode { id } => ("removed", id),
                        PatchOperation::SetRoutes { from, .. } => ("routes", from),
                        PatchOperation::SetWires { from, .. } => ("wires", from),
                        PatchOperation::SetScript { path, .. }
                        | PatchOperation::RemoveScript { path } => ("script", path),
                        _ => return None,
                    };
                    Some((i, field, key.clone()))
                })
                .collect(),
        )
    }

    fn unique(&self, field: &str, key: &str) -> Option<String> {
        let mut matches = self
            .0
            .iter()
            .filter(|(_, kind, id)| id == key && (*kind == field || *kind == "removed"));
        let (index, kind, _) = matches.next()?;
        if *kind != field || matches.next().is_some() {
            return None;
        }
        let suffix = if field == "script" {
            String::new()
        } else {
            format!(".{field}")
        };
        Some(format!("arguments.operations[{index}]{suffix}"))
    }
}

fn index(path: &str, prefix: &str) -> Option<usize> {
    path.strip_prefix(prefix)?.split_once(']')?.0.parse().ok()
}

fn script(kind: &NodeKind) -> Option<&str> {
    match kind {
        NodeKind::Program { script } => Some(script),
        NodeKind::Input {
            source: InputSource::Scripted(input),
            ..
        } => Some(&input.script),
        NodeKind::Input {
            source: InputSource::Interactive(input),
            ..
        } => input.script.as_deref(),
        _ => None,
    }
}

impl ValidationIssue {
    pub(in crate::modules::workflow) fn locate_origin(
        mut self,
        graph: &Workflow,
        origins: Option<&PatchOrigins>,
    ) -> Self {
        if let Some(ops) = origins {
            if let Some(node) =
                index(&self.path, "definition.nodes[").and_then(|i| graph.nodes.get(i))
            {
                if self.reason == "missing_script" {
                    self.origin_path = script(&node.kind).and_then(|p| ops.unique("script", p));
                } else if self.reason != "missing_wire" && self.related_paths.is_empty() {
                    self.origin_path = ops.unique("node", &node.id);
                }
            } else if let Some(route) =
                index(&self.path, "definition.routes[").and_then(|i| graph.routes.get(i))
            {
                self.origin_path = ops.unique("routes", &route.from);
            } else if let Some(wire) =
                index(&self.path, "definition.wires[").and_then(|i| graph.wires.get(i))
            {
                self.origin_path = ops.unique("wires", &wire.from);
            }
        } else if self.path.starts_with("definition.") {
            self.origin_path = Some(self.path.clone());
        }
        self
    }

    pub(super) fn locate_conflict(&mut self, graph: &Workflow) {
        if self.code == "workflowInvalidScript" && self.path == "scripts" {
            for (i, node) in graph.nodes.iter().enumerate() {
                let Some(path) = script(&node.kind) else {
                    continue;
                };
                if !graph.scripts.contains_key(path) {
                    self.path = format!("definition.nodes[{i}].script");
                    self.reason = "missing_script";
                    self.hint = "Provide a source for the script referenced by this node.";
                    return;
                }
                if let Some(j) = graph.nodes[..i].iter().position(|n| {
                    script(&n.kind).is_some_and(|p| p != path && p.eq_ignore_ascii_case(path))
                }) {
                    self.path = format!("definition.nodes[{i}].script");
                    self.related_paths
                        .push(format!("definition.nodes[{j}].script"));
                    self.reason = "script_path_conflict";
                    return;
                }
            }
        }
        if let Some(i) = index(&self.path, "definition.wires[") {
            let Some(w) = graph.wires.get(i) else { return };
            if let Some(j) = graph.wires[..i]
                .iter()
                .position(|p| p.from == w.from && p.to == w.to && p.field == w.field)
            {
                self.reason = "duplicate_wire";
                self.related_paths.push(format!("definition.wires[{j}]"));
            } else if !graph.nodes.iter().any(|n| n.id == w.from)
                || !graph.nodes.iter().any(|n| n.id == w.to)
            {
                self.reason = "invalid_reference";
            }
            return;
        }
        if let Some(i) = index(&self.path, "definition.routes[") {
            let Some(r) = graph.routes.get(i) else { return };
            if !graph.nodes.iter().any(|n| n.id == r.from)
                || !graph.nodes.iter().any(|n| n.id == r.to)
            {
                self.reason = "invalid_reference";
            }
            return;
        }
        let Some(i) = index(&self.path, "definition.nodes[") else {
            return;
        };
        let Some(node) = graph.nodes.get(i) else {
            return;
        };
        if self.path.ends_with(".id") && identifier(&node.id) {
            if let Some(j) = graph.nodes[..i].iter().position(|n| n.id == node.id) {
                self.reason = "duplicate_id";
                self.related_paths.push(format!("definition.nodes[{j}].id"));
            }
        }
        if self.path.ends_with(".script") {
            if let Some(source) = script(&node.kind) {
                if let Some(j)=graph.nodes.iter().position(|n|matches!(&n.kind,NodeKind::Program{script} if script.eq_ignore_ascii_case(source))) {
                    if i!=j {
                        self.reason="script_path_conflict";
                        self.related_paths.push(format!("definition.nodes[{j}].script"));
                    }
                }
            }
        }
        if self.reason == "missing_wire" {
            self.related_paths = graph
                .wires
                .iter()
                .enumerate()
                .filter(|(_, w)| w.to == node.id)
                .take(8)
                .map(|(j, _)| format!("definition.wires[{j}]"))
                .collect();
        }
        match (&node.kind, self.code) {
            (
                NodeKind::Input {
                    source: InputSource::Interactive(form),
                    ..
                },
                "workflowInputFormInvalid",
            ) => {
                for (j, f) in form.fields.iter().enumerate() {
                    let p = format!("definition.nodes[{i}].fields[{j}]");
                    if !f.label.valid() || f.hint.as_ref().is_some_and(|v| !v.valid()) {
                        self.path =
                            format!("{p}.{}", if !f.label.valid() { "label" } else { "hint" });
                        self.hint =
                            "Provide nonempty text or a locale map with an English fallback.";
                        return;
                    }
                    if let Some(k) = form.fields[..j]
                        .iter()
                        .position(|prior| prior.modality.field() == f.modality.field())
                    {
                        self.path = format!("{p}.modality");
                        self.reason = "conflicting_fields";
                        self.related_paths
                            .push(format!("definition.nodes[{i}].fields[{k}].modality"));
                        return;
                    }
                    let allowed = &f.modality.form().methods;
                    if f.methods.is_empty() {
                        self.path = format!("{p}.methods");
                        self.reason = "empty_methods";
                        self.allowed = schema::methods(f.modality);
                        return;
                    }
                    for (k, m) in f.methods.iter().enumerate() {
                        if !allowed.contains(m) || f.methods[..k].contains(m) {
                            self.path = format!("{p}.methods[{k}]");
                            self.allowed = schema::methods(f.modality);
                            self.reason = if allowed.contains(m) {
                                "duplicate_method"
                            } else {
                                "unsupported_value"
                            };
                            self.expected = Some("string");
                            self.actual = Some("string");
                            return;
                        }
                    }
                }
            }
            (NodeKind::Branch { cases, default }, "workflowInvalidBranch") => {
                if !identifier(default) {
                    self.path = format!("definition.nodes[{i}].default");
                    return;
                }
                for (j, c) in cases.iter().enumerate() {
                    let prior = cases[..j].iter().position(|v| v.exit == c.exit);
                    if c.exit == *default || prior.is_some() {
                        self.path = format!("definition.nodes[{i}].cases[{j}].exit");
                        self.reason = "duplicate_exit";
                        self.related_paths.push(match prior {
                            Some(k) => format!("definition.nodes[{i}].cases[{k}].exit"),
                            None => format!("definition.nodes[{i}].default"),
                        });
                        return;
                    }
                    if !identifier(&c.exit) {
                        self.path = format!("definition.nodes[{i}].cases[{j}].exit");
                        return;
                    }
                }
            }
            (NodeKind::Llm { instructions, .. }, "workflowInvalidInstructions") => {
                self.path
                    .push_str(if super::super::valid_text(instructions, 8192) {
                        ".modalities"
                    } else {
                        ".instructions"
                    });
            }
            _ => {}
        }
    }
}
