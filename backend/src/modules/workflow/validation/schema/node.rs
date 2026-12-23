use super::{choice, dependencies, edges, extra, fields, wrong, Issue};
use crate::modules::workflow::{Case, FormMethod, Input, Modality, Node, Parameters};
use serde::Deserialize;
use serde_json::Value;

pub(in crate::modules::workflow::validation) fn methods(mode: Modality) -> Vec<&'static str> {
    mode.form()
        .methods
        .iter()
        .map(|m| match m {
            FormMethod::File => "file",
            FormMethod::Paste => "paste",
            FormMethod::Screenshot => "screenshot",
            FormMethod::Typing => "typing",
            FormMethod::Microphone => "microphone",
        })
        .collect()
}

const MODES: &[&str] = &["text", "audio", "image", "video", "document", "file"];

fn modes(v: &Value, path: &str, key: &str) -> Option<Issue> {
    let Some(items) = v[key].as_array() else {
        return Some(wrong(&format!("{path}.{key}"), "array", v.get(key)));
    };
    items.iter().enumerate().find_map(|(i, m)| {
        Modality::deserialize(m)
            .err()
            .map(|_| choice(&format!("{path}.{key}[{i}]"), Some(m), MODES))
    })
}

fn form(v: &Value, path: &str) -> Option<Issue> {
    if v["mode"] != "interactive" {
        return Some(choice(
            &format!("{path}.mode"),
            v.get("mode"),
            &["interactive"],
        ));
    }
    let Some(list) = v["fields"].as_array() else {
        return Some(wrong(&format!("{path}.fields"), "array", v.get("fields")));
    };
    for (i, f) in list.iter().enumerate() {
        let p = format!("{path}.fields[{i}]");
        if !f.is_object() {
            return Some(wrong(&p, "object", Some(f)));
        }
        let Ok(mode) = Modality::deserialize(&f["modality"]) else {
            return Some(choice(&format!("{p}.modality"), f.get("modality"), MODES));
        };
        if !f["label"].is_object() && !f["label"].is_string() {
            return Some(wrong(
                &format!("{p}.label"),
                "string_or_object",
                f.get("label"),
            ));
        }
        if let Some(issue) = fields(f, &p, &[("required", "boolean")])
            .or_else(|| extra(f, &p, &["label", "hint", "required", "methods", "modality"]))
        {
            return Some(issue);
        }
        if let Some(m) = f.get("methods") {
            let Some(items) = m.as_array() else {
                return Some(wrong(&format!("{p}.methods"), "array", Some(m)));
            };
            for (j, method) in items.iter().enumerate() {
                if FormMethod::deserialize(method).is_err() {
                    return Some(choice(
                        &format!("{p}.methods[{j}]"),
                        Some(method),
                        &methods(mode),
                    ));
                }
            }
        }
    }
    None
}

fn input(v: &Value, path: &str) -> Option<Issue> {
    let form_fields = v.get("fields").is_some() || v.get("mode").is_some();
    let scripted = v.get("sources").is_some() || v.get("requires").is_some();
    let fixed = v.get("source").is_some();
    // A custom script is also legal on an interactive form. Resolve only
    // unambiguous shapes, without inferring an input source from its script.
    if [form_fields, scripted, fixed]
        .into_iter()
        .filter(|x| *x)
        .count()
        != 1
    {
        return None;
    }
    if !v["script"].is_null() && !v["script"].is_string() {
        return Some(wrong(&format!("{path}.script"), "string", v.get("script")));
    }
    if form_fields {
        return form(v, path);
    }
    if fixed {
        return Input::deserialize(&v["source"]).err().map(|_| {
            choice(
                &format!("{path}.source"),
                v.get("source"),
                &[
                    "focused_text",
                    "selected_text",
                    "clipboard",
                    "microphone",
                    "file",
                ],
            )
        });
    }
    fields(v, path, &[("script", "string"), ("sources", "object")])
        .or_else(|| modes(v, path, "requires"))
        .or_else(|| {
            v["sources"]
                .as_object()?
                .values()
                .any(|entry| Input::deserialize(entry).is_err())
                .then(|| {
                    Issue::invalid(
                        format!("{path}.sources"),
                        "Use a supported entry kind for each source alias.",
                    )
                })
        })
}

pub(super) fn node(v: &Value, path: &str) -> Option<Issue> {
    if let Some(issue) = fields(v, path, &[("id", "string"), ("name", "string")]) {
        return Some(issue);
    }
    match v["type"].as_str() {
        Some("input") => modes(v, path, "modalities").or_else(|| input(v, path)),
        Some("llm") => {
            fields(v, path, &[("instructions", "string")]).or_else(|| modes(v, path, "modalities"))
        }
        Some("program") => fields(v, path, &[("script", "string")]),
        Some("output") => {
            let actions = ["show", "copy", "write_back", "review"];
            (!actions.contains(&v["action"].as_str().unwrap_or_default()))
                .then(|| choice(&format!("{path}.action"), v.get("action"), &actions))
        }
        Some("branch") => {
            fields(v, path, &[("default", "string"), ("cases", "array")]).or_else(|| {
                v["cases"]
                    .as_array()?
                    .iter()
                    .enumerate()
                    .find_map(|(i, case)| {
                        let p = format!("{path}.cases[{i}]");
                        fields(case, &p, &[("exit", "string"), ("when", "object")])
                            .or_else(|| extra(case, &p, &["exit", "when"]))
                            .or_else(|| {
                                Case::deserialize(case).err().map(|_| {
                                    Issue::invalid(
                                        format!("{p}.when"),
                                        "Check the condition op and operands.",
                                    )
                                })
                            })
                    })
            })
        }
        _ => Some(choice(
            &format!("{path}.type"),
            v.get("type"),
            &["input", "llm", "program", "branch", "output"],
        )),
    }
}

pub(in crate::modules::workflow::validation) fn definition(v: &Value) -> Option<Issue> {
    // Do not reinterpret a failed legacy decoder as a modern graph.
    if v.get("nodes").is_none() && v.get("input").is_some() {
        return None;
    }
    if let Some(issue) = fields(
        v,
        "definition",
        &[("nodes", "array"), ("routes", "array"), ("wires", "array")],
    ) {
        return Some(issue);
    }
    for (i, n) in v["nodes"].as_array()?.iter().enumerate() {
        if n["type"] == "text_editing" {
            continue;
        }
        if Node::deserialize(n).is_err() {
            let path = format!("definition.nodes[{i}]");
            return node(n, &path).or_else(|| {
                Some(Issue::invalid(
                    path,
                    "Check the node type, fields and Input variant for this version.",
                ))
            });
        }
    }
    if let Some(issue) =
        edges(v, "definition", "routes").or_else(|| edges(v, "definition", "wires"))
    {
        return Some(issue);
    }
    if v.get("parameters")
        .is_some_and(|p| Parameters::deserialize(p).is_err())
    {
        return Some(Issue::invalid(
            "definition.parameters",
            "Check parameter types, labels, defaults and choices.",
        ));
    }
    if !v["dependencies"].is_null() {
        if let Some(issue) = dependencies(&v["dependencies"], "definition.dependencies") {
            return Some(issue);
        }
    }
    extra(
        v,
        "definition",
        &[
            "version",
            "name",
            "nodes",
            "routes",
            "wires",
            "scripts",
            "parameters",
            "dependencies",
        ],
    )
}
