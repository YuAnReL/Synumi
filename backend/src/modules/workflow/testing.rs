use super::{definition::valid_text, MAX_TEXT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TestExpectation {
    Text { text: String },
    Rules { rules: Vec<TestRule> },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TestRule {
    TextContains { text: String },
    JsonExists { path: String },
    JsonEquals { path: String, value: Value },
    JsonLength { path: String, count: usize },
    BranchExit { node: String, exit: String },
}

impl TestExpectation {
    pub fn validate(&self) -> Result<(), &'static str> {
        let valid = match self {
            Self::Text { text } => valid_text(text, MAX_TEXT),
            Self::Rules { rules } => {
                !rules.is_empty() && rules.len() <= 32 && rules.iter().all(TestRule::valid)
            }
        };
        valid.then_some(()).ok_or("workflowTestExpectationInvalid")
    }

    pub fn evaluate(&self, output: Option<&str>, report: &Value) -> Value {
        if !report["error"].is_null() {
            return json!({"status":"not_checked","checks":[]});
        }
        let Some(output) = output else {
            return json!({"status":"not_checked","checks":[]});
        };
        let checks = match self {
            Self::Text { text } => vec![check(
                "text_equals",
                None,
                output == text,
                preview(output),
                None,
            )],
            Self::Rules { rules } => {
                let parsed = serde_json::from_str::<Value>(output).ok();
                rules
                    .iter()
                    .map(|rule| rule.evaluate(output, parsed.as_ref(), report))
                    .collect()
            }
        };
        let status = if checks.iter().all(|check| check["passed"] == true) {
            "passed"
        } else {
            "failed"
        };
        json!({"status":status,"checks":checks})
    }
}

impl TestRule {
    fn valid(&self) -> bool {
        match self {
            Self::TextContains { text } => valid_text(text, 8192),
            Self::JsonExists { path } | Self::JsonLength { path, .. } => valid_pointer(path),
            Self::JsonEquals { path, value } => {
                valid_pointer(path) && value.to_string().len() <= 8192
            }
            Self::BranchExit { node, exit } => {
                super::definition::identifier(node) && super::definition::identifier(exit)
            }
        }
    }

    fn evaluate(&self, output: &str, parsed: Option<&Value>, report: &Value) -> Value {
        match self {
            Self::TextContains { text } => check(
                "text_contains",
                None,
                output.contains(text),
                preview(output),
                None,
            ),
            Self::BranchExit { node, exit } => {
                let actual = report["nodes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|step| step["id"] == node.as_str())
                    .and_then(|step| step["exit"].as_str());
                check(
                    "branch_exit",
                    Some(node),
                    actual == Some(exit.as_str()),
                    json!(actual),
                    None,
                )
            }
            Self::JsonExists { path }
            | Self::JsonEquals { path, .. }
            | Self::JsonLength { path, .. } => {
                let actual = parsed.and_then(|value| value.pointer(path));
                let (kind, passed, display) = match self {
                    Self::JsonExists { .. } => {
                        ("json_exists", actual.is_some(), actual.map(bounded_value))
                    }
                    Self::JsonEquals { value, .. } => (
                        "json_equals",
                        actual == Some(value),
                        actual.map(bounded_value),
                    ),
                    Self::JsonLength { count, .. } => {
                        let length = actual.and_then(Value::as_array).map(Vec::len);
                        (
                            "json_length",
                            length == Some(*count),
                            length.map(|size| json!(size)),
                        )
                    }
                    _ => unreachable!(),
                };
                let detail = if parsed.is_none() {
                    Some("invalid_json")
                } else if actual.is_none() {
                    Some("missing_field")
                } else if kind == "json_length" && display.is_none() {
                    Some("not_array")
                } else {
                    None
                };
                check(
                    kind,
                    Some(path),
                    passed,
                    display.unwrap_or_default(),
                    detail,
                )
            }
        }
    }
}

fn valid_pointer(path: &str) -> bool {
    if path.len() > 512 || (!path.is_empty() && !path.starts_with('/')) || path.contains('\0') {
        return false;
    }
    let mut chars = path.chars();
    while let Some(char) = chars.next() {
        if char == '~' && !matches!(chars.next(), Some('0' | '1')) {
            return false;
        }
    }
    true
}

fn preview(text: &str) -> Value {
    let end = text.floor_char_boundary(text.len().min(1024));
    if end == text.len() {
        json!(text)
    } else {
        json!({"excerpt":&text[..end],"truncated":true})
    }
}

fn bounded_value(value: &Value) -> Value {
    let encoded = value.to_string();
    if encoded.len() <= 1024 {
        value.clone()
    } else {
        preview(&encoded)
    }
}

fn check(
    kind: &str,
    target: Option<&str>,
    passed: bool,
    actual: Value,
    detail: Option<&str>,
) -> Value {
    json!({"kind":kind,"target":target,"passed":passed,"actual":actual,"detail":detail})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_known_branch_json_shape_and_null_without_accepting_missing_fields() {
        let rule = TestExpectation::Rules {
            rules: vec![
                TestRule::JsonLength {
                    path: "/tasks".into(),
                    count: 2,
                },
                TestRule::JsonEquals {
                    path: "/tasks/1/date".into(),
                    value: Value::Null,
                },
                TestRule::BranchExit {
                    node: "branch".into(),
                    exit: "items".into(),
                },
            ],
        };
        rule.validate().unwrap();
        let report = json!({"nodes":[{"id":"branch","exit":"items"}]});
        assert_eq!(
            rule.evaluate(Some(r#"{"tasks":[{},{"date":null}]}"#), &report)["status"],
            "passed"
        );
        let result = rule.evaluate(Some(r#"{"tasks":[{},{}]}"#), &report);
        assert_eq!(result["status"], "failed");
        assert_eq!(result["checks"][1]["detail"], "missing_field");
        assert_eq!(
            rule.evaluate(Some("not JSON"), &report)["checks"][0]["detail"],
            "invalid_json"
        );
        assert_eq!(
            rule.evaluate(None, &json!({"error":"workflowProgramFailed"}))["status"],
            "not_checked"
        );
    }
}
