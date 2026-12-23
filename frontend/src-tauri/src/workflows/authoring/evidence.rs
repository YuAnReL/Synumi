//! Projection for the workflow author. Local viewer details, scripts' exception
//! messages, trace bodies, file names and arbitrary JSON keys stay on device.
use super::clipped;
use serde_json::{json, Value};
use std::path::Path;
use synumi_refinement::modules::workflow;

fn identifier(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| {
        (1..=64).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    })
}

fn one_of<'a>(value: &'a Value, allowed: &[&str]) -> Option<&'a str> {
    value.as_str().filter(|s| allowed.contains(s))
}

fn code(value: &Value) -> Option<&str> {
    if value.is_null() {
        return None;
    }
    Some(
        one_of(
            value,
            &[
                "workflowProgramFailed",
                "workflowInvalidScript",
                "workflowResultImagesInvalid",
                "workflowModelFailed",
                "workflowModelContextLimit",
                "workflowModelOutputLimit",
                "workflowModelUnexpectedTool",
                "workflowModelIncomplete",
                "workflowModelRequired",
                "workflowModelModality",
                "workflowMissingField",
                "workflowAmbiguousField",
                "workflowInputRequired",
                "workflowSampleRequired",
                "workflowInputNoMatch",
                "workflowInputBindings",
                "workflowInvalidRoute",
                "workflowDocumentTooLarge",
                "workflowDocumentInvalid",
                "workflowInvalidMedia",
                "workflowDependenciesNotPrepared",
                "workflowOutputTextRequired",
                "workflowCopyFailed",
                "workflowFileReselect",
            ],
        )
        .unwrap_or("unknown"),
    )
}

fn nodes(record: &Value) -> &[Value] {
    let nodes = record["report"]["nodes"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    &nodes[..nodes.len().min(workflow::MAX_NODES)]
}

fn status(node: &Value) -> Option<&str> {
    one_of(&node["status"], &["ok", "failed", "skipped"])
}

fn model_request(node: &Value) -> Option<Value> {
    let request = &node["model_request"];
    request.is_object().then(|| {
        json!({
            "node":identifier(&node["id"]), "stage":"node",
            "reason":one_of(&request["reason"], &["completed","context_limit","output_limit",
                "unexpected_tool","incomplete","timeout","invalid_output","request_failed"]),
            "configured_max_output_tokens":request["configured_max_output_tokens"].as_u64(),
            "max_output_tokens":request["max_output_tokens"].as_u64(),
            "input_tokens":request["input_tokens"].as_u64(),
            "output_tokens":request["output_tokens"].as_u64()
        })
    })
}

fn check_summary(record: &Value) -> Value {
    let evaluation = &record["test_evaluation"];
    if evaluation.is_null() {
        return Value::Null;
    }
    let checks = evaluation["result"]["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .take(32)
        .enumerate()
        .map(|(index, check)| {
            let mut view = json!({
                "rule_index":index,
                "kind":one_of(&check["kind"], &["text_equals","text_contains","branch_exit",
                    "json_exists","json_equals","json_length"]),
                "passed":check["passed"].as_bool(),
                "detail":one_of(&check["detail"], &["missing_field","invalid_json","not_array"])
            });
            let rule = &evaluation["expectation"]["rules"][index];
            // Counts are safe to compare without exposing rule text, JSON pointers or values.
            if check["kind"] == "json_length" && rule["kind"] == "json_length" {
                view["expected_count"] = json!(rule["count"].as_u64());
                view["actual_count"] = json!(check["actual"].as_u64());
            }
            if check["passed"] == false && view["detail"].is_null() {
                view["detail"] = json!(match view["kind"].as_str() {
                    Some("branch_exit") if check["actual"].is_null() => "exit_not_observed",
                    Some("branch_exit") => "exit_mismatch",
                    Some("json_length") => "count_mismatch",
                    Some("json_equals" | "text_equals") => "value_mismatch",
                    Some("text_contains") => "missing_text",
                    _ => "check_failed",
                });
            }
            view
        })
        .collect::<Vec<_>>();
    json!({
        "case_revision":identifier(&evaluation["case_revision"]),
        "source":one_of(&evaluation["source"], &["user","agent","history"]),
        "result":{"status":one_of(&evaluation["result"]["status"], &["not_checked","passed","failed"]),
            "checks":checks}
    })
}

fn acquisition(value: &Value) -> Value {
    if value.is_null() {
        return Value::Null;
    }
    let missing = value["missingModalities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| one_of(m, &["text", "image", "audio", "video", "document", "file"]))
        .take(6)
        .collect::<Vec<_>>();
    json!({
        "status":one_of(&value["status"], &["ready","no_match","error"]),
        "code":one_of(&value["code"], &["file_budget_exceeded","binding_missing","permission_denied",
            "read_failed","invalid_read","invalid_result","script_failed","timeout"]),
        "missingModalities":missing,
        "failedCheckCount":value["failedChecks"].as_array().map(Vec::len)
    })
}

pub(super) fn report_summary(record: &Value) -> Value {
    let steps = nodes(record);
    let path = steps
        .iter()
        .filter(|step| matches!(status(step), Some("ok" | "failed")))
        .map(|step| {
            json!([
                identifier(&step["id"]),
                status(step),
                identifier(&step["exit"]),
                code(&step["error"])
            ])
        })
        .collect::<Vec<_>>();
    let skipped = steps
        .iter()
        .filter(|step| status(step) == Some("skipped"))
        .filter_map(|step| identifier(&step["id"]))
        .collect::<Vec<_>>();
    let check = check_summary(record);
    let evaluation_status = check["result"]["status"].as_str().unwrap_or_else(|| {
        if record["test_case"].is_null() {
            "unknown"
        } else if record["test_case"]["expectation"].is_null() {
            "not_set"
        } else {
            "not_checked"
        }
    });
    let requests = steps.iter().filter_map(model_request).collect::<Vec<_>>();
    let mut result = json!({
        "id":identifier(&record["id"]), "revision":identifier(&record["revision"]),
        "sample_id":identifier(&record["sample_id"]),
        "sample_source":one_of(&record["sample_source"], &["provided","generated"]),
        "trace_available":record["trace_available"].as_bool(),
        "path":path, "coverage":{"executed":path.len(),"skipped":skipped},
        "delivery":one_of(&record["report"]["delivery"], &["displayed","executed","preview","failed","copied","review"]),
        "error":code(&record["report"]["error"]),
        "expectation_matched":record["expectation_matched"].as_bool(),
        "test_case":identifier(&record["test_case"]["revision"]),
        "check_status":evaluation_status, "test_evaluation":check,
        "launch_condition":one_of(&record["launch_condition"], &["open_form","match_input"])
    });
    // Formal runs can legitimately deliver a copy or review result, which is
    // outside the authoring preview's completion contract.
    if record["status"].is_null() {
        result["verification_scope"] = json!(super::verification_scope(record));
    }
    if !requests.is_empty() {
        result["model_requests"] = json!(requests);
    }
    if let Some(input) = record.get("input_acquisition") {
        result["input_acquisition"] = json!({
            "sample":acquisition(&input["sample"]), "empty":acquisition(&input["empty"])
        });
    }
    // A bounded final preview is intentionally visible for judging the result.
    // Failed runs and explicit reads never expose partial or intermediate text.
    if let Some(text) = record["result"]
        .as_str()
        .filter(|_| record["report"]["error"].is_null())
    {
        let excerpt = clipped(text, 512);
        result["result"] = json!(excerpt);
        result["result_truncated"] = json!(excerpt.len() < text.len());
    }
    result
}

// Allow only fixed schema vocabulary. JSON object keys themselves can contain
// user text, paths or secrets. Never echo an arbitrary identifier-shaped key.
const PUBLIC_KEYS: &[&str] = &[
    "data",
    "items",
    "rows",
    "columns",
    "results",
    "summary",
    "conclusion",
    "todos",
    "tasks",
    "products",
    "count",
    "total",
    "title",
    "text",
    "name",
    "value",
    "date",
    "owner",
    "task",
    "due",
    "quantity",
    "price",
    "amount",
    "result",
    "分析结果",
    "数据",
    "结论",
    "待办",
    "结果",
    "明细",
    "总计",
];

fn text_shape(text: &str) -> Value {
    let plain = || json!({"format":"text"});
    if text.len() > 8192 || !text.trim_start().starts_with(['{', '[']) {
        return plain();
    }
    // Refuse deeply nested data before parsing, ignoring braces in strings.
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    for byte in text.bytes() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'[' | b'{' if !quoted => {
                depth += 1;
                if depth > 8 {
                    return plain();
                }
            }
            b']' | b'}' if !quoted => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => {
            let keys = map
                .keys()
                .filter(|k| PUBLIC_KEYS.contains(&k.as_str()))
                .collect::<Vec<_>>();
            let lengths = keys
                .iter()
                .filter_map(|key| Some(((*key).clone(), json!(map[*key].as_array()?.len()))))
                .collect::<serde_json::Map<_, _>>();
            json!({"format":"json_object","keys":keys,"field_count":map.len(),"array_lengths":lengths})
        }
        Ok(Value::Array(entries)) => json!({"format":"json_array","count":entries.len()}),
        _ => plain(),
    }
}

fn shape(value: &Value) -> Value {
    let mut result = json!({});
    if let Some(text) = value["text"].as_str() {
        result["text"] = text_shape(text);
    }
    for field in ["audio", "vision", "document", "file"] {
        if !value[field].is_null() {
            result[field] = json!({"present":true});
        }
    }
    result
}

fn projected_node(record: &Value, node: &Value) -> Value {
    let mut out = model_request(node).unwrap_or_else(|| json!({"node":identifier(&node["id"])}));
    out["status"] = json!(status(node));
    out["code"] = json!(code(&node["error"]));
    for field in ["input", "output"] {
        if node[field].is_object() {
            out[field] = shape(&node[field]);
        }
    }
    let inputs = node["upstream"]
        .as_array()
        .into_iter()
        .flatten()
        .take(5)
        .filter_map(|link| {
            let id = identifier(link.get(0)?)?;
            let field = one_of(
                link.get(1)?,
                &["text", "vision", "audio", "document", "file"],
            )?;
            let source = nodes(record).iter().find(|source| source["id"] == id)?;
            Some(json!({"node":id,"field":field,"status":status(source)}))
        })
        .collect::<Vec<_>>();
    if !inputs.is_empty() {
        if inputs.iter().all(|step| step["status"] == "ok") {
            out["upstream_status"] = json!("ok");
        }
        out["upstream"] = json!(inputs);
    }
    // Only the recorded execution can identify this file and loading mode.
    // A later draft may use a different file under the same node ID.
    if let Some(path) = node["script"]
        .as_str()
        .filter(|path| workflow::script_path(path))
    {
        out["script"] = json!(path);
    }
    if let Some(runtime) = one_of(&node["runtime"], &["standalone", "module"]) {
        out["runtime"] = json!(runtime);
    }
    if let Some(stage) = one_of(&node["program_stage"], &["load", "call", "return"]) {
        // The current runtime reports the phase, not a trusted source line.
        // Never reconstruct a position from a script-controlled exception.
        out["line"] = Value::Null;
        out["stage"] = json!(stage);
        let fault = one_of(
            &node["program_fault"],
            &[
                "unsupported_export",
                "invalid_return",
                "result_images",
                "exception",
            ],
        );
        out["type"] = json!(fault);
        out["detail"] = json!(match (stage, fault) {
            ("load", Some("unsupported_export")) => "unsupported keyword: export",
            ("return", Some("invalid_return")) =>
                "run must return a dictionary of supported fields",
            ("return", Some("result_images")) =>
                "PNG files require text and a direct final show output",
            _ => "JavaScript exception",
        });
        out["output_fields"] = json!(["text", "audio", "vision"]);
        out["output_types"] =
            json!({"text":"string","audio":{"path":"string"},"vision":{"path":"string"}});
    }
    out
}

pub(super) fn failure_evidence(record: &Value) -> Option<Value> {
    let mut out = if let Some(step) = nodes(record)
        .iter()
        .find(|step| status(step) == Some("failed"))
    {
        projected_node(record, step)
    } else if let Some(error) = code(&record["report"]["error"]) {
        json!({"stage":"execution","code":error})
    } else if record["expectation_matched"] == false {
        json!({"stage":"evaluation","code":"expectation_mismatch","evaluation":check_summary(record)})
    } else {
        match super::verification_scope(record) {
            reason @ ("skipped_nodes" | "simulated_action" | "expectation_not_checked" |
                "delivery_unverified") if record["status"].is_null() => {
                json!({"stage":"verification","reason":reason,
                    "skipped":nodes(record).iter().filter(|n| status(n)==Some("skipped"))
                        .filter_map(|n|identifier(&n["id"])).collect::<Vec<_>>()})
            }
            _ => return None,
        }
    };
    if out["stage"].is_null() {
        out["stage"] = json!("node");
    }
    if let Some(sample) = record["input_acquisition"].get("sample") {
        if sample["status"] == "no_match" || sample["status"] == "error" {
            out["sample_acquisition"] = acquisition(sample);
        }
    }
    out["source"] = json!(if record["status"].is_string() {
        "run"
    } else {
        "trial"
    });
    out["revision"] = json!(identifier(&record["revision"]));
    out["report"] = json!(identifier(&record["id"]));
    out["sample_revision"] = json!(identifier(&record["test_case"]["revision"]));
    out["trace_available"] = json!(record["trace_available"].as_bool());
    Some(out)
}

/// Called after the authoring session has authorized the report. Trace data
/// never overrides redacted fields or provides a path to recover local text.
pub(super) fn read_report_evidence(directory: &Path, record: &Value, node: Option<&str>) -> Value {
    let Some(id) = node else {
        let mut summary = report_summary(record);
        summary.as_object_mut().unwrap().remove("result");
        summary["available"] = json!(true);
        summary["failure_evidence"] = json!(failure_evidence(record));
        summary["nodes"] = Value::Array(
            nodes(record)
                .iter()
                .map(|n| projected_node(record, n))
                .collect(),
        );
        return summary;
    };
    let Some(step) = nodes(record)
        .iter()
        .find(|step| identifier(&step["id"]) == Some(id))
    else {
        return json!({"available":false,"reason":"node_unavailable"});
    };
    let mut out = projected_node(record, step);
    out["report"] = json!(identifier(&record["id"]));
    out["revision"] = json!(identifier(&record["revision"]));
    let reason = if status(step) == Some("skipped") {
        Some("not_executed")
    } else if nodes(record).iter().any(|n| {
        ["input", "output"]
            .iter()
            .any(|&field| !n[field]["file"].is_null() || !n[field]["document"].is_null())
    }) {
        Some("file_reselect_required")
    } else if record["trace_available"] == false {
        Some("trace_unavailable")
    } else {
        match workflow::trace_node(&directory.join("trace"), id) {
            Ok(_) => None,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                Some("permission_denied")
            }
            Err(_) => Some("trace_unavailable"),
        }
    };
    out["available"] = json!(reason.is_none());
    if let Some(reason) = reason {
        if out.get("reason").is_some() {
            out["availability_reason"] = json!(reason);
        } else {
            out["reason"] = json!(reason);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed_record() -> Value {
        let untrusted = json!({
            "conclusion":"PRIVATE meeting", "todos":[{"owner":"PRIVATE"}],
            "PRIVATE_KEY":"PRIVATE"
        })
        .to_string();
        json!({
            "id":"t2", "revision":"r4", "test_case":{"revision":"s1"},
            "sample_source":"provided","trace_available":false,
            "result":"PRIVATE partial output",
            "input_acquisition":{"empty":{"status":"no_match","missingModalities":["text"],
                "failedChecks":[{"source":"PRIVATE","reason":"PRIVATE"}]}},
            "report":{"error":"workflowProgramFailed","nodes":[
                {"id":"source","status":"ok","output":{"text":untrusted}},
                {"id":"other","status":"ok","output":{"text":"PRIVATE"}},
                {"id":"format","name":"PRIVATE","status":"failed","error":"workflowProgramFailed",
                 "runtime":"standalone","script":"scripts/format.js","program_stage":"load",
                 "program_fault":"unsupported_export","detail":"PRIVATE",
                 "upstream":[["source","text"]],"input":{"text":untrusted,"vision":{"path":"PRIVATE"}}},
                {"id":"end","status":"skipped"}
            ]}
        })
    }

    #[test]
    fn failure_uses_recorded_wires_and_bounded_input_shapes_even_without_a_trace() {
        let record = failed_record();
        let failure = failure_evidence(&record).unwrap();
        assert_eq!(failure["stage"], "load");
        assert_eq!(failure.get("line"), Some(&Value::Null));
        assert_eq!(failure["detail"], "unsupported keyword: export");
        assert_eq!(failure["upstream_status"], "ok");
        assert_eq!(failure["upstream"][0]["node"], "source");
        assert_eq!(
            failure["input"]["text"]["keys"],
            json!(["conclusion", "todos"])
        );
        assert_eq!(failure["input"]["text"]["array_lengths"]["todos"], 1);
        assert_eq!(failure["sample_revision"], "s1");
        assert_eq!(failure["output_types"]["text"], "string");
        let summary = report_summary(&record);
        assert_eq!(summary["coverage"]["skipped"], json!(["end"]));
        assert_eq!(summary["check_status"], "not_set");
        let directory = Path::new("unavailable");
        let node = read_report_evidence(directory, &record, Some("format"));
        assert_eq!(node["available"], false);
        assert_eq!(node["reason"], "trace_unavailable");
        assert_eq!(node["script"], "scripts/format.js");
        let whole = read_report_evidence(directory, &record, None);
        for value in [failure, summary, node, whole] {
            assert!(!value.to_string().contains("PRIVATE"));
        }
        let missing = read_report_evidence(directory, &record, Some("../PRIVATE"));
        assert_eq!(
            missing,
            json!({"available":false,"reason":"node_unavailable"})
        );
    }

    #[test]
    fn trace_read_never_restores_a_private_value_or_fills_in_an_old_script() {
        let directory =
            std::env::temp_dir().join(format!("synumi-evidence-{}", uuid::Uuid::new_v4()));
        let trace = directory.join("trace");
        std::fs::create_dir_all(&trace).unwrap();
        let file = trace.join("node-format.json");
        std::fs::write(&file, br#"{"input":{"text":"PRIVATE"},"output":null}"#).unwrap();
        let mut record = failed_record();
        record["trace_available"] = json!(true);
        let step = &mut record["report"]["nodes"][2];
        step["script"] = json!("../../PRIVATE");
        step["runtime"] = Value::Null;
        step["program_stage"] = json!("call");
        step["program_fault"] = json!("exception");
        step["input"]["text"] = json!("masked");
        let node = read_report_evidence(&directory, &record, Some("format"));
        assert_eq!(node["available"], true);
        assert_eq!(node["detail"], "JavaScript exception");
        assert!(node.get("script").is_none() && node.get("runtime").is_none());
        assert!(!node.to_string().contains("PRIVATE"));
        record["report"]["nodes"][0]["output"]["file"] = json!({"name":"PRIVATE"});
        let blocked = read_report_evidence(&directory, &record, Some("format"));
        assert_eq!(blocked["reason"], "file_reselect_required");
        assert!(!blocked.to_string().contains("PRIVATE"));
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(trace).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn json_projection_bounds_depth_and_bytes_and_keeps_only_public_shapes() {
        for text in [
            format!("[{}]", " ".repeat(8192)),
            format!("{}{}", "[".repeat(9), "]".repeat(9)),
            "{PRIVATE}".into(),
        ] {
            assert_eq!(text_shape(&text), json!({"format":"text"}));
        }
        assert_eq!(
            text_shape("[1,2]"),
            json!({"format":"json_array","count":2})
        );
        assert_eq!(
            text_shape(r#"{"text":"[[[[[[[[[["}"#)["format"],
            "json_object"
        );
    }

    #[test]
    fn sample_failure_projects_modalities_and_does_not_grade_a_formal_delivery_as_preview() {
        let mut record = json!({"report":{"error":"workflowInputNoMatch","nodes":[]},
            "input_acquisition":{"sample":{"status":"no_match","missingModalities":["image","PRIVATE"],
                "failedChecks":[{"source":"PRIVATE"}]}}});
        let failure = failure_evidence(&record).unwrap();
        assert_eq!(failure["sample_acquisition"]["missingModalities"],json!(["image"]));
        assert!(!failure.to_string().contains("PRIVATE"));
        assert_eq!(report_summary(&record)["verification_scope"],"execution_failed");
        record["status"]=json!("ok");
        record["report"]=json!({"delivery":"copied","nodes":[]});
        assert!(failure_evidence(&record).is_none());
        assert!(report_summary(&record).get("verification_scope").is_none());
    }

    #[test]
    fn request_and_evaluation_evidence_keep_distinct_limits_and_revisions() {
        let mut record = json!({"id":"t1","revision":"r1","test_case":{"revision":"s1"},
            "report":{"error":"workflowModelOutputLimit","nodes":[{"id":"extract",
                "status":"failed","error":"workflowModelOutputLimit","detail":"PRIVATE",
                "model_request":{"configured_max_output_tokens":8192,"max_output_tokens":4096,
                    "input_tokens":98,"reason":"output_limit","raw":"PRIVATE"}}]}});
        let failure = failure_evidence(&record).unwrap();
        assert_eq!(failure["stage"], "node");
        assert_eq!(failure["reason"], "output_limit");
        assert_eq!(failure["max_output_tokens"], 4096);
        assert_eq!(failure["configured_max_output_tokens"], 8192);
        assert!(failure["output_tokens"].is_null());
        assert!(!failure.to_string().contains("PRIVATE"));

        record["report"] = json!({"nodes":[{"id":"extract","status":"ok"}]});
        record["expectation_matched"] = json!(false);
        record["test_evaluation"] = json!({"source":"user","case_revision":"s2",
            "expectation":{"text":"PRIVATE"},"result":{"status":"failed",
                "checks":[{"kind":"text_equals","passed":false,"actual":"PRIVATE"}]}});
        let mismatch = failure_evidence(&record).unwrap();
        assert_eq!(mismatch["sample_revision"], "s1");
        assert_eq!(mismatch["stage"], "evaluation");
        assert_eq!(mismatch["evaluation"]["case_revision"], "s2");
        assert_eq!(report_summary(&record)["check_status"], "failed");
        assert!(!mismatch.to_string().contains("PRIVATE"));
        record["test_evaluation"]["expectation"] =
            json!({"rules":[{"kind":"json_length","count":3,"path":"/PRIVATE"}]});
        record["test_evaluation"]["result"]["checks"][0] =
            json!({"kind":"json_length","actual":4,"passed":false});
        let summary = check_summary(&record);
        assert_eq!(summary["result"]["checks"][0]["expected_count"], 3);
        assert_eq!(summary["result"]["checks"][0]["actual_count"], 4);
        assert_eq!(summary["result"]["checks"][0]["detail"],"count_mismatch");
        record["test_evaluation"]["result"]["checks"][0] =
            json!({"kind":"branch_exit","actual":"PRIVATE","passed":false});
        let summary = check_summary(&record);
        assert_eq!(summary["result"]["checks"][0]["detail"],"exit_mismatch");
        assert!(!summary.to_string().contains("PRIVATE"));
    }
}
