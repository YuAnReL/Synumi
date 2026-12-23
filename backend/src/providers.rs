use crate::{valid_key, Settings};
use reqwest::{header::CONTENT_TYPE, Response};
use serde_json::{json, Value};
use std::{collections::BTreeMap, env, time::Duration};

mod reasoning;

const STANDARD_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(crate) struct RequestLimits {
    timeout: Duration,
    response_bytes: usize,
}

impl RequestLimits {
    pub(crate) const WORKFLOW_DRAFT: Self = Self {
        timeout: Duration::from_secs(600),
        response_bytes: 32 * 1024 * 1024,
    };

    pub(crate) fn standard(settings: &Settings) -> Self {
        Self {
            timeout: Duration::from_secs(settings.timeout),
            response_bytes: STANDARD_RESPONSE_BYTES,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidDraft,
    Authorization,
    AccessDenied,
    BadRequest,
    ContextLimit,
    OutputLimit,
    UnexpectedTool,
    Incomplete,
    NotFound,
    RateLimited,
    ServiceUnavailable,
    Timeout,
    ResponseTimeout,
    Request,
    Output,
}

pub struct Client(reqwest::Client);

/// Usage for the final attempt. A missing value is not a zero count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct RequestUsage {
    pub max_output_tokens: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reasoning_fallback: bool,
}

impl RequestUsage {
    fn record(&mut self, usage: &Value) {
        // Anthropic sends input and cumulative output counts on different frames.
        // Chat providers may repeat the final usage. Never add cumulative counts.
        if let Some(n) = usage["input_tokens"]
            .as_u64()
            .or_else(|| usage["prompt_tokens"].as_u64())
        {
            self.input_tokens = Some(n);
        }
        if let Some(n) = usage["output_tokens"]
            .as_u64()
            .or_else(|| usage["completion_tokens"].as_u64())
        {
            self.output_tokens = Some(n);
        }
    }
}

#[derive(Default)]
struct ResponseMetadata {
    usage: RequestUsage,
    unsupported: Option<&'static str>,
    stream_started: bool,
    // Chat providers can put usage on a separate frame after a failed finish.
    // Once rejected, ignore further content even if the stream changes reason.
    rejected: Option<Error>,
}

pub(crate) struct StructuredRequest<'a> {
    pub instructions: &'a str,
    pub input: String,
    pub schema: Value,
}

pub(crate) struct MediaPart {
    pub mime: &'static str,
    pub encoded: String,
}

pub(crate) fn compatible_json(settings: &Settings) -> bool {
    matches!(settings.provider.as_str(), "openai_compatible" | "openrouter")
        && matches!(settings.format.as_str(), "prompt" | "json_object")
}

pub(crate) fn output_json_body<'a>(settings: &Settings, text: &'a str) -> Result<&'a str, Error> {
    // Some compatible chat models wrap their entire response in a Markdown
    // block. Only unwrap one complete block after the provider confirms success.
    let mut body = text;
    if compatible_json(settings) {
        if let Some((tag, rest)) = text.trim().split_once('\n') {
            if tag.trim_end() == "```" || tag.trim_end().eq_ignore_ascii_case("```json") {
                let (json, end) = rest.rsplit_once('\n').ok_or(Error::Output)?;
                if end.trim() != "```" || !json.trim_start().starts_with('{') {
                    return Err(Error::Output);
                }
                body = json;
            }
        }
    }
    Ok(body)
}

pub(crate) fn decode_output(settings: &Settings, text: &str) -> Result<Value, Error> {
    serde_json::from_str(output_json_body(settings, text)?).map_err(|_| Error::Output)
}

impl Client {
    pub fn new() -> Result<Self, Error> {
        Self::builder()
            .build()
            .map(Self)
            .map_err(|_| Error::Request)
    }

    fn builder() -> reqwest::ClientBuilder {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
    }

    pub(crate) async fn generate_with_media_with_usage(
        &self,
        settings: &Settings,
        secret: Option<&str>,
        prompt: StructuredRequest<'_>,
        media: &[MediaPart],
        on_text: impl FnMut(&str) + Send,
        usage: &mut RequestUsage,
    ) -> Result<Value, Error> {
        let text = self
            .completed_text_with_usage(
                settings, secret, prompt, media, on_text, usage, RequestLimits::standard(settings),
            )
            .await?;
        decode_output(settings, &text)
    }

    // A provider/protocol failure is never a request to repair model JSON.
    pub(crate) async fn completed_text_with_usage(
        &self,
        settings: &Settings,
        secret: Option<&str>,
        prompt: StructuredRequest<'_>,
        media: &[MediaPart],
        mut on_text: impl FnMut(&str) + Send,
        usage: &mut RequestUsage,
        limits: RequestLimits,
    ) -> Result<String, Error> {
        *usage = RequestUsage::default();
        let account = settings.provider == "openai_chatgpt";
        let environment_key = if !account && settings.credential_id.is_empty() && secret.is_none() {
            env::var(&settings.key_env).ok()
        } else {
            None
        };
        let key = secret
            .or(environment_key.as_deref())
            .filter(|key| valid_key(key))
            .ok_or(Error::Authorization)?;
        let deadline = tokio::time::Instant::now() + limits.timeout;
        let (endpoint, mut payload) = request_with_media(settings, prompt, media)?;
        loop {
            let mut metadata = ResponseMetadata { usage: *usage, ..Default::default() };
            let sent = tokio::time::timeout_at(deadline, self.send(settings, key, &endpoint, &payload, &mut metadata))
                .await.map_err(|_| Error::Timeout)?;
            let result = match sent {
                Err(error) => Err(error),
                Ok(response) => tokio::time::timeout_at(
                    deadline,
                    read_provider_response(
                        response, &settings.provider, &mut on_text, &mut metadata, limits.response_bytes,
                    ),
                ).await.unwrap_or(Err(Error::ResponseTimeout)).map_err(|error| {
                    if error == Error::Timeout { Error::ResponseTimeout } else { error }
                }),
            };
            *usage = metadata.usage;
            if let Some(error) = metadata.rejected {
                return Err(error);
            }
            // Retry only a rejected request, before any stream content. Both attempts
            // share the original deadline, endpoint, credentials and model input.
            if matches!(result, Err(Error::BadRequest)) && !usage.reasoning_fallback
                && metadata.unsupported.is_some_and(|field| reasoning::remove(&mut payload, field))
            {
                *usage = RequestUsage { reasoning_fallback: true, ..Default::default() };
                continue;
            }
            return result;
        }
    }

    async fn send(
        &self,
        settings: &Settings,
        key: &str,
        endpoint: &str,
        payload: &Value,
        metadata: &mut ResponseMetadata,
    ) -> Result<Response, Error> {
        if payload["thinking"]["budget_tokens"].as_u64().is_some_and(|budget| budget >= settings.max_tokens) {
            return Err(Error::OutputLimit);
        }
        let mut request = self
            .0
            .post(endpoint)
            .header(CONTENT_TYPE, "application/json")
            .header(
                "Accept",
                if settings.provider == "openai_chatgpt" {
                    "text/event-stream"
                } else {
                    "text/event-stream, application/json"
                },
            )
            .body(payload.to_string());
        if settings.provider == "anthropic" {
            request = request
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01");
        } else {
            request = request.bearer_auth(key);
        }
        metadata.usage.max_output_tokens = payload["max_tokens"]
            .as_u64()
            .or_else(|| payload["max_output_tokens"].as_u64());
        let response = request.send().await.map_err(request_error)?;
        match response.status().as_u16() {
            200..=299 => {}
            status @ (400 | 413 | 422) => {
                if let Ok(Ok(body)) = tokio::time::timeout(
                    Duration::from_secs(2), read_error_body(response),
                ).await {
                    metadata.usage.record(&body["usage"]);
                    if context_limit_error(&body["error"]) {
                        return Err(Error::ContextLimit);
                    }
                    metadata.unsupported = reasoning::rejection(&body);
                }
                return Err(if status == 413 { Error::Request } else { Error::BadRequest });
            }
            401 => return Err(Error::Authorization),
            403 => return Err(Error::AccessDenied),
            404 => return Err(Error::NotFound),
            429 => return Err(Error::RateLimited),
            500..=599 => return Err(Error::ServiceUnavailable),
            _ => return Err(Error::Request),
        }
        Ok(response)
    }
}

async fn read_provider_response(
    response: Response,
    provider: &str,
    on_text: &mut impl FnMut(&str),
    metadata: &mut ResponseMetadata,
    max_bytes: usize,
) -> Result<String, Error> {
    let content_type_header = response.headers().get(CONTENT_TYPE);
    let content_type = content_type_header
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase());
    if content_type.as_deref() == Some("text/event-stream")
        || (provider == "openai_chatgpt"
            && (content_type_header.is_none() || content_type.as_deref() == Some("text/plain")))
    {
        return read_event_stream(response, provider, on_text, metadata, max_bytes).await;
    }
    if provider == "openai_chatgpt" || content_type.as_deref() != Some("application/json") {
        return Err(Error::Output);
    }
    let result = read_json(response, max_bytes).await?;
    metadata.usage.record(&result["usage"]);
    if context_limit_error(&result["error"]) {
        return Err(Error::ContextLimit);
    }
    if result.get("error").is_some() && result.get("choices").is_none() && result.get("output").is_none()
        && result.get("content").is_none()
    {
        metadata.unsupported = reasoning::rejection(&result);
        if metadata.unsupported.is_some() {
            return Err(Error::BadRequest);
        }
    }
    completion_status(&result, provider)?;
    parse_completion(&result, provider).ok_or(Error::Output)
}

pub(crate) fn structured_request_bytes(settings: &Settings, prompt: StructuredRequest<'_>) -> usize {
    let (_, payload) = request(settings, prompt);
    payload.to_string().len()
}

fn context_limit_error(error: &Value) -> bool {
    if ["code", "type"].into_iter().any(|field| matches!(error[field].as_str(),
        Some("context_length_exceeded" | "context_window_exceeded" | "prompt_too_long" | "input_too_long")))
    {
        return true;
    }
    let message = error["message"].as_str().unwrap_or_default().to_ascii_lowercase();
    message.contains("maximum context length") || message.contains("exceeds the context window")
        || message.starts_with("prompt is too long")
}

fn request(settings: &Settings, prompt: StructuredRequest<'_>) -> (String, Value) {
    request_with_media(settings, prompt, &[]).expect("text-only request has no media to reject")
}

// Choose the envelope and its content blocks together. A model behind a
// gateway speaks the gateway's protocol, regardless of its model ID.
#[derive(Clone, Copy)]
enum RequestProtocol {
    Responses,
    Messages,
    ChatCompletions,
}

fn request_with_media(
    settings: &Settings,
    prompt: StructuredRequest<'_>,
    media: &[MediaPart],
) -> Result<(String, Value), Error> {
    let model = &settings.model;
    let maximum = settings.max_tokens;
    let effort = settings.effort.as_deref();
    let StructuredRequest {
        instructions,
        input,
        schema,
    } = prompt;
    let protocol = match settings.provider.as_str() {
        "openai_chatgpt" | "openai_api" => RequestProtocol::Responses,
        "anthropic" => RequestProtocol::Messages,
        _ => RequestProtocol::ChatCompletions,
    };
    let user = json!({"role":"user", "content": model_content(protocol, input, media)?});
    let (path, mut payload) = match protocol {
        RequestProtocol::Responses => {
            let account = settings.provider == "openai_chatgpt";
            let mut format = schema;
            format["type"] = json!("json_schema");
            let mut payload = json!({"model":model,"instructions":instructions,"input":[user],
                "store":false,"stream":true,"text":{"format":format}});
            if let Some(effort) = effort {
                payload["reasoning"] = json!({"effort":effort});
            }
            if account {
                return Ok(("https://api.openai.com/v1/responses".into(), payload));
            }
            payload["max_output_tokens"] = json!(maximum);
            ("/responses", payload)
        }
        RequestProtocol::Messages => {
            let mut payload = json!({"model":model,"system":instructions,"messages":[user],"max_tokens":maximum});
            if let Some(level @ ("low" | "medium" | "high" | "xhigh" | "max")) = effort {
                if legacy_claude_thinking(model) {
                    let percent = match level {
                        "low" => 10, "medium" => 25, "high" => 50, "xhigh" => 65, _ => 80,
                    };
                    let budget = (maximum * percent / 100).max(1024);
                    payload["thinking"] = json!({"type":"enabled","budget_tokens":budget});
                } else {
                    payload["thinking"] = json!({"type":"adaptive"});
                    payload["output_config"] = json!({"effort":level});
                }
            }
            ("/messages", payload)
        }
        RequestProtocol::ChatCompletions => {
            let mut payload = json!({"model":model,"messages":[{"role":"system","content":instructions},user],
                "max_tokens":maximum});
            match settings.format.as_str() {
                "json_schema" => {
                    payload["response_format"] = json!({"type":"json_schema","json_schema":schema})
                }
                "json_object" => payload["response_format"] = json!({"type":"json_object"}),
                _ => {}
            }
            if let Some(effort) = effort {
                if settings.provider == "openrouter" {
                    payload["reasoning"] = if effort == "none" {
                        json!({"enabled":false})
                    } else {
                        json!({"effort":effort,"exclude":true})
                    };
                } else {
                    payload["reasoning_effort"] = json!(effort);
                }
            }
            ("/chat/completions", payload)
        }
    };
    payload["stream"] = json!(true);
    Ok((format!("{}{path}", settings.base_url), payload))
}

fn model_content(
    protocol: RequestProtocol,
    text: String,
    media: &[MediaPart],
) -> Result<Value, Error> {
    if media.is_empty() {
        return Ok(json!(text));
    }
    let responses = matches!(protocol, RequestProtocol::Responses);
    let mut parts =
        vec![json!({"type": if responses { "input_text" } else { "text" }, "text": text})];
    for part in media {
        let url = || format!("data:{};base64,{}", part.mime, part.encoded);
        let (kind, format) = part.mime.split_once('/').ok_or(Error::BadRequest)?;
        let value = match (protocol, kind) {
            (RequestProtocol::Responses, "image") => json!({"type":"input_image","image_url":url()}),
            (RequestProtocol::Messages, "image") => json!({"type":"image","source":{
                "type":"base64","media_type":part.mime,"data":part.encoded
            }}),
            (RequestProtocol::ChatCompletions, "image") => {
                json!({"type":"image_url","image_url":{"url":url()}})
            }
            (RequestProtocol::ChatCompletions, "audio") => {
                json!({"type":"input_audio","input_audio":{"data":part.encoded,"format":format}})
            }
            (RequestProtocol::ChatCompletions, "video") => {
                json!({"type":"video_url","video_url":{"url":url()}})
            }
            _ => return Err(Error::BadRequest),
        };
        parts.push(value);
    }
    Ok(Value::Array(parts))
}

fn request_error(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Request
    }
}

fn response_error(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Incomplete
    }
}

fn json_error(error: serde_json::Error) -> Error {
    if error.is_eof() {
        Error::Incomplete
    } else {
        Error::Output
    }
}

fn check_size(current: usize, added: usize, max_bytes: usize) -> Result<(), Error> {
    if added > max_bytes.saturating_sub(current) {
        return Err(Error::Output);
    }
    Ok(())
}

async fn read_body(mut response: Response, max_bytes: usize) -> Result<Vec<u8>, Error> {
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(response_error)? {
        check_size(data.len(), chunk.len(), max_bytes)?;
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

async fn read_json(response: Response, max_bytes: usize) -> Result<Value, Error> {
    serde_json::from_slice(&read_body(response, max_bytes).await?).map_err(json_error)
}

async fn read_error_body(response: Response) -> Result<Value, Error> {
    let data = read_body(response, STANDARD_RESPONSE_BYTES).await?;
    if let Ok(body) = serde_json::from_slice(&data) {
        return Ok(body);
    }
    let text = std::str::from_utf8(&data).map_err(|_| Error::Output)?.trim();
    if text.len() > 4096 || text.starts_with(['{', '[', '<']) || text.lines().count() != 1 {
        return Err(Error::Output);
    }
    Ok(json!({"error":{"message":text}}))
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64() != Some(0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}

fn legacy_claude_thinking(model: &str) -> bool {
    let model = model.strip_prefix("anthropic/").unwrap_or(model);
    ["claude-3-7-sonnet", "claude-sonnet-4-5", "claude-haiku-4-5", "claude-opus-4-5",
        "claude-opus-4-1", "claude-sonnet-4-0", "claude-opus-4-0", "claude-sonnet-4-20",
        "claude-opus-4-20"].iter().any(|prefix| model.starts_with(prefix))
}

fn content(parts: &Value, kind: &str) -> Option<String> {
    let parts = parts.as_array()?;
    if parts.is_empty() {
        return None;
    }
    let mut text = String::new();
    for part in parts {
        if kind == "text" && matches!(part["type"].as_str(), Some("thinking" | "redacted_thinking")) {
            continue;
        }
        if part["type"] != kind {
            return None;
        }
        text.push_str(part["text"].as_str()?);
    }
    (kind != "text" || !text.is_empty()).then_some(text)
}

// Only explicit provider signals establish truncation or a tool call. Neither a
// large usage count nor poorly formed model JSON is evidence of a token limit.
fn chat_status(choice: &Value, message: &Value) -> Result<(), Error> {
    match choice["finish_reason"].as_str() {
        Some("length" | "max_tokens" | "max_output_tokens") => Err(Error::OutputLimit),
        Some("tool_calls" | "function_call") => Err(Error::UnexpectedTool),
        _ if truthy(&message["tool_calls"]) || truthy(&message["function_call"]) => {
            Err(Error::UnexpectedTool)
        }
        _ => Ok(()),
    }
}

fn message_status(reason: &Value) -> Result<(), Error> {
    match reason.as_str() {
        Some("max_tokens") => Err(Error::OutputLimit),
        Some("tool_use") => Err(Error::UnexpectedTool),
        _ => Ok(()),
    }
}

fn tool_item(item: &Value) -> bool {
    item["type"].as_str().is_some_and(|kind| {
        kind.ends_with("_call") || matches!(kind, "tool_use" | "server_tool_use")
    })
}

fn completion_status(response: &Value, provider: &str) -> Result<(), Error> {
    match provider {
        "openai_chatgpt" | "openai_api" => {
            if response["incomplete_details"]["reason"] == "max_output_tokens" {
                return Err(Error::OutputLimit);
            }
            if response["output"]
                .as_array()
                .is_some_and(|items| items.iter().any(tool_item))
            {
                return Err(Error::UnexpectedTool);
            }
            if matches!(
                response["status"].as_str(),
                Some("incomplete" | "in_progress")
            ) {
                return Err(Error::Incomplete);
            }
        }
        "anthropic" => {
            message_status(&response["stop_reason"])?;
            if response["content"]
                .as_array()
                .is_some_and(|items| items.iter().any(tool_item))
            {
                return Err(Error::UnexpectedTool);
            }
            if response["type"] == "message" && response["stop_reason"].is_null() {
                return Err(Error::Incomplete);
            }
        }
        _ => {
            if let Some([choice]) = response["choices"].as_array().map(Vec::as_slice) {
                chat_status(choice, &choice["message"])?;
                if choice["finish_reason"].is_null() {
                    return Err(Error::Incomplete);
                }
            }
        }
    }
    Ok(())
}

fn parse_completion(response: &Value, provider: &str) -> Option<String> {
    if truthy(&response["error"]) {
        return None;
    }
    match provider {
        "openai_chatgpt" | "openai_api" => {
            if response["status"] != "completed" {
                return None;
            }
            let mut message = None;
            for item in response["output"].as_array()? {
                if item["type"] == "reasoning" {
                    continue;
                }
                if item["type"] != "message"
                    || item["role"] != "assistant"
                    || item["status"] != "completed"
                    || message.is_some()
                {
                    return None;
                }
                message = Some(content(&item["content"], "output_text")?);
            }
            message
        }
        "anthropic" => {
            if response["type"] != "message"
                || response["role"] != "assistant"
                || response["stop_reason"] != "end_turn"
                || truthy(&response["stop_details"])
            {
                return None;
            }
            content(&response["content"], "text")
        }
        _ => {
            let [choice] = response["choices"].as_array()?.as_slice() else {
                return None;
            };
            let message = &choice["message"];
            if choice["finish_reason"] != "stop"
                || truthy(&choice["error"])
                || message["role"] != "assistant"
                || ["refusal", "tool_calls", "function_call"]
                    .iter()
                    .any(|key| truthy(&message[*key]))
            {
                return None;
            }
            Some(message["content"].as_str()?.to_owned())
        }
    }
}

#[derive(Default)]
struct EventStream {
    response_id: Option<String>,
    added: BTreeMap<u64, (String, String, Value)>,
    done: BTreeMap<u64, Value>,
}

impl EventStream {
    fn event(
        &mut self,
        event: Value,
        on_text: &mut impl FnMut(&str),
    ) -> Result<Option<String>, Error> {
        if !event.is_object() {
            return Err(Error::Output);
        }
        match event["type"].as_str() {
            Some("response.created" | "response.in_progress") => {
                let id = event["response"]["id"].as_str().ok_or(Error::Output)?;
                if id.is_empty() || self.response_id.as_deref().is_some_and(|seen| seen != id) {
                    return Err(Error::Output);
                }
                self.response_id = Some(id.to_owned());
            }
            Some("response.output_item.added" | "response.output_item.done") => {
                let index = event["output_index"].as_u64().ok_or(Error::Output)?;
                let item = &event["item"];
                if tool_item(item) {
                    return Err(Error::UnexpectedTool);
                }
                let id = item["id"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or(Error::Output)?;
                let kind = item["type"].as_str().ok_or(Error::Output)?;
                if self.response_id.is_none()
                    || !matches!(kind, "message" | "reasoning")
                    || (kind == "message" && item["role"] != "assistant")
                {
                    return Err(Error::Output);
                }
                let identity = (id.to_owned(), kind.to_owned(), item["role"].clone());
                if event["type"] == "response.output_item.added" {
                    if self.added.contains_key(&index)
                        || self.added.values().any(|item| item.0 == id)
                    {
                        return Err(Error::Output);
                    }
                    self.added.insert(index, identity);
                } else {
                    if self.added.get(&index) != Some(&identity) || self.done.contains_key(&index) {
                        return Err(Error::Output);
                    }
                    self.done.insert(index, item.clone());
                }
            }
            Some("response.completed") => {
                return self.complete(event["response"].clone()).map(Some)
            }
            Some("response.output_text.delta") => {
                // Some gateways relay only the authoritative completed message.
                // A delta needs a known assistant item before it can affect the preview.
                if let Some(index) = event["output_index"].as_u64() {
                    if self.added.get(&index).is_some_and(|(id, kind, _)| {
                        kind == "message" && event["item_id"] == id.as_str()
                    }) && !self.done.contains_key(&index)
                    {
                        on_text(event["delta"].as_str().ok_or(Error::Output)?);
                    }
                }
            }
            Some(
                "response.function_call_arguments.delta" | "response.function_call_arguments.done",
            ) => return Err(Error::UnexpectedTool),
            Some(
                "error"
                | "response.failed"
                | "response.incomplete"
                | "response.refusal.delta"
                | "response.refusal.done",
            ) => {
                if context_limit_error(&event)
                    || context_limit_error(&event["error"])
                    || context_limit_error(&event["response"]["error"])
                {
                    return Err(Error::ContextLimit);
                }
                if event["type"] == "response.incomplete" {
                    completion_status(&event["response"], "openai_api")?;
                    return Err(Error::Incomplete);
                }
                return Err(Error::Request);
            }
            _ => {}
        }
        Ok(None)
    }

    fn complete(&self, mut response: Value) -> Result<String, Error> {
        if !response.is_object()
            || self
                .response_id
                .as_ref()
                .is_some_and(|id| response["id"] != id.as_str())
        {
            return Err(Error::Output);
        }
        if !self.added.is_empty() {
            if self.added.len() != self.done.len()
                || !self.added.keys().copied().eq(0..self.added.len() as u64)
                || !self.added.keys().eq(self.done.keys())
            {
                return Err(Error::Output);
            }
            let items = Value::Array(self.done.values().cloned().collect());
            if response["output"].as_array().is_some_and(Vec::is_empty) {
                response["output"] = items;
            } else if response["output"] != items {
                return Err(Error::Output);
            }
        }
        completion_status(&response, "openai_chatgpt")?;
        parse_completion(&response, "openai_chatgpt").ok_or(Error::Output)
    }
}

#[derive(Default)]
struct ChatStream {
    text: String,
    stopped: bool,
}

impl ChatStream {
    fn event(&mut self, event: Value, on_text: &mut impl FnMut(&str)) -> Result<(), Error> {
        if truthy(&event["error"]) {
            return Err(if context_limit_error(&event["error"]) { Error::ContextLimit } else { Error::Request });
        }
        let choices = event["choices"].as_array().ok_or(Error::Output)?;
        if choices.is_empty() {
            return Ok(());
        }
        let [choice] = choices.as_slice() else {
            return Err(Error::Output);
        };
        let delta = &choice["delta"];
        chat_status(choice, delta)?;
        if choice["index"].as_u64() != Some(0)
            || truthy(&choice["error"])
            || !delta.is_object()
            || (!delta["role"].is_null() && delta["role"] != "assistant")
            || ["refusal", "audio"]
                .iter()
                .any(|field| truthy(&delta[*field]))
        {
            return Err(Error::Output);
        }
        let text = match &delta["content"] {
            Value::Null => "",
            Value::String(text) => text,
            _ => return Err(Error::Output),
        };
        let reason = &choice["finish_reason"];
        if self.stopped {
            // OpenRouter repeats the finish reason on its final usage frame.
            return (reason == "stop" && text.is_empty() && event["usage"].is_object())
                .then_some(())
                .ok_or(Error::Output);
        }
        if !reason.is_null() && reason != "stop" {
            return Err(Error::Output);
        }
        self.stopped = reason == "stop";
        self.text.push_str(text);
        on_text(text);
        Ok(())
    }
}

#[derive(Default)]
struct MessagesStream {
    started: bool,
    block: Option<u64>,
    thinking: bool,
    next_index: u64,
    stopped: bool,
    text: String,
}

impl MessagesStream {
    fn event(
        &mut self,
        event: Value,
        on_text: &mut impl FnMut(&str),
    ) -> Result<Option<String>, Error> {
        let kind = event["type"].as_str().ok_or(Error::Output)?;
        let index = event["index"].as_u64();
        match kind {
            "error" => return Err(if context_limit_error(&event["error"]) { Error::ContextLimit } else { Error::Request }),
            "message_start" if !self.started => {
                let message = &event["message"];
                if message["type"] != "message"
                    || message["role"] != "assistant"
                    || !message["stop_reason"].is_null()
                    || !message["content"].as_array().is_some_and(Vec::is_empty)
                {
                    return Err(Error::Output);
                }
                self.started = true;
            }
            "content_block_start" if tool_item(&event["content_block"]) => {
                return Err(Error::UnexpectedTool)
            }
            "content_block_start" if self.started && !self.stopped && self.block.is_none()
                && index == Some(self.next_index)
                && matches!(event["content_block"]["type"].as_str(), Some("thinking" | "redacted_thinking")) =>
            {
                self.block = index;
                self.thinking = true;
            }
            "content_block_start"
                if self.started
                    && !self.stopped
                    && self.block.is_none()
                    && index == Some(self.next_index)
                    && event["content_block"]["type"] == "text" =>
            {
                self.block = index;
                let text = event["content_block"]["text"]
                    .as_str()
                    .ok_or(Error::Output)?;
                self.text.push_str(text);
                on_text(text);
            }
            "content_block_delta" if self.thinking && self.block == index
                && matches!(event["delta"]["type"].as_str(), Some("thinking_delta" | "signature_delta")) => {}
            "content_block_delta"
                if self.block.is_some()
                    && !self.thinking
                    && self.block == index
                    && event["delta"]["type"] == "text_delta" =>
            {
                let text = event["delta"]["text"].as_str().ok_or(Error::Output)?;
                self.text.push_str(text);
                on_text(text);
            }
            "content_block_stop" if self.block.is_some() && self.block == index => {
                self.block = None;
                self.thinking = false;
                self.next_index += 1;
            }
            "message_delta" if self.started && self.block.is_none() && !self.stopped => {
                let delta = &event["delta"];
                message_status(&delta["stop_reason"])?;
                if !delta.is_object() || truthy(&delta["stop_details"]) {
                    return Err(Error::Output);
                }
                if !delta["stop_reason"].is_null() {
                    if delta["stop_reason"] != "end_turn" {
                        return Err(Error::Output);
                    }
                    self.stopped = true;
                }
            }
            "message_stop" if self.stopped => {
                return Ok(Some(std::mem::take(&mut self.text)));
            }
            "message_stop" if self.started => return Err(Error::Incomplete),
            "message_start"
            | "content_block_start"
            | "content_block_delta"
            | "content_block_stop"
            | "message_delta"
            | "message_stop" => return Err(Error::Output),
            _ => {} // The Messages protocol allows new event types and ping frames.
        }
        Ok(None)
    }
}

enum ProviderStream {
    Responses(EventStream),
    Messages(MessagesStream),
    Chat(ChatStream),
}

impl ProviderStream {
    fn event(
        &mut self,
        data: &str,
        on_text: &mut impl FnMut(&str),
        metadata: &mut ResponseMetadata,
    ) -> Result<Option<String>, Error> {
        if let Self::Chat(stream) = self {
            if data == "[DONE]" {
                if let Some(error) = metadata.rejected {
                    return Err(error);
                }
                if !stream.stopped {
                    return Err(Error::Incomplete);
                }
                return Ok(Some(std::mem::take(&mut stream.text)));
            }
        }
        let event: Value = serde_json::from_str(data).map_err(json_error)?;
        if !metadata.stream_started && event["type"] != "ping" {
            metadata.stream_started = true;
            if event.get("choices").is_none() && event.get("delta").is_none()
                && (event.get("error").is_some() || matches!(event["type"].as_str(), Some("error" | "response.failed")))
            {
                metadata.unsupported = reasoning::rejection(&event);
                if metadata.unsupported.is_some() {
                    return Err(Error::BadRequest);
                }
            }
        }
        match self {
            Self::Responses(stream) => {
                metadata.usage.record(&event["response"]["usage"]);
                stream.event(event, on_text)
            }
            Self::Messages(stream) => {
                metadata.usage.record(&event["message"]["usage"]);
                metadata.usage.record(&event["usage"]);
                stream.event(event, on_text)
            }
            Self::Chat(stream) => {
                metadata.usage.record(&event["usage"]);
                if let Some(error) = metadata.rejected {
                    return if event["usage"].is_object() {
                        Err(error)
                    } else {
                        Ok(None)
                    };
                }
                match stream.event(event, on_text) {
                    Err(error @ (Error::OutputLimit | Error::UnexpectedTool))
                        if metadata.usage.output_tokens.is_none() =>
                    {
                        metadata.rejected = Some(error);
                        Ok(None)
                    }
                    result => result.map(|()| None),
                }
            }
        }
    }
}

async fn read_event_stream(
    mut response: Response,
    provider: &str,
    on_text: &mut impl FnMut(&str),
    metadata: &mut ResponseMetadata,
    max_bytes: usize,
) -> Result<String, Error> {
    let mut stream = match provider {
        "openai_chatgpt" | "openai_api" => ProviderStream::Responses(EventStream::default()),
        "anthropic" => ProviderStream::Messages(MessagesStream::default()),
        _ => ProviderStream::Chat(ChatStream::default()),
    };
    let mut total = 0;
    let mut partial = Vec::new();
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(response_error)? {
        for segment in chunk.split_inclusive(|byte| *byte == b'\n') {
            check_size(total, segment.len(), max_bytes)?;
            total += segment.len();
            partial.extend_from_slice(segment);
            if segment.ends_with(b"\n") {
                let line = std::str::from_utf8(&partial)
                    .map_err(|_| Error::Output)?
                    .trim_end_matches(['\r', '\n']);
                if let Some(value) = line.strip_prefix("data:") {
                    data.push(value.strip_prefix(' ').unwrap_or(value).to_owned());
                } else if line.is_empty() && !data.is_empty() {
                    let frame = data.join("\n");
                    if !frame.trim().is_empty() {
                        if let Some(result) = stream.event(&frame, on_text, metadata)? {
                            return Ok(result);
                        }
                    }
                    data.clear();
                }
                partial.clear();
            }
        }
    }
    Err(metadata.rejected.unwrap_or(Error::Incomplete))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, ErrorKind, Read, Write},
        net::{TcpListener, TcpStream},
        sync::mpsc,
        thread::{self, JoinHandle},
        time::Instant,
    };

    fn probe_request() -> StructuredRequest<'static> {
        StructuredRequest {
            instructions: "Return the sample with its grammar corrected.",
            input: json!({"text":"I has a question."}).to_string(),
            schema: crate::modules::workflow::schema(
                "sample",
                json!({"text":{"type":"string"}}),
                &["text"],
            ),
        }
    }

    #[test]
    fn image_block_matches_the_endpoint_even_for_the_same_model() {
        let part = MediaPart { mime: "image/jpeg", encoded: "/9j/".into() };
        let url = "data:image/jpeg;base64,/9j/";
        for (provider, suffix, pointer, image) in [
            ("openai_api", "/responses", "/input/0/content",
                json!({"type":"input_image","image_url":url})),
            ("openai_chatgpt", "/responses", "/input/0/content",
                json!({"type":"input_image","image_url":url})),
            ("anthropic", "/messages", "/messages/0/content",
                json!({"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"/9j/"}})),
            ("openrouter", "/chat/completions", "/messages/1/content",
                json!({"type":"image_url","image_url":{"url":url}})),
            ("openai_compatible", "/chat/completions", "/messages/1/content",
                json!({"type":"image_url","image_url":{"url":url}})),
        ] {
            let mut settings = compatible_settings("http://127.0.0.1:8000", 3);
            settings.provider = provider.into();
            settings.model = "same-model".into();
            let prompt = probe_request();
            let text = if suffix == "/responses" { "input_text" } else { "text" };
            let expected = json!([{"type":text,"text":prompt.input}, image]);
            let (endpoint, payload) =
                request_with_media(&settings, prompt, std::slice::from_ref(&part)).unwrap();
            assert!(endpoint.ends_with(suffix), "{provider}");
            assert_eq!(payload.pointer(pointer), Some(&expected), "{provider}");
            let (_, plain) = request(&settings, probe_request());
            assert_eq!(plain.pointer(pointer), Some(&json!(probe_request().input)));
        }
    }

    #[test]
    fn unsupported_media_cannot_fall_back_to_an_image_block() {
        let mut settings = compatible_settings("http://127.0.0.1:8000", 3);
        for provider in ["openai_api", "openai_chatgpt", "anthropic", "openrouter", "openai_compatible"] {
            settings.provider = provider.into();
            for mime in ["application/octet-stream", "audio/wav", "video/mp4"] {
                let part = MediaPart { mime, encoded: "AA==".into() };
                let result = request_with_media(&settings, probe_request(), &[part]);
                if matches!(provider, "openrouter" | "openai_compatible") && !mime.starts_with("application/") {
                    let (_, payload) = result.unwrap();
                    let kind = if mime == "audio/wav" { "input_audio" } else { "video_url" };
                    assert_eq!(payload["messages"][1]["content"][1]["type"], kind);
                } else {
                    assert_eq!(result, Err(Error::BadRequest));
                }
            }
        }
    }

    #[test]
    fn workflow_output_limits_are_validated_and_do_not_mutate_agent_settings() {
        let mut config = json!({"provider":"openrouter","model":"test"});
        let payload = |settings: &Settings| request(settings, probe_request()).1;
        assert_eq!(payload(&Settings::parse(&config).unwrap())["max_tokens"], 32_768);
        config["max_output_tokens"] = json!(4096);
        let agent = Settings::parse(&config).unwrap();
        for value in [256, 8192, 65_536] {
            let limit = serde_json::from_value(json!(value)).unwrap();
            let execution = agent.clone().with_output_limit(limit);
            assert_eq!(payload(&execution)["max_tokens"], value);
            assert_eq!(payload(&agent)["max_tokens"], 4096);
        }
        for invalid in [json!(255), json!(65537), json!(-1), json!(3.5), json!("1000"), Value::Null] {
            assert!(serde_json::from_value::<crate::OutputTokenLimit>(invalid.clone()).is_err());
            config["max_output_tokens"] = invalid;
            assert!(Settings::parse(&config).is_none());
        }
    }

    async fn probe(
        client: &Client,
        settings: &Settings,
        secret: &str,
        preview: impl FnMut(&str) + Send,
    ) -> Result<Value, Error> {
        client
            .generate_with_media_with_usage(
                settings,
                Some(secret),
                probe_request(),
                &[],
                preview,
                &mut RequestUsage::default(),
            )
            .await
    }

    pub(crate) fn accept_mock_peer(listener: &TcpListener) -> TcpStream {
        let deadline = Instant::now() + Duration::from_secs(3);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error)
                    if error.kind() == ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("Mock peer did not connect: {error}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream
    }

    pub(crate) fn mock_server(
        serve: impl FnOnce(TcpListener, TcpStream) + Send + 'static,
    ) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let worker = thread::spawn(move || {
            let stream = accept_mock_peer(&listener);
            serve(listener, stream);
        });
        (format!("http://{address}"), worker)
    }

    pub(crate) fn read_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
        let mut reader = BufReader::new(stream);
        let mut headers = String::new();
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            headers.push_str(&line);
            assert!(headers.len() <= 8192);
        }
        let length = headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("Content-Length"))
            .map_or(0, |(_, value)| value.trim().parse::<usize>().unwrap());
        assert!(length <= 65536);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        (headers, body)
    }

    pub(crate) fn compatible_settings(base: &str, timeout: u64) -> Settings {
        Settings::parse(&json!({"provider":"openai_compatible", "model":"synthetic",
            "base_url":format!("{base}/v1"), "timeout_seconds":timeout}))
        .unwrap()
    }

    pub(crate) fn loopback_client() -> Client {
        Client(Client::builder().no_proxy().build().unwrap())
    }

    #[test]
    fn only_compatible_chat_without_a_schema_accepts_one_complete_json_block() {
        let mut settings = compatible_settings("http://127.0.0.1:8000", 3);
        let block = "```json\n{\"text\":\"done\"}\n```";
        for (provider, format) in [
            ("openai_compatible", "prompt"),
            ("openai_compatible", "json_object"),
            ("openrouter", "prompt"),
            ("openrouter", "json_object"),
        ] {
            settings.provider = provider.into();
            settings.format = format.into();
            assert_eq!(decode_output(&settings, block), Ok(json!({"text":"done"})));
            for invalid in [
                format!("intro\n{block}"),
                format!("{block}\nextra"),
                format!("{block}\n{block}"),
                "```js\n{}\n```".into(),
                "```json\n{}".into(),
                "```json\n{} {}\n```".into(),
                "```json\n[]\n```".into(),
            ] {
                assert_eq!(decode_output(&settings, &invalid), Err(Error::Output));
            }
            settings.format = "json_schema".into();
            assert_eq!(decode_output(&settings, block), Err(Error::Output));
        }
        settings.provider = "openai_api".into();
        settings.format = "prompt".into();
        assert_eq!(decode_output(&settings, block), Err(Error::Output));
    }

    fn response_item(text: &str) -> Value {
        json!({"type":"message","id":"msg","role":"assistant","status":"completed",
               "content":[{"type":"output_text","text":json!({"text":text}).to_string()}]})
    }

    #[tokio::test]
    async fn workflow_author_retries_context_errors_with_the_same_tool_result() {
        use crate::modules::workflow::{author, AuthorKind, AuthorRequest, AuthorTurn, Requirements};

        let (base, worker) = mock_server(|listener, mut stream| {
            let (_, first) = read_request(&mut stream);
            let first: Value = serde_json::from_slice(&first).unwrap();
            let decode = |payload: &Value| serde_json::from_str::<Value>(
                payload["messages"][1]["content"].as_str().unwrap()).unwrap();
            assert_eq!(decode(&first)["recent"][0]["id"], 3);
            let error = json!({"error":{"code":"context_length_exceeded"}}).to_string();
            write!(stream, "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", error.len(), error).unwrap();
            stream.flush().unwrap();
            drop(stream);
            let mut stream = accept_mock_peer(&listener);
            let (_, second) = read_request(&mut stream);
            let second: Value = serde_json::from_slice(&second).unwrap();
            let retried = decode(&second);
            assert_eq!(retried["recent"], json!([]));
            assert_eq!(retried["last_result"]["id"], "existing-report");
            let reply = json!({"kind":"finish","message":"Use existing report","definition":"","scripts":[],"arguments":""});
            let body = json!({"choices":[{"index":0,"finish_reason":"stop","message":{
                "role":"assistant","content":reply.to_string()}}]}).to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        let settings = compatible_settings(&base, 3);
        let request = AuthorRequest {
            instruction: "Debug".into(), turn: 4, draft: None, input_modalities: vec![], input_source: None,
            recent: vec![AuthorTurn { id: 3, user: "Use the sample".into(), assistant: None }],
        };
        let reply = author(&Client::new().unwrap(), &settings, Some("loopback-test"), &request, &[],
            &Requirements::new(), &json!({"state":{"revision":1},"last_result":{"id":"existing-report"}}))
            .await.unwrap();
        assert_eq!(reply.kind, AuthorKind::Finish);
        worker.join().unwrap();
    }

    fn sse(events: &[Value]) -> String {
        events
            .iter()
            .map(|event| format!("data: {event}\r\n\r\n"))
            .collect()
    }

    #[tokio::test]
    async fn draft_retries_a_rejected_effort_without_rewriting_the_prompt_or_settings() {
        use crate::modules::workflow::{
            author_with_diagnostics, AuthorDiagnostics, AuthorKind, AuthorRequest, Requirements,
        };
        let (base, worker) = mock_server(|listener, mut conn| {
            let (_, body) = read_request(&mut conn);
            let mut first: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(first.as_object_mut().unwrap().remove("reasoning_effort"), Some(json!("high")));
            let error = json!({"error":{"code":"unsupported_parameter","param":"reasoning_effort","message":"PRIVATE"}}).to_string();
            write!(conn, "HTTP/1.1 400 Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{error}", error.len()).unwrap();
            drop(conn);
            let mut conn = accept_mock_peer(&listener);
            let (_, body) = read_request(&mut conn);
            assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), first);
            let reply = json!({"kind":"finish","message":"Done","definition":"","scripts":[],"arguments":""});
            let ok = json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant",
                "content":reply.to_string()}}],"usage":{"completion_tokens":12}}).to_string();
            write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ok}", ok.len()).unwrap();
        });
        let mut settings = compatible_settings(&base, 3);
        settings.workflow_agent_effort = Some("high".to_owned().try_into().unwrap());
        let request = AuthorRequest {
            instruction: "Create a workflow".into(), turn: 1, draft: None, recent: vec![],
            input_modalities: vec![], input_source: None,
        };
        let mut diagnostics = AuthorDiagnostics::default();
        let result = author_with_diagnostics(&loopback_client(), &settings, Some("synthetic"), &request,
            &[], &Requirements::new(), &json!({}), &mut diagnostics).await;
        worker.join().unwrap();
        assert_eq!(result.unwrap().kind, AuthorKind::Finish);
        assert!(diagnostics.reasoning_fallback());
        assert_eq!(json!(diagnostics)["output_tokens"], 12);
        assert!(!json!(diagnostics).to_string().contains("PRIVATE"));
        assert_eq!(json!(settings.workflow_agent_effort), "high");
    }

    #[tokio::test]
    async fn reasoning_retry_requires_an_explicit_rejection_before_content_and_stops_after_one_retry() {
        let error = json!({"error":{"code":"unsupported_parameter","param":"reasoning_effort"}});
        let delta = json!({"choices":[{"index":0,"delta":{"content":"partial"}}]});
        for (status, streaming, partial, with_effort, retry) in [
            (400, false, false, false, false), (401, false, false, true, false),
            (429, false, false, true, false), (503, false, false, true, false),
            (422, false, false, true, true), (200, false, false, true, true),
            (200, true, false, true, true), (200, true, true, true, false),
        ] {
            let body = if partial { sse(&[delta.clone(), error.clone()]) }
                else if streaming { sse(std::slice::from_ref(&error)) }
                else if status == 422 { "reasoning_effort is not supported by this model".to_owned() }
                else { error.to_string() };
            let (base, worker) = mock_server(move |listener, mut conn| {
                let (_, bytes) = read_request(&mut conn);
                assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap().get("reasoning_effort").is_some(), with_effort);
                let ct = if streaming { "text/event-stream" } else { "application/json" };
                write!(conn,"HTTP/1.1 {status} Reply\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                drop(conn);
                if retry {
                    let mut conn = accept_mock_peer(&listener);
                    let (_, bytes) = read_request(&mut conn);
                    assert!(serde_json::from_slice::<Value>(&bytes).unwrap().get("reasoning_effort").is_none());
                    let body = json!({"error":{"code":"unsupported_parameter","param":"reasoning_effort"}}).to_string();
                    write!(conn,"HTTP/1.1 400 Error\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                }
                thread::sleep(Duration::from_millis(80));
                assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
            });
            let mut settings = compatible_settings(&base, 3);
            settings.effort = with_effort.then(|| "low".to_owned());
            let mut usage = RequestUsage::default();
            let mut preview = String::new();
            let result = loopback_client().generate_with_media_with_usage(
                &settings, Some("synthetic"), probe_request(), &[], |s| preview.push_str(s), &mut usage,
            ).await;
            worker.join().unwrap();
            assert!(result.is_err());
            if retry { assert_eq!(result, Err(Error::BadRequest)); }
            assert_eq!(usage.reasoning_fallback, retry);
            assert_eq!(preview, if partial { "partial" } else { "" });
        }
    }

    #[tokio::test]
    async fn openrouter_agent_reasoning_only_changes_draft_requests() {
        use crate::modules::workflow::{
            author_for, AuthorDiagnostics, AuthorPurpose, AuthorRequest, Requirements,
        };
        let client = loopback_client();
        let request = AuthorRequest {
            instruction: "Create a workflow".into(), turn: 1, draft: None, recent: vec![],
            input_modalities: vec![], input_source: None,
        };
        let mut config = json!({"provider":"openrouter","model":"z-ai/glm-5.3-flash",
            "model_reasoning_effort":"high"});
        for (purpose, level, expected) in [
            (AuthorPurpose::Draft, None, None),
            (AuthorPurpose::Draft, Some("inherit"), Some("high")),
            (AuthorPurpose::Draft, Some("low"), Some("low")),
            (AuthorPurpose::SuggestTestExpectation, Some("low"), Some("high")),
            (AuthorPurpose::Draft, Some("max"), Some("max")),
            (AuthorPurpose::Draft, Some("default"), None),
        ] {
            if let Some(level) = level {
                config["workflow_agent_reasoning_effort"] = json!(level);
            }
            let mut settings = Settings::parse(&config).unwrap();
            let (base, worker) = mock_server(move |_, mut conn| {
                let (_, body) = read_request(&mut conn);
                let payload: Value = serde_json::from_slice(&body).unwrap();
                if let Some(effort) = expected {
                    assert_eq!(payload["reasoning"], json!({"effort":effort,"exclude":true}));
                } else {
                    assert!(payload.get("reasoning").is_none());
                }
                let action = json!({"kind":"finish","message":"Ready","definition":"","scripts":[],"arguments":""});
                let reply = json!({"choices":[{"index":0,"finish_reason":"stop",
                    "message":{"role":"assistant","content":action.to_string()}}]}).to_string();
                write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reply}", reply.len()).unwrap();
            });
            settings.base_url = base;
            let reply = author_for(
                purpose, &client, &settings, Some("synthetic"), &request, &[],
                &Requirements::new(), &json!({}), &mut AuthorDiagnostics::default(),
            ).await;
            worker.join().unwrap();
            reply.unwrap();
            assert_eq!(settings.effort.as_deref(), Some("high"));
        }
        for invalid in ["none", "medium", "minimal", "xhigh", "ultra", "unknown"] {
            config["workflow_agent_reasoning_effort"] = json!(invalid);
            assert!(Settings::parse(&config).is_none());
        }
    }

    #[test]
    fn effort_overrides_use_each_protocol_and_can_restore_provider_defaults() {
        for (provider, path) in [
            ("openai_api", "/reasoning/effort"), ("openai_chatgpt", "/reasoning/effort"),
            ("openrouter", "/reasoning/effort"), ("openai_compatible", "/reasoning_effort"),
            ("anthropic", "/output_config/effort"),
        ] {
            let mut config = json!({"provider":provider,"model":"synthetic",
                "workflow_agent_reasoning_effort":"low"});
            if provider == "openai_compatible" {
                config["base_url"] = json!("http://127.0.0.1:8000/v1");
            }
            let mut settings = Settings::parse(&config).unwrap();
            let level = settings.workflow_agent_effort.take().unwrap();
            settings.apply_effort(Some(&level));
            let payload = request(&settings, probe_request()).1;
            assert_eq!(payload.pointer(path).unwrap(), "low");
            if provider == "anthropic" {
                assert_eq!(payload["thinking"]["type"], "adaptive");
                settings.model = "claude-sonnet-4-5".into();
                settings.max_tokens = 4096;
                let legacy = request(&settings, probe_request()).1;
                assert_eq!(legacy["thinking"], json!({"type":"enabled","budget_tokens":1024}));
                assert!(legacy.get("output_config").is_none());
            }
            settings.apply_effort(Some(&"default".to_owned().try_into().unwrap()));
            let payload = request(&settings, probe_request()).1;
            for key in ["reasoning", "reasoning_effort", "thinking", "output_config"] {
                assert!(payload.get(key).is_none());
            }
            config["workflow_agent_reasoning_effort"] = json!("invalid");
            assert!(Settings::parse(&config).is_none());
        }
    }

    #[test]
    fn anthropic_thinking_never_enters_visible_text() {
        let response = json!({"type":"message","role":"assistant","stop_reason":"end_turn",
            "content":[{"type":"thinking","thinking":"private"},{"type":"redacted_thinking","data":"hidden"},
            {"type":"text","text":"visible"}]});
        assert_eq!(parse_completion(&response, "anthropic").as_deref(), Some("visible"));
        let mut messages = MessagesStream::default();
        let mut visible = String::new();
        for event in [
            json!({"type":"message_start","message":{"type":"message","role":"assistant","content":[]}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking"}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"private"}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"hidden"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":"visible"}}),
            json!({"type":"content_block_stop","index":1}),
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"}}),
        ] {
            assert!(messages.event(event, &mut |s| visible.push_str(s)).unwrap().is_none());
        }
        assert_eq!(visible, "visible");
        assert_eq!(messages.event(json!({"type":"message_stop"}), &mut |_| {}).unwrap().as_deref(), Some("visible"));
    }

    #[tokio::test]
    async fn only_draft_generation_can_read_large_responses_on_the_shared_client() {
        use crate::modules::workflow::{
            author_for, AuthorDiagnostics, AuthorError, AuthorKind, AuthorPurpose, AuthorRequest,
            Requirements,
        };

        let client = loopback_client();
        let request = AuthorRequest {
            instruction: "Create a workflow".into(), turn: 1, draft: None, recent: vec![],
            input_modalities: vec![], input_source: None,
        };
        let action = json!({"kind":"finish","message":"Ready","definition":"","scripts":[],"arguments":""}).to_string();
        let stream = sse(&[json!({"choices":[{"index":0,"finish_reason":"stop",
            "delta":{"content":action}}]})]) + "data: [DONE]\r\n\r\n";
        let json = json!({"choices":[{"index":0,"finish_reason":"stop",
            "message":{"role":"assistant","content":action}}]}).to_string();
        let mib = 1024 * 1024;
        for (streaming, size, purpose, accepted) in [
            (true, 32 * mib, AuthorPurpose::Draft, true),
            (true, 32 * mib + 1, AuthorPurpose::Draft, false),
            (false, 2 * mib + 1, AuthorPurpose::Draft, true),
            (false, 2 * mib + 1, AuthorPurpose::SuggestTestExpectation, false),
            (true, 2 * mib, AuthorPurpose::SuggestTestExpectation, true),
            (true, 2 * mib + 1, AuthorPurpose::SuggestTestExpectation, false),
        ] {
            let body = if streaming { stream.clone() } else { json.clone() };
            let (base, worker) = mock_server(move |_, mut conn| {
                let _ = read_request(&mut conn);
                let ct = if streaming { "text/event-stream" } else { "application/json" };
                write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n").unwrap();
                let mut padding = size - body.len();
                if streaming {
                    // Keep the action small while the stream crosses multiple read boundaries.
                    let comment = ":".to_owned() + &"x".repeat(8190) + "\n";
                    while padding >= comment.len() + 2 {
                        conn.write_all(comment.as_bytes()).unwrap();
                        padding -= comment.len();
                    }
                    write!(conn, ":{}\n", "x".repeat(padding - 2)).unwrap();
                } else {
                    conn.write_all(&vec![b' '; padding]).unwrap();
                }
                conn.write_all(body.as_bytes()).unwrap();
            });
            let settings = compatible_settings(&base, 5);
            let reply = author_for(
                purpose, &client, &settings, Some("synthetic"), &request, &[],
                &Requirements::new(), &json!({}), &mut AuthorDiagnostics::default(),
            ).await;
            worker.join().unwrap();
            if accepted {
                assert_eq!(reply.unwrap().kind, AuthorKind::Finish);
            } else {
                assert!(matches!(reply, Err(AuthorError::Provider(Error::Output))));
            }
        }

        // A subsequent ordinary model call on this client still has the standard cap.
        let (base, worker) = mock_server(move |_, mut conn| {
            let _ = read_request(&mut conn);
            write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", 2 * mib + 1).unwrap();
            conn.write_all(&vec![b' '; 2 * mib + 1 - json.len()]).unwrap();
            conn.write_all(json.as_bytes()).unwrap();
        });
        assert_eq!(probe(&client, &compatible_settings(&base, 5), "synthetic", |_| {}).await, Err(Error::Output));
        worker.join().unwrap();
    }

    #[tokio::test]
    async fn a_draft_can_outlast_the_configured_timeout_without_changing_settings() {
        use crate::modules::workflow::{author, AuthorKind, AuthorRequest, Requirements};

        let (base, worker) = mock_server(|_, mut conn| {
            let _ = read_request(&mut conn);
            conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
            thread::sleep(Duration::from_millis(1100));
            let action = json!({"kind":"finish","message":"Done","definition":"","scripts":[],"arguments":""});
            let frame = json!({"choices":[{"index":0,"finish_reason":"stop","delta":{"content":action.to_string()}}]});
            write!(conn, "data: {frame}\n\ndata: [DONE]\n\n").unwrap();
        });
        let settings = compatible_settings(&base, 1);
        let request = AuthorRequest {
            instruction: "Create a workflow".into(), turn: 1, draft: None, recent: vec![],
            input_modalities: vec![], input_source: None,
        };
        let reply = author(&loopback_client(), &settings, Some("synthetic"), &request, &[],
            &Requirements::new(), &json!({})).await.unwrap();
        worker.join().unwrap();
        assert_eq!(reply.kind, AuthorKind::Finish);
        assert_eq!(RequestLimits::WORKFLOW_DRAFT.timeout, Duration::from_secs(600));
        assert_eq!(settings.timeout, 1);
    }

    #[tokio::test]
    async fn author_never_applies_or_repairs_a_provider_interruption() {
        use crate::modules::workflow::{
            author_with_diagnostics, AuthorDiagnostics, AuthorError, AuthorRequest, Requirements,
        };

        // Even a syntactically valid action must be discarded on an unsuccessful finish.
        let reply = json!({"kind":"finish","message":"private-marker","definition":{},
            "scripts":[],"arguments":{}})
        .to_string();
        let counts = json!({"prompt_tokens":125,"completion_tokens":4096,
            "private":"private-marker","total_tokens":4221});
        let first = json!({"choices":[{"index":0,"delta":{"content":reply}}]});
        let usage = json!({"choices":[],"usage":counts});
        let message = json!({"role":"assistant","content":reply});
        for (streaming, reason, expected) in [
            (true, "length", Error::OutputLimit),
            (false, "length", Error::OutputLimit),
            (true, "tool_calls", Error::UnexpectedTool),
            (false, "tool_calls", Error::UnexpectedTool),
            (true, "stop", Error::Incomplete), // No [DONE], even though usage equals the limit.
        ] {
            let (content_type, body) = if streaming {
                let last = json!({"choices":[{"index":0,"delta":{},"finish_reason":reason}]});
                let mut body = sse(&[first.clone(), last, usage.clone()]);
                if reason != "stop" {
                    body.push_str("data: [DONE]\n\n");
                }
                ("text/event-stream", body)
            } else {
                (
                    "application/json",
                    json!({"choices":[{"finish_reason":reason,"message":message}],
                    "usage":counts})
                    .to_string(),
                )
            };
            let (base, server) = mock_server(move |_, mut conn| {
                let (_, sent) = read_request(&mut conn);
                let payload: Value = serde_json::from_slice(&sent).unwrap();
                assert_eq!(payload["max_tokens"], 4096);
                write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            });
            let mut settings = compatible_settings(&base, 3);
            settings.provider = "openrouter".into();
            settings.max_tokens = 4096;
            let mut diagnostics = AuthorDiagnostics::default();
            let request = AuthorRequest {
                instruction: "Create a text workflow.".into(),
                turn: 1,
                draft: None,
                input_modalities: vec![],
                input_source: None,
                recent: vec![],
            };
            let error = author_with_diagnostics(
                &loopback_client(),
                &settings,
                Some("synthetic"),
                &request,
                &[],
                &Requirements::new(),
                &json!({}),
                &mut diagnostics,
            )
            .await
            .err()
            .unwrap();
            server.join().unwrap();
            assert!(
                matches!(error, AuthorError::Provider(e) if e == expected),
                "{streaming} {reason}"
            );
            let data = json!(diagnostics);
            assert_eq!(data["max_output_tokens"], 4096);
            assert_eq!(data["input_tokens"], 125);
            assert_eq!(data["output_tokens"], 4096);
            assert!(!data.to_string().contains("private-marker"));
        }
    }

    #[tokio::test]
    async fn responses_and_messages_preserve_only_observed_usage_and_end_reasons() {
        let usage = json!({"input_tokens":42,"output_tokens":30});
        let incomplete = json!({"status":"incomplete",
            "incomplete_details":{"reason":"max_output_tokens"},"usage":usage});
        let start = json!({"type":"message_start","message":{"type":"message","role":"assistant",
            "content":[],"usage":{"input_tokens":42,"output_tokens":1}}});
        for (provider, ct, body, expected) in [
            (
                "openai_api",
                "application/json",
                incomplete.to_string(),
                Error::OutputLimit,
            ),
            (
                "openai_api",
                "text/event-stream",
                sse(&[json!({"type":"response.incomplete",
                "response":incomplete})]),
                Error::OutputLimit,
            ),
            (
                "openai_api",
                "application/json",
                json!({"status":"completed","usage":usage,
                "output":[{"type":"function_call"}]})
                .to_string(),
                Error::UnexpectedTool,
            ),
            (
                "anthropic",
                "application/json",
                json!({"type":"message","role":"assistant",
                "content":[],"stop_reason":"max_tokens","usage":usage})
                .to_string(),
                Error::OutputLimit,
            ),
            (
                "anthropic",
                "text/event-stream",
                sse(&[
                    start.clone(),
                    json!({"type":"message_delta",
                "delta":{"stop_reason":"max_tokens"},"usage":{"output_tokens":30}}),
                ]),
                Error::OutputLimit,
            ),
            (
                "anthropic",
                "text/event-stream",
                sse(&[
                    start,
                    json!({"type":"message_delta",
                "delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":30}}),
                ]),
                Error::UnexpectedTool,
            ),
        ] {
            let (base, server) = mock_server(move |_, mut conn| {
                let _ = read_request(&mut conn);
                write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            });
            let mut settings = compatible_settings(&base, 3);
            settings.provider = provider.into();
            let mut counts = RequestUsage::default();
            let result = loopback_client()
                .completed_text_with_usage(
                    &settings,
                    Some("synthetic"),
                    probe_request(),
                    &[],
                    |_| {},
                    &mut counts,
                    RequestLimits::standard(&settings),
                )
                .await;
            server.join().unwrap();
            assert_eq!(result, Err(expected), "{provider} {ct}");
            assert_eq!(
                counts,
                RequestUsage {
                    max_output_tokens: Some(settings.max_tokens),
                    input_tokens: Some(42),
                    output_tokens: Some(30),
                    reasoning_fallback: false,
                }
            );
        }
    }

    #[tokio::test]
    async fn every_provider_delivers_text_before_its_terminal_event() {
        const FIRST: &str = r#"{"text":"I have"#;
        const LAST: &str = r#" a question."}"#;
        let item = response_item("I have a question.");
        let responses = (
            sse(&[
                json!({"type":"response.created","response":{"id":"resp","output":[]}}),
                json!({"type":"response.output_item.added","output_index":0,"item":item}),
                json!({"type":"response.output_text.delta","output_index":0,"item_id":"msg","delta":FIRST}),
            ]),
            sse(&[
                json!({"type":"response.output_text.delta","output_index":0,"item_id":"msg","delta":LAST}),
                json!({"type":"response.output_item.done","output_index":0,"item":item}),
                json!({"type":"response.completed","response":{"id":"resp","status":"completed","output":[]}}),
            ]),
        );
        let chat = (
            sse(&[
                json!({"choices":[{"index":0,"delta":{"role":"assistant","content":""}}]}),
                json!({"choices":[{"index":0,"delta":{"reasoning":"private reasoning"}}]}),
                json!({"choices":[{"index":0,"delta":{"content":FIRST}}]}),
            ]),
            sse(&[
                json!({"choices":[{"index":0,"delta":{"content":LAST},"finish_reason":"stop"}]}),
                json!({"choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":"stop"}],"usage":{}}),
            ]) + "data: [DONE]\r\n\r\n",
        );
        let messages = (
            sse(&[
                json!({"type":"message_start","message":{"type":"message","role":"assistant","content":[]}}),
                json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":FIRST}}),
            ]),
            sse(&[
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":LAST}}),
                json!({"type":"content_block_stop","index":0}),
                json!({"type":"message_delta","delta":{"stop_reason":"end_turn"}}),
                json!({"type":"message_stop"}),
            ]),
        );
        let client = Client::builder().no_proxy().build().unwrap();
        for (provider, (first, last)) in [
            ("openai_chatgpt", responses.clone()),
            ("openai_api", responses),
            ("openrouter", chat.clone()),
            ("openai_compatible", chat),
            ("anthropic", messages),
        ] {
            let (ack, preview_arrived) = mpsc::channel();
            let (base, worker) = mock_server(move |_, mut conn| {
                let _ = read_request(&mut conn);
                write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nConnection: close\r\n\r\n: queued\r\n\r\n{first}").unwrap();
                preview_arrived
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap();
                conn.write_all(last.as_bytes()).unwrap();
            });
            let response = client.get(base).send().await.unwrap();
            let mut raw = String::new();
            let result = read_provider_response(response, provider, &mut |text| {
                if text == FIRST {
                    ack.send(()).unwrap();
                }
                raw.push_str(text);
            }, &mut ResponseMetadata::default(), STANDARD_RESPONSE_BYTES)
            .await;
            worker.join().unwrap();
            assert_eq!(
                result,
                Ok(json!({"text":"I have a question."}).to_string()),
                "{provider}"
            );
            assert_eq!(raw, format!("{FIRST}{LAST}"), "{provider}");
        }
    }

    #[test]
    fn chat_and_messages_reject_non_successful_stream_endings() {
        let mut chat = ProviderStream::Chat(ChatStream::default());
        let mut no_preview = |_: &str| {};
        let mut metadata = ResponseMetadata::default();
        assert_eq!(
            chat.event("[DONE]", &mut no_preview, &mut metadata),
            Err(Error::Incomplete)
        );
        assert_eq!(
            chat.event(
                r#"{"choices":[{"index":0,"delta":{},"finish_reason":"length"}],"usage":{"completion_tokens":98}}"#,
                &mut no_preview, &mut metadata
            ),
            Err(Error::OutputLimit)
        );
        assert_eq!(
            chat.event(r#"{"error":{"code":502},"choices":[{"index":0,"delta":{},"finish_reason":"error"}]}"#, &mut no_preview, &mut metadata),
            Err(Error::Request)
        );
        let mut messages = ProviderStream::Messages(MessagesStream::default());
        assert_eq!(
            messages.event(r#"{"type":"message_stop"}"#, &mut no_preview, &mut metadata),
            Err(Error::Output)
        );
        assert_eq!(
            messages.event(
                r#"{"type":"error","error":{"type":"overloaded_error"}}"#,
                &mut no_preview,
                &mut metadata
            ),
            Err(Error::Request)
        );
    }

    #[test]
    fn preserves_provider_protocols_without_including_credentials_in_payloads() {
        for (provider, path, user) in [
            ("openai_chatgpt", "/responses", "/input/0"),
            ("openai_api", "/responses", "/input/0"),
            ("openrouter", "/chat/completions", "/messages/1"),
            ("openai_compatible", "/chat/completions", "/messages/1"),
            ("anthropic", "/messages", "/messages/0"),
        ] {
            let mut input =
                json!({"provider":provider,"model":"synthetic","model_reasoning_effort":"none"});
            if provider == "openai_compatible" {
                input["base_url"] = json!("http://127.0.0.1:8000/v1");
                input["response_format"] = json!("json_schema");
            }
            let settings = Settings::parse(&input).unwrap();
            let (endpoint, payload) = request(&settings, probe_request());
            assert!(endpoint.ends_with(path));
            assert_eq!(payload["stream"], true);
            let message = payload.pointer(user).unwrap();
            let wrapped: Value =
                serde_json::from_str(message["content"].as_str().unwrap()).unwrap();
            assert_eq!(message["role"], "user");
            assert_eq!(wrapped["text"], "I has a question.");
            assert!(payload.get("tools").is_none());
            if path == "/responses" {
                assert_eq!(payload["store"], false);
            }
            let text = json!({"text":"I have a question."}).to_string();
            let result = match path {
                "/responses" => {
                    json!({"status":"completed","output":[response_item("I have a question.")]})
                }
                "/messages" => {
                    json!({"type":"message","role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":text}]})
                }
                _ => {
                    json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":text}}]})
                }
            };
            assert_eq!(
                parse_completion(&result, provider),
                Some(json!({"text":"I have a question."}).to_string())
            );
        }
    }

    #[test]
    fn stream_requires_a_matching_terminal_event_and_completed_items() {
        let mut stream = EventStream::default();
        let item = response_item("Synthetic draft.");
        let created = json!({"type":"response.created","response":{"id":"resp"}});
        let added = json!({"type":"response.output_item.added","output_index":0,"item":item});
        let done = json!({"type":"response.output_item.done","output_index":0,"item":item});
        let complete = json!({"type":"response.completed","response":{"id":"resp","status":"completed","output":[]}});
        let mut event = |value| stream.event(value, &mut |_| {});
        assert_eq!(event(created), Ok(None));
        assert_eq!(event(added), Ok(None));
        assert_eq!(event(complete.clone()), Err(Error::Output));
        assert_eq!(event(done.clone()), Ok(None));
        assert_eq!(event(done), Err(Error::Output));
        let mut wrong = complete.clone();
        wrong["response"]["id"] = json!("different");
        assert_eq!(event(wrong), Err(Error::Output));
        assert_eq!(
            event(complete),
            Ok(Some(json!({"text":"Synthetic draft."}).to_string()))
        );
    }

    #[tokio::test]
    async fn request_uses_verified_loopback_and_never_follows_a_redirect() {
        let (base, worker) = mock_server(|listener, mut conn| {
            let (headers, _) = read_request(&mut conn);
            assert!(headers.starts_with("POST /v1/chat/completions "));
            assert!(headers
                .to_ascii_lowercase()
                .contains("authorization: bearer synthetic"));
            let address = listener.local_addr().unwrap();
            let response = format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{address}/redirected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            conn.write_all(response.as_bytes()).unwrap();
        });
        let client = Client(Client::builder().no_proxy().build().unwrap());
        let settings = compatible_settings(&base, 3);
        assert_eq!(
            probe(&client, &settings, "synthetic", |_| {}).await,
            Err(Error::Request)
        );
        worker.join().unwrap();
    }

    #[tokio::test]
    async fn provider_http_failures_preserve_connection_diagnostics() {
        let client = Client(Client::builder().no_proxy().build().unwrap());
        for (status, expected) in [
            (400, Error::BadRequest),
            (401, Error::Authorization),
            (403, Error::AccessDenied),
            (404, Error::NotFound),
            (429, Error::RateLimited),
            (503, Error::ServiceUnavailable),
        ] {
            let (base, worker) = mock_server(move |_, mut conn| {
                let _ = read_request(&mut conn);
                write!(
                    conn,
                    "HTTP/1.1 {status} Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            });
            let result = probe(&client, &compatible_settings(&base, 3), "synthetic", |_| {}).await;
            worker.join().unwrap();
            assert_eq!(result, Err(expected), "HTTP {status}");
        }
    }

    #[tokio::test]
    async fn loopback_sends_a_structured_request_without_the_credential() {
        let (base, worker) = mock_server(|_, mut conn| {
            let (headers, body) = read_request(&mut conn);
            assert!(headers
                .to_ascii_lowercase()
                .contains("authorization: bearer synthetic-test-bearer\r\n"));
            let body = std::str::from_utf8(&body).unwrap();
            assert!(!body.contains("synthetic-test-bearer"));
            let payload: Value = serde_json::from_str(body).unwrap();
            let wrapped: Value =
                serde_json::from_str(payload["messages"][1]["content"].as_str().unwrap()).unwrap();
            let text = wrapped["text"].as_str().unwrap().replace("I has", "I have");
            let completion =
                json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant",
                "content":json!({"text":text}).to_string()}}]})
                .to_string();
            write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{completion}", completion.len()).unwrap();
        });
        let client = Client(Client::builder().no_proxy().build().unwrap());
        let result = probe(
            &client,
            &compatible_settings(&base, 3),
            "synthetic-test-bearer",
            |_| {},
        )
        .await;
        worker.join().unwrap();
        assert_eq!(result, Ok(json!({"text":"I have a question."})));
    }

    #[tokio::test]
    async fn chat_preview_does_not_become_a_result_without_the_done_frame() {
        let client = Client(Client::builder().no_proxy().build().unwrap());
        for completed in [true, false] {
            let (ack, preview_arrived) = mpsc::channel();
            let (base, worker) = mock_server(move |_, mut conn| {
                let (headers, body) = read_request(&mut conn);
                assert!(headers
                    .to_ascii_lowercase()
                    .contains("accept: text/event-stream"));
                let body: Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(body["stream"], true);
                let wrapped: Value =
                    serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
                let draft = wrapped["text"].as_str().unwrap();
                let tail = draft.strip_prefix("I has").unwrap();
                let raw = json!({"text":format!("I have{tail}")}).to_string();
                let (first, last) = raw.split_at(raw.find("I have").unwrap() + "I have".len());
                let first = sse(&[json!({"choices":[{"index":0,"delta":{"content":first}}]})]);
                write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{first}").unwrap();
                preview_arrived
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap();
                let end = sse(&[
                    json!({"choices":[{"index":0,"delta":{"content":last},"finish_reason":"stop"}]}),
                ]);
                conn.write_all(end.as_bytes()).unwrap();
                if completed {
                    conn.write_all(b"data: [DONE]\r\n\r\n").unwrap();
                }
            });
            let mut first = true;
            let result = probe(
                &client,
                &compatible_settings(&base, 3),
                "synthetic",
                |preview| {
                    if first {
                        assert_eq!(preview, r#"{"text":"I have"#);
                        ack.send(()).unwrap();
                        first = false;
                    }
                },
            )
            .await;
            worker.join().unwrap();
            if completed {
                assert_eq!(result, Ok(json!({"text":"I have a question."})));
            } else {
                assert_eq!(result, Err(Error::Incomplete));
            }
        }
    }

    #[tokio::test]
    async fn chatgpt_without_content_type_requires_a_complete_sse_response() {
        let revision = "I have a question.";
        let created = json!({"type":"response.created","response":{"id":"resp",
            "status":"in_progress","output":[]}});
        let started = format!("\r\n: keepalive\r\n\r\ndata: {created}\r\n\r\n");
        let complete = json!({"type":"response.completed","response":{"id":"resp",
            "status":"completed","output":[response_item(revision)]}});
        let complete_stream = format!("{started}data: {complete}\r\n\r\n");
        let client = Client::builder().no_proxy().build().unwrap();
        for (case, header, body, expected) in [
            (
                "complete",
                "",
                complete_stream.clone(),
                Ok("I have a question."),
            ),
            (
                "missing completion",
                "",
                started.clone(),
                Err(Error::Incomplete),
            ),
            (
                "unfinished SSE frame",
                "",
                format!("{started}data: {complete}\r\n"),
                Err(Error::Incomplete),
            ),
            (
                "unframed JSON",
                "",
                complete.to_string(),
                Err(Error::Incomplete),
            ),
            (
                "explicit incompatible type",
                "Content-Type: application/json\r\n",
                complete_stream.clone(),
                Err(Error::Output),
            ),
            (
                "explicit empty type",
                "Content-Type:\r\n",
                complete_stream,
                Err(Error::Output),
            ),
        ] {
            let (base, worker) = mock_server(move |_, mut conn| {
                let _ = read_request(&mut conn);
                write!(conn, "HTTP/1.1 200 OK\r\n{header}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            });
            let response = client.get(base).send().await.unwrap();
            let result = read_provider_response(response, "openai_chatgpt", &mut |_| {}, &mut ResponseMetadata::default(), STANDARD_RESPONSE_BYTES)
                .await
                .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|_| Error::Output))
                .and_then(|value| {
                    value["text"]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or(Error::Output)
                });
            worker.join().unwrap();
            assert_eq!(result.as_deref(), expected.as_deref(), "{case}");
        }
    }

    #[tokio::test]
    async fn completed_stream_returns_while_connection_is_open() {
        let (release, keep_open) = mpsc::channel();
        let (base, worker) = mock_server(move |_, mut conn| {
            let _ = read_request(&mut conn);
            let complete = json!({"type":"response.completed","response":{"status":"completed",
                "output":[response_item("Synthetic revision.")]}});
            write!(
                conn,
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\ndata: {complete}\r\n\r\n"
            )
            .unwrap();
            keep_open.recv_timeout(Duration::from_secs(3)).unwrap();
        });
        let response = Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(base)
            .send()
            .await
            .unwrap();
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            read_provider_response(
                response,
                "openai_chatgpt",
                &mut |_| {},
                &mut ResponseMetadata::default(),
                STANDARD_RESPONSE_BYTES,
            ),
        )
        .await;
        release.send(()).unwrap();
        worker.join().unwrap();
        assert_eq!(result.unwrap(), Ok(json!({"text":"Synthetic revision."}).to_string()));
    }

    #[tokio::test]
    async fn configured_deadline_distinguishes_waiting_for_headers_and_body() {
        let client = Client(Client::builder().no_proxy().build().unwrap());
        for (send_headers, expected) in [(false, Error::Timeout), (true, Error::ResponseTimeout)] {
            let (release, keep_open) = mpsc::channel();
            let (base, worker) = mock_server(move |_, mut conn| {
                let _ = read_request(&mut conn);
                if send_headers {
                    conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{")
                        .unwrap();
                }
                keep_open.recv_timeout(Duration::from_secs(3)).unwrap();
            });
            let result = probe(&client, &compatible_settings(&base, 1), "synthetic", |_| {}).await;
            release.send(()).unwrap();
            worker.join().unwrap();
            assert_eq!(result, Err(expected));
        }
    }

    #[test]
    fn tool_calls_refusals_and_truncation_are_not_chat_revisions() {
        let message = json!({"role":"assistant","content":"{\"text\":\"Synthetic revision.\"}"});
        for stop in ["length", "tool_calls"] {
            let response = json!({"choices":[{"finish_reason":stop,"message":message}]});
            assert!(parse_completion(&response, "openai_compatible").is_none());
        }
        for (field, value) in [
            ("refusal", json!("synthetic refusal")),
            ("tool_calls", json!([{}])),
        ] {
            let mut message = message.clone();
            message[field] = value;
            let response = json!({"choices":[{"finish_reason":"stop","message":message}]});
            assert!(parse_completion(&response, "openai_compatible").is_none());
        }
    }
}
