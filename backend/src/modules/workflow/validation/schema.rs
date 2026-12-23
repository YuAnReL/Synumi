//! Failure-only diagnostics. The Serde readers remain the acceptance boundary.
//! Persist only fixed schema names and bounded indices, never arbitrary keys.
use super::{AuthorKind, PatchOperation, ValidationIssue as Issue};
use serde::Deserialize;
use serde_json::Value;
mod node;
pub(super) use node::{definition, methods};

pub(in crate::modules::workflow) const ACTIONS: &[&str] = &[
    "draft",
    "patch",
    "bind_input",
    "question",
    "read_workflow",
    "debug_workflow",
    "set_expectation",
    "finish",
];

type Fields = &'static [(&'static str, &'static str)];
const OPERATIONS: &[(&str, Fields)] = &[
    ("set_name", &[("name", "string")]),
    ("set_node", &[("node", "object")]),
    ("remove_node", &[("id", "string")]),
    ("set_script", &[("path", "string"), ("source", "string")]),
    ("remove_script", &[("path", "string")]),
    ("set_routes", &[("from", "string"), ("routes", "array")]),
    ("set_wires", &[("from", "string"), ("wires", "array")]),
    (
        "set_parameter",
        &[("name", "string"), ("parameter", "object")],
    ),
    ("remove_parameter", &[("name", "string")]),
    ("set_dependencies", &[("dependencies", "object")]),
];

fn wrong(path: &str, expected: &'static str, value: Option<&Value>) -> Issue {
    let hint = if value.is_none() {
        "Supply the missing field at this path."
    } else {
        "Use the expected JSON type at this path."
    };
    Issue::invalid(path, hint).with_type(expected, value)
}

fn choice(path: &str, value: Option<&Value>, allowed: &[&'static str]) -> Issue {
    let mut issue = wrong(path, "string", value);
    issue.allowed = allowed.to_vec();
    if value.is_some_and(Value::is_string) {
        issue.reason = "unsupported_value";
        issue.hint = "Choose a supported value from allowed.";
    }
    issue
}

pub(in crate::modules::workflow) fn action_error(value: Option<&Value>) -> Issue {
    choice("kind", value, ACTIONS)
}

fn extra(v: &Value, path: &str, keys: &[&'static str]) -> Option<Issue> {
    v.as_object()?
        .keys()
        .any(|key| !keys.contains(&key.as_str()))
        .then(|| {
            let mut issue = Issue::invalid(
                path,
                "Remove fields outside the allowed keys of this object.",
            )
            .reason("unexpected_field");
            issue.allowed = keys.to_vec();
            issue
        })
}

fn fields(v: &Value, path: &str, required: Fields) -> Option<Issue> {
    if !v.is_object() {
        return Some(wrong(path, "object", Some(v)));
    }
    for &(key, ty) in required {
        let value = v.get(key);
        let valid = match ty {
            "string" => v[key].is_string(),
            "object" => v[key].is_object(),
            "array" => v[key].is_array(),
            "boolean" => v[key].is_boolean(),
            "unsigned_integer" => v[key].is_u64(),
            _ => unreachable!("unknown diagnostic type"),
        };
        if !valid {
            return Some(wrong(&format!("{path}.{key}"), ty, value));
        }
    }
    None
}

pub(in crate::modules::workflow) fn envelope_error(v: &Value, action: AuthorKind) -> Issue {
    let mut issue = extra(
        v,
        "reply",
        &["kind", "message", "scripts", "definition", "arguments"],
    )
    .or_else(|| {
        v["scripts"]
            .as_array()?
            .iter()
            .enumerate()
            .find_map(|(i, item)| {
                let path = format!("scripts[{i}]");
                fields(item, &path, &[("path", "string"), ("source", "string")])
                    .or_else(|| extra(item, &path, &["path", "source"]))
            })
    })
    .unwrap_or_else(|| Issue::invalid("reply", "Check the action envelope and scripts array."));
    issue.action = Some(action);
    issue
}

fn operation(v: &Value, path: &str) -> Issue {
    if !v.is_object() {
        return wrong(path, "object", Some(v));
    }
    let Some(&(op, spec)) = OPERATIONS.iter().find(|(name, _)| v["op"] == *name) else {
        let names = OPERATIONS.iter().map(|(name, _)| *name).collect::<Vec<_>>();
        return choice(&format!("{path}.op"), v.get("op"), &names);
    };
    let allowed = std::iter::once("op")
        .chain(spec.iter().map(|(k, _)| *k))
        .collect::<Vec<_>>();
    let mut issue = fields(v, path, spec)
        .or_else(|| extra(v, path, &allowed))
        .or_else(|| match op {
            "set_node" => node::node(&v["node"], &format!("{path}.node")),
            "set_routes" => edges(v, path, "routes"),
            "set_wires" => edges(v, path, "wires"),
            "set_parameter" => parameter(&v["parameter"], &format!("{path}.parameter")),
            "set_dependencies" => dependencies(&v["dependencies"], &format!("{path}.dependencies")),
            _ => None,
        })
        .unwrap_or_else(|| {
            Issue::invalid(
                path,
                "Check the operation's nested values. Supply a complete node for set_node.",
            )
        });
    issue.op = Some(op);
    if op == "set_script" && issue.path.ends_with(".source") {
        issue.hint = "Provide the complete script source as a string in this set_script operation.";
    }
    issue
}

pub(super) fn edges(v: &Value, path: &str, key: &str) -> Option<Issue> {
    let wire = key == "wires";
    for (i, edge) in v[key].as_array()?.iter().enumerate() {
        let p = format!("{path}.{key}[{i}]");
        if let Some(issue) = fields(edge, &p, &[("from", "string"), ("to", "string")]) {
            return Some(issue);
        }
        let allowed: &[&str] = if wire {
            if super::Field::deserialize(&edge["field"]).is_err() {
                return Some(choice(
                    &format!("{p}.field"),
                    edge.get("field"),
                    &["text", "audio", "vision", "document", "file"],
                ));
            }
            &["from", "to", "field"]
        } else {
            if !edge["exit"].is_null() && !edge["exit"].is_string() {
                return Some(wrong(&format!("{p}.exit"), "string", edge.get("exit")));
            }
            &["from", "to", "exit"]
        };
        if let Some(issue) = extra(edge, &p, allowed) {
            return Some(issue);
        }
    }
    None
}

fn parameter(v: &Value, path: &str) -> Option<Issue> {
    let kinds = ["boolean", "text", "number", "choice"];
    if !kinds.contains(&v["type"].as_str().unwrap_or_default()) {
        return Some(choice(&format!("{path}.type"), v.get("type"), &kinds));
    }
    if v.get("default").is_none() {
        return Some(wrong(&format!("{path}.default"), "value", None));
    }
    if !v["label"].is_object() && !v["label"].is_string() {
        return Some(wrong(
            &format!("{path}.label"),
            "string_or_object",
            v.get("label"),
        ));
    }
    extra(
        v,
        path,
        &[
            "label",
            "description",
            "type",
            "default",
            "value",
            "choices",
            "multiline",
        ],
    )
}

pub(super) fn dependencies(v: &Value, path: &str) -> Option<Issue> {
    fields(v, path, &[("manifest", "object")])
        .or_else(|| {
            fields(
                &v["manifest"],
                &format!("{path}.manifest"),
                &[("dependencies", "object")],
            )
        })
        .or_else(|| extra(v, path, &["manifest", "lock"]))
}

fn expectation(v: &Value) -> Option<Issue> {
    let path = "arguments.expectation";
    if !v.is_object() {
        return Some(wrong(path, "object", Some(v)));
    }
    match v["kind"].as_str() {
        Some("text") => {
            return fields(v, path, &[("text", "string")])
                .or_else(|| extra(v, path, &["kind", "text"]))
        }
        Some("rules") => {}
        _ => {
            return Some(choice(
                "arguments.expectation.kind",
                v.get("kind"),
                &["text", "rules"],
            ))
        }
    }
    let Some(rules) = v["rules"].as_array() else {
        return Some(wrong(
            "arguments.expectation.rules",
            "array",
            v.get("rules"),
        ));
    };
    for (i, rule) in rules.iter().enumerate() {
        let p = format!("{path}.rules[{i}]");
        if !rule.is_object() {
            return Some(wrong(&p, "object", Some(rule)));
        }
        let spec: Fields = match rule["kind"].as_str() {
            Some("text_contains") => &[("text", "string")],
            Some("json_exists" | "json_equals") => &[("path", "string")],
            Some("json_length") => &[("path", "string"), ("count", "unsigned_integer")],
            Some("branch_exit") => &[("node", "string"), ("exit", "string")],
            _ => {
                return Some(choice(
                    &format!("{p}.kind"),
                    rule.get("kind"),
                    &[
                        "text_contains",
                        "json_exists",
                        "json_equals",
                        "json_length",
                        "branch_exit",
                    ],
                ))
            }
        };
        if let Some(issue) = fields(rule, &p, spec) {
            return Some(issue);
        }
        let mut keys = vec!["kind"];
        keys.extend(spec.iter().map(|(name, _)| *name));
        if rule["kind"] == "json_equals" {
            if rule.get("value").is_none() {
                return Some(wrong(&format!("{p}.value"), "value", None));
            }
            keys.push("value");
        }
        if let Some(issue) = extra(rule, &p, &keys) {
            return Some(issue);
        }
    }
    extra(v, path, &["kind", "rules"])
}

pub(super) fn arguments(v: &Value) -> Issue {
    if !v.is_object() {
        return wrong("arguments", "object", Some(v));
    }
    if let Some(ops) = v.get("operations") {
        let Some(items) = ops.as_array() else {
            return wrong("arguments.operations", "array", Some(ops));
        };
        for (i, item) in items.iter().enumerate() {
            if PatchOperation::deserialize(item).is_err() {
                return operation(item, &format!("arguments.operations[{i}]"));
            }
        }
    }
    for key in [
        "revision",
        "alias",
        "node",
        "script",
        "parameter",
        "report",
        "change_id",
        "sample_text",
        "case_revision",
    ] {
        if !v[key].is_null() && !v[key].is_string() {
            return wrong(&format!("arguments.{key}"), "string", v.get(key));
        }
    }
    for key in ["one_off", "replace_sample", "replace_expectation"] {
        if v.get(key).is_some_and(|x| !x.is_boolean()) {
            return wrong(&format!("arguments.{key}"), "boolean", v.get(key));
        }
    }
    if v.get("offset").is_some_and(|x| !x.is_u64()) {
        return wrong("arguments.offset", "unsigned_integer", v.get("offset"));
    }
    if let Some(c) = v.get("suggested_launch_condition").filter(|c| !c.is_null()) {
        if super::super::LaunchCondition::deserialize(c).is_err() {
            return choice(
                "arguments.suggested_launch_condition",
                Some(c),
                &["open_form", "match_input"],
            );
        }
    }
    if !v["sample_file"].is_null() {
        let s = &v["sample_file"];
        if let Some(issue) = fields(
            s,
            "arguments.sample_file",
            &[("name", "string"), ("text", "string")],
        )
        .or_else(|| extra(s, "arguments.sample_file", &["name", "text"]))
        {
            return issue;
        }
    }
    if !v["expectation"].is_null() {
        if let Some(issue) = expectation(&v["expectation"]) {
            return issue;
        }
    }
    if let Some(n) = v.get("requirements") {
        let Some(items) = n.as_array() else {
            return wrong("arguments.requirements", "array", Some(n));
        };
        for (i, item) in items.iter().enumerate() {
            let path = format!("arguments.requirements[{i}]");
            if let Some(issue) = fields(
                item,
                &path,
                &[
                    ("id", "string"),
                    ("kind", "string"),
                    ("text", "string"),
                    ("turn", "unsigned_integer"),
                ],
            )
            .or_else(|| extra(item, &path, &["id", "kind", "text", "turn"]))
            {
                return issue;
            }
            let kinds = ["goal", "constraint", "question", "remove"];
            if !kinds.contains(&item["kind"].as_str().unwrap_or_default()) {
                return choice(&format!("{path}.kind"), item.get("kind"), &kinds);
            }
        }
    }
    extra(
        v,
        "arguments",
        &[
            "suggested_launch_condition",
            "alias",
            "node",
            "script",
            "parameter",
            "report",
            "change_id",
            "offset",
            "revision",
            "operations",
            "sample_text",
            "sample_file",
            "one_off",
            "replace_sample",
            "case_revision",
            "expectation",
            "replace_expectation",
            "requirements",
        ],
    )
    .unwrap_or_else(|| {
        Issue::invalid(
            "arguments",
            "Check action parameter types and required fields.",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_patch_shapes_follow_typed_acceptance_and_never_echo_unknown_keys() {
        let cases = [
            json!({"op":"set_name","name":"n"}),
            json!({"op":"set_node","node":{"id":"out","name":"show","type":"output","action":"show"}}),
            json!({"op":"remove_node","id":"n"}),
            json!({"op":"set_script","path":"p","source":"code"}),
            json!({"op":"remove_script","path":"p"}),
            json!({"op":"set_routes","from":"a","routes":[]}),
            json!({"op":"set_wires","from":"a","wires":[]}),
            json!({"op":"set_parameter","name":"p","parameter":{"type":"number","default":1,"label":"p"}}),
            json!({"op":"remove_parameter","name":"p"}),
            json!({"op":"set_dependencies","dependencies":{"manifest":{"dependencies":{}}}}),
        ];
        assert_eq!(cases.len(), OPERATIONS.len());
        for (valid, &(op, spec)) in cases.iter().zip(OPERATIONS) {
            assert_eq!(valid["op"], op);
            assert!(PatchOperation::deserialize(valid).is_ok());
            let check = |bad: &Value| {
                assert!(PatchOperation::deserialize(bad).is_err());
                let issue = json!(arguments(&json!({"operations":[valid,bad]})));
                assert_eq!(issue["op"], op);
                assert!(!issue.to_string().contains("PRIVATE"));
                issue
            };
            let mut extra = valid.clone();
            extra["PRIVATE"] = json!(true);
            assert_eq!(check(&extra)["reason"], "unexpected_field");
            for &(key, expected) in spec {
                let mut bad = valid.clone();
                bad[key] = json!(false);
                let issue = check(&bad);
                assert_eq!(issue["expected"], expected);
                assert_eq!(issue["actual"], "boolean");
                assert_eq!(issue["path"], format!("arguments.operations[1].{key}"));
                bad.as_object_mut().unwrap().remove(key);
                if key == "dependencies" {
                    assert!(PatchOperation::deserialize(&bad).is_ok());
                } else {
                    assert_eq!(check(&bad)["reason"], "missing_field");
                }
            }
        }
    }

    #[test]
    fn nested_fields_use_safe_paths_and_native_defaults() {
        for (v, p) in [
            (
                json!({"expectation":{"kind":"rules","rules":[{"kind":"json_length","path":"/PRIVATE","count":"2"}]}}),
                "expectation.rules[0].count",
            ),
            (
                json!({"sample_file":{"name":"PRIVATE"}}),
                "sample_file.text",
            ),
            (
                json!({"operations":[{"op":"set_wires","from":"x","wires":[{"from":"x","to":"a","field":"PRIVATE"}]}]}),
                "operations[0].wires[0].field",
            ),
            (json!({"revision":false}), "revision"),
            (
                json!({"requirements":[{"turn":2,"id":"PRIVATE","text":"x","kind":"bad"}]}),
                "requirements[0].kind",
            ),
        ] {
            assert!(super::super::super::AuthorArguments::deserialize(&v).is_err());
            let issue = json!(arguments(&v));
            assert_eq!(issue["path"], format!("arguments.{p}"));
            assert!(!issue.to_string().contains("PRIVATE"));
        }
    }
}
