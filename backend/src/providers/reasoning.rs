//! Recognize a rejected request field, never an invalid level or model output.
use serde_json::Value;

const FIELDS: &[&str] = &[
    "reasoning",
    "reasoning.effort",
    "reasoning.enabled",
    "reasoning.exclude",
    "reasoning_effort",
    "thinking",
    "thinking.type",
    "thinking.budget_tokens",
    "output_config.effort",
    "output_config",
];

fn field(name: &str) -> Option<&'static str> {
    FIELDS.iter().copied().find(|&key| key == name)
}

fn error_field(error: &Value) -> Option<&'static str> {
    if super::context_limit_error(error) {
        return None;
    }
    let code = error["code"]
        .as_str()
        .or_else(|| error["type"].as_str())
        .unwrap_or("");
    if matches!(
        code,
        "unsupported_value"
            | "invalid_value"
            | "invalid_parameter_value"
            | "invalid_api_key"
            | "rate_limit_exceeded"
            | "insufficient_quota"
    ) || error["code"]
        .as_u64()
        .is_some_and(|code| !matches!(code, 400 | 422))
    {
        return None;
    }
    let param = error["param"]
        .as_str()
        .or_else(|| error["parameter"].as_str());
    if let Some(name) = param {
        let key = field(name)?;
        if matches!(
            code,
            "unsupported_parameter"
                | "unknown_parameter"
                | "unrecognized_parameter"
                | "unsupported_param"
                | "extra_forbidden"
        ) {
            return Some(key);
        }
    }
    let raw = error["message"]
        .as_str()
        .or_else(|| error["detail"].as_str())
        .or_else(|| error.as_str())?;
    if raw.len() > 4096 {
        return None;
    }
    let message = raw.to_ascii_lowercase().replace(['\'', '"', '`'], "");
    if [
        "unsupported value",
        "invalid value",
        "supported values",
        "supported levels",
        "must be one of",
        "does not support the value",
        "not a valid value",
        "unsupported level",
        "not supported when",
        "not supported in combination",
        "不支持该档位",
        "不支持的值",
    ]
    .iter()
    .any(|phrase| message.contains(phrase))
    {
        return None;
    }
    let identifier = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for &name in FIELDS {
        if param.is_some_and(|p| p != name) {
            continue;
        }
        for (start, _) in message.match_indices(name) {
            let before = &message[..start];
            let after = &message[start + name.len()..];
            if before.ends_with(identifier)
                || before.ends_with('.')
                || after.starts_with(identifier)
                || after
                    .strip_prefix('.')
                    .is_some_and(|tail| tail.starts_with(identifier))
            {
                continue;
            }
            let before = before.trim_end();
            let after = after.trim_start();
            if after.starts_with('=') || after.starts_with("value ") || after.starts_with("level ")
            {
                continue;
            }
            let direct = [
                "unsupported parameter:",
                "unsupported parameter",
                "unknown parameter:",
                "unknown parameter",
                "unrecognized request argument supplied:",
                "unrecognized parameter:",
                "does not support",
                "does not support the",
                "does not support parameter:",
                "does not support the parameter",
                "doesnt support",
                "不支持",
                "不支持参数",
                "不支持的参数：",
                "不支援",
                "不支援參數",
            ]
            .iter()
            .any(|prefix| before.ends_with(prefix));
            let named = [
                "is not supported",
                "parameter is not supported",
                "is unsupported",
                "not supported",
                "is not a supported parameter",
                "is not allowed",
                ": extra inputs are not permitted",
                ": unknown field",
                "is not recognized",
                "参数不支持",
                "參數不支援",
            ]
            .iter()
            .any(|suffix| after.starts_with(suffix));
            if direct || named {
                return Some(name);
            }
        }
    }
    param.and_then(field).filter(|_| {
        matches!(
            message.trim_end_matches('.'),
            "unsupported parameter"
                | "unknown parameter"
                | "parameter not supported"
                | "this parameter is not supported"
                | "this parameter is not supported by this model"
        )
    })
}

pub(super) fn rejection(body: &Value) -> Option<&'static str> {
    // Limit inspection to provider errors. In particular never scan a generated message.
    if let Some(details) = body["detail"].as_array() {
        let [issue] = details.as_slice() else {
            return None;
        };
        if issue["type"] == "extra_forbidden" {
            let path = issue["loc"]
                .as_array()?
                .iter()
                .map(Value::as_str)
                .collect::<Option<Vec<_>>>()?;
            let path = path.strip_prefix(&["body"]).unwrap_or(&path);
            return field(&path.join("."));
        }
    }
    let error = body
        .get("error")
        .or_else(|| body.pointer("/response/error"))
        .unwrap_or(body);
    if let Some(raw) = error["metadata"]["raw"]
        .as_str()
        .filter(|s| s.len() <= 16_384)
    {
        if let Ok(upstream) = serde_json::from_str::<Value>(raw) {
            return error_field(upstream.get("error").unwrap_or(&upstream));
        }
        if !raw.trim_start().starts_with(['{', '[']) {
            return error_field(&error["metadata"]["raw"]);
        }
    }
    error_field(error)
}

pub(super) fn remove(payload: &mut Value, field: &str) -> bool {
    let (root, part) = field.split_once('.').unwrap_or((field, ""));
    if payload.get(root).is_none() || (!part.is_empty() && payload[root].get(part).is_none()) {
        return false;
    }
    let Some(fields) = payload.as_object_mut() else {
        return false;
    };
    match root {
        "reasoning" | "reasoning_effort" => {
            fields.remove(root);
        }
        "thinking" | "output_config" => {
            // Claude adaptive thinking and its effort are a single override.
            fields.remove("thinking");
            if let Some(config) = fields
                .get_mut("output_config")
                .and_then(Value::as_object_mut)
            {
                config.remove("effort");
                if config.is_empty() {
                    fields.remove("output_config");
                }
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_specific_unsupported_field_matches() {
        for (error, name) in [
            (
                json!({"code":"unsupported_parameter","param":"reasoning.effort"}),
                "reasoning.effort",
            ),
            (
                json!({"message":"This model does not support the 'reasoning_effort' parameter."}),
                "reasoning_effort",
            ),
            (
                json!({"message":"Unsupported parameter: 'reasoning'."}),
                "reasoning",
            ),
            (
                json!({"message":"此模型不支持参数 reasoning_effort"}),
                "reasoning_effort",
            ),
            (
                json!({"message":"thinking: Extra inputs are not permitted"}),
                "thinking",
            ),
            (
                json!({"message":"output_config.effort is not supported on this model"}),
                "output_config.effort",
            ),
            (
                json!({"metadata":{"raw":json!({"error":{"param":"reasoning","code":"unknown_parameter"}}).to_string()}}),
                "reasoning",
            ),
        ] {
            assert_eq!(rejection(&json!({"error":error})), Some(name));
        }
        let detail =
            json!({"detail":[{"loc":["body","reasoning_effort"],"type":"extra_forbidden"}]});
        assert_eq!(rejection(&detail), Some("reasoning_effort"));
        for error in [
            json!({"code":"unsupported_value","param":"reasoning.effort","message":"reasoning.effort is not supported"}),
            json!({"param":"reasoning_effort","message":"Unsupported value: high"}),
            json!({"message":"This model does not support the value high for reasoning_effort"}),
            json!({"code":"unsupported_parameter","param":"response_format","message":"reasoning is not supported"}),
            json!({"message":"Unsupported parameter: max_tokens. Try a reasoning model."}),
            json!({"code":"context_length_exceeded","message":"reasoning is not supported"}),
            json!({"message":"reasoning_effort must be set"}),
            json!({"param":"reasoning","message":"Invalid request"}),
            json!({"message":"Unsupported parameter: reasoning_tokens"}),
            json!({"message":"Unsupported parameter: reasoning_tokens. Use reasoning instead."}),
            json!({"message":"reasoning_effort is not supported when temperature is set"}),
            json!({"message":"This model does not support reasoning_effort=high"}),
        ] {
            assert_eq!(rejection(&json!({"error":error})), None, "{error}");
        }
    }

    #[test]
    fn only_remove_fields_actually_sent_and_preserve_unrelated_options() {
        let mut payload = json!({"thinking":{"type":"adaptive"},
            "output_config":{"effort":"high","format":"keep"},"messages":["original"]});
        assert!(!remove(&mut payload, "reasoning.effort"));
        assert!(!remove(&mut payload, "thinking.budget_tokens"));
        assert!(remove(&mut payload, "output_config.effort"));
        assert_eq!(
            payload,
            json!({"output_config":{"format":"keep"},"messages":["original"]})
        );
        let mut payload = json!({"reasoning":{"enabled":false},"model":"same"});
        assert!(!remove(&mut payload, "reasoning.effort"));
        assert!(remove(&mut payload, "reasoning.enabled"));
        assert_eq!(payload, json!({"model":"same"}));
    }
}
