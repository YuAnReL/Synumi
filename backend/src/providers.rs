use crate::{refinement, valid_key, Refinement, Settings};
use reqwest::{header::CONTENT_TYPE, Response};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env,
    time::{Duration, Instant},
};

const LIMIT: usize = 2 * 1024 * 1024;
const PREVIEW_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidDraft,
    Authorization,
    AccessDenied,
    BadRequest,
    NotFound,
    RateLimited,
    ServiceUnavailable,
    Timeout,
    Request,
    Output,
}

pub struct Client(reqwest::Client);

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

    pub async fn refine(
        &self,
        settings: &Settings,
        secret: Option<&str>,
        draft: &str,
        options: &Value,
    ) -> Result<String, Error> {
        self.refine_streaming(settings, secret, draft, options, |_| {})
            .await
    }

    pub async fn refine_streaming(
        &self,
        settings: &Settings,
        secret: Option<&str>,
        draft: &str,
        options: &Value,
        mut on_preview: impl FnMut(String) + Send,
    ) -> Result<String, Error> {
        let draft = Refinement::prepare(draft, options).ok_or(Error::InvalidDraft)?;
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
        let budget = Duration::from_secs(settings.timeout);
        let mut partial = String::new();
        let mut shown = String::new();
        let mut last_update: Option<Instant> = None;
        let mut on_text = |delta: &str| {
            if delta.is_empty() {
                return;
            }
            partial.push_str(delta);
            let now = Instant::now();
            if last_update.is_some_and(|last| now - last < PREVIEW_INTERVAL) {
                return;
            }
            let preview = draft.preview(&partial);
            if preview.is_some() || partial.len() > 256 {
                last_update = Some(now);
            }
            if let Some(preview) = preview.filter(|preview| *preview != shown) {
                shown.clone_from(&preview);
                on_preview(preview);
            }
        };
        tokio::time::timeout(budget, self.send(settings, key, &draft, &mut on_text))
            .await
            .map_err(|_| Error::Timeout)?
            .and_then(|value| draft.finish(value).ok_or(Error::Output))
    }

    async fn send(
        &self,
        settings: &Settings,
        key: &str,
        draft: &Refinement<'_>,
        on_text: &mut impl FnMut(&str),
    ) -> Result<Value, Error> {
        let (endpoint, payload) = request(settings, draft);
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
        let response = request.send().await.map_err(request_error)?;
        match response.status().as_u16() {
            200..=299 => {}
            400 | 422 => return Err(Error::BadRequest),
            401 => return Err(Error::Authorization),
            403 => return Err(Error::AccessDenied),
            404 => return Err(Error::NotFound),
            429 => return Err(Error::RateLimited),
            500..=599 => return Err(Error::ServiceUnavailable),
            _ => return Err(Error::Request),
        }
        read_provider_response(response, &settings.provider, on_text).await
    }
}

async fn read_provider_response(
    response: Response,
    provider: &str,
    on_text: &mut impl FnMut(&str),
) -> Result<Value, Error> {
    let content_type_header = response.headers().get(CONTENT_TYPE);
    let content_type = content_type_header
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase());
    if content_type.as_deref() == Some("text/event-stream")
        || (provider == "openai_chatgpt"
            && (content_type_header.is_none() || content_type.as_deref() == Some("text/plain")))
    {
        return read_event_stream(response, provider, on_text).await;
    }
    if provider == "openai_chatgpt" || content_type.as_deref() != Some("application/json") {
        return Err(Error::Output);
    }
    let result = read_json(response).await?;
    parse_completion(&result, provider).ok_or(Error::Output)
}

fn request(settings: &Settings, draft: &Refinement<'_>) -> (String, Value) {
    let model = &settings.model;
    let maximum = settings.max_tokens;
    let instructions = &draft.instructions;
    let mut content = json!({"draft": draft.masked});
    if let Some(style) = &draft.custom_style {
        content["custom_style"] = json!(style);
    }
    let user = json!({"role":"user", "content": content.to_string()});
    let schema = json!({"name":"word_refiner", "strict":true,"schema":refinement::schema()});
    let (path, mut payload) = match settings.provider.as_str() {
        "openai_chatgpt" | "openai_api" => {
            let account = settings.provider == "openai_chatgpt";
            let mut format = schema;
            format["type"] = json!("json_schema");
            let mut payload = json!({"model":model,"instructions":instructions,"input":[user],
                "store":false,"stream":true,"text":{"format":format}});
            if account {
                payload["reasoning"] =
                    json!({"effort":settings.effort.as_deref().unwrap_or("none")});
                return ("https://api.openai.com/v1/responses".into(), payload);
            }
            payload["max_output_tokens"] = json!(maximum);
            if let Some(effort) = &settings.effort {
                payload["reasoning"] = json!({"effort":effort});
            }
            ("/responses", payload)
        }
        "anthropic" => (
            "/messages",
            json!({"model":model,"system":instructions,"messages":[user],"max_tokens":maximum}),
        ),
        _ => {
            let mut payload = json!({"model":model,"messages":[{"role":"system","content":instructions},user],
                "max_tokens":maximum});
            match settings.format.as_str() {
                "json_schema" => {
                    payload["response_format"] = json!({"type":"json_schema","json_schema":schema})
                }
                "json_object" => payload["response_format"] = json!({"type":"json_object"}),
                _ => {}
            }
            if let Some(effort) = &settings.effort {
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
    (format!("{}{path}", settings.base_url), payload)
}

fn request_error(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Request
    }
}

fn check_size(current: usize, added: usize) -> Result<(), Error> {
    if added > LIMIT.saturating_sub(current) {
        return Err(Error::Output);
    }
    Ok(())
}

async fn read_json(mut response: Response) -> Result<Value, Error> {
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(request_error)? {
        check_size(data.len(), chunk.len())?;
        data.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&data).map_err(|_| Error::Output)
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

fn content(parts: &Value, kind: &str) -> Option<String> {
    let parts = parts.as_array()?;
    if parts.is_empty() {
        return None;
    }
    let mut text = String::new();
    for part in parts {
        if part["type"] != kind {
            return None;
        }
        text.push_str(part["text"].as_str()?);
    }
    Some(text)
}

fn parse_completion(response: &Value, provider: &str) -> Option<Value> {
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
            serde_json::from_str(&message?).ok()
        }
        "anthropic" => {
            if response["type"] != "message"
                || response["role"] != "assistant"
                || response["stop_reason"] != "end_turn"
                || truthy(&response["stop_details"])
            {
                return None;
            }
            serde_json::from_str(&content(&response["content"], "text")?).ok()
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
            serde_json::from_str(message["content"].as_str()?).ok()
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
    ) -> Result<Option<Value>, Error> {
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
                "error"
                | "response.failed"
                | "response.incomplete"
                | "response.refusal.delta"
                | "response.refusal.done",
            ) => return Err(Error::Request),
            _ => {}
        }
        Ok(None)
    }

    fn complete(&self, mut response: Value) -> Result<Value, Error> {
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
            return Err(Error::Request);
        }
        let choices = event["choices"].as_array().ok_or(Error::Output)?;
        if choices.is_empty() {
            return Ok(());
        }
        let [choice] = choices.as_slice() else {
            return Err(Error::Output);
        };
        let delta = &choice["delta"];
        if choice["index"].as_u64() != Some(0)
            || truthy(&choice["error"])
            || !delta.is_object()
            || (!delta["role"].is_null() && delta["role"] != "assistant")
            || ["refusal", "tool_calls", "function_call", "audio"]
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
    next_index: u64,
    stopped: bool,
    text: String,
}

impl MessagesStream {
    fn event(
        &mut self,
        event: Value,
        on_text: &mut impl FnMut(&str),
    ) -> Result<Option<Value>, Error> {
        let kind = event["type"].as_str().ok_or(Error::Output)?;
        let index = event["index"].as_u64();
        match kind {
            "error" => return Err(Error::Request),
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
            "content_block_delta"
                if self.block.is_some()
                    && self.block == index
                    && event["delta"]["type"] == "text_delta" =>
            {
                let text = event["delta"]["text"].as_str().ok_or(Error::Output)?;
                self.text.push_str(text);
                on_text(text);
            }
            "content_block_stop" if self.block.is_some() && self.block == index => {
                self.block = None;
                self.next_index += 1;
            }
            "message_delta" if self.started && self.block.is_none() && !self.stopped => {
                let delta = &event["delta"];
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
                return serde_json::from_str(&self.text)
                    .map(Some)
                    .map_err(|_| Error::Output);
            }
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
    ) -> Result<Option<Value>, Error> {
        if let Self::Chat(stream) = self {
            if data == "[DONE]" {
                if !stream.stopped {
                    return Err(Error::Output);
                }
                return serde_json::from_str(&stream.text)
                    .map(Some)
                    .map_err(|_| Error::Output);
            }
        }
        let event = serde_json::from_str(data).map_err(|_| Error::Output)?;
        match self {
            Self::Responses(stream) => stream.event(event, on_text),
            Self::Messages(stream) => stream.event(event, on_text),
            Self::Chat(stream) => stream.event(event, on_text).map(|()| None),
        }
    }
}

async fn read_event_stream(
    mut response: Response,
    provider: &str,
    on_text: &mut impl FnMut(&str),
) -> Result<Value, Error> {
    let mut stream = match provider {
        "openai_chatgpt" | "openai_api" => ProviderStream::Responses(EventStream::default()),
        "anthropic" => ProviderStream::Messages(MessagesStream::default()),
        _ => ProviderStream::Chat(ChatStream::default()),
    };
    let mut total = 0;
    let mut partial = Vec::new();
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(request_error)? {
        for segment in chunk.split_inclusive(|byte| *byte == b'\n') {
            check_size(total, segment.len())?;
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
                        if let Some(result) = stream.event(&frame, on_text)? {
                            return Ok(result);
                        }
                    }
                    data.clear();
                }
                partial.clear();
            }
        }
    }
    Err(Error::Output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, ErrorKind, Read, Write},
        net::{SocketAddr, TcpListener, TcpStream},
        sync::mpsc,
        thread::{self, JoinHandle},
        time::Instant,
    };

    fn mock_server(
        serve: impl FnOnce(SocketAddr, TcpStream) + Send + 'static,
    ) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let worker = thread::spawn(move || {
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
            serve(address, stream);
        });
        (format!("http://{address}"), worker)
    }

    fn read_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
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

    fn compatible_settings(base: &str, timeout: u64) -> Settings {
        Settings::parse(&json!({"provider":"openai_compatible", "model":"synthetic",
            "base_url":format!("{base}/v1"), "timeout_seconds":timeout}))
        .unwrap()
    }

    fn response_item(text: &str) -> Value {
        json!({"type":"message","id":"msg","role":"assistant","status":"completed",
               "content":[{"type":"output_text","text":json!({"refined_text":text}).to_string()}]})
    }

    fn sse(events: &[Value]) -> String {
        events
            .iter()
            .map(|event| format!("data: {event}\r\n\r\n"))
            .collect()
    }

    #[tokio::test]
    async fn every_provider_delivers_text_before_its_terminal_event() {
        const FIRST: &str = r#"{"refined_text":"I have"#;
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
            })
            .await;
            worker.join().unwrap();
            assert_eq!(
                result,
                Ok(json!({"refined_text":"I have a question."})),
                "{provider}"
            );
            assert_eq!(raw, format!("{FIRST}{LAST}"), "{provider}");
        }
    }

    #[test]
    fn chat_and_messages_reject_non_successful_stream_endings() {
        let mut chat = ProviderStream::Chat(ChatStream::default());
        let mut no_preview = |_: &str| {};
        assert_eq!(chat.event("[DONE]", &mut no_preview), Err(Error::Output));
        assert_eq!(
            chat.event(
                r#"{"choices":[{"index":0,"delta":{},"finish_reason":"length"}]}"#,
                &mut no_preview
            ),
            Err(Error::Output)
        );
        assert_eq!(
            chat.event(r#"{"error":{"code":502},"choices":[{"index":0,"delta":{},"finish_reason":"error"}]}"#, &mut no_preview),
            Err(Error::Request)
        );
        let mut messages = ProviderStream::Messages(MessagesStream::default());
        assert_eq!(
            messages.event(r#"{"type":"message_stop"}"#, &mut no_preview),
            Err(Error::Output)
        );
        assert_eq!(
            messages.event(
                r#"{"type":"error","error":{"type":"overloaded_error"}}"#,
                &mut no_preview
            ),
            Err(Error::Request)
        );
    }

    #[test]
    fn preserves_provider_protocols_without_including_credentials_in_payloads() {
        let draft = Refinement::prepare("I has \x60file.txt\x60.", &Value::Null).unwrap();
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
            let (endpoint, payload) = request(&settings, &draft);
            assert!(endpoint.ends_with(path));
            assert_eq!(payload["stream"], true);
            let message = payload.pointer(user).unwrap();
            let wrapped: Value =
                serde_json::from_str(message["content"].as_str().unwrap()).unwrap();
            assert_eq!(message["role"], "user");
            assert_eq!(wrapped["draft"], draft.masked);
            assert!(wrapped.get("custom_style").is_none());
            assert!(!payload.to_string().contains("file.txt"));
            assert!(payload.get("tools").is_none());
            if path == "/responses" {
                assert_eq!(payload["store"], false);
            }
            let text = json!({"refined_text":draft.masked.replace("I has", "I have")}).to_string();
            let result = match path {
                "/responses" => {
                    json!({"status":"completed","output":[response_item(&wrapped["draft"].as_str().unwrap().replace("I has", "I have"))]})
                }
                "/messages" => {
                    json!({"type":"message","role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":text}]})
                }
                _ => {
                    json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":text}}]})
                }
            };
            assert_eq!(
                draft
                    .finish(parse_completion(&result, provider).unwrap())
                    .as_deref(),
                Some("I have \x60file.txt\x60.")
            );
        }
    }

    #[test]
    fn custom_style_is_sent_as_guidance_only_when_selected() {
        let settings = Settings::parse(&json!({"provider":"openai_api","model":"synthetic"})).unwrap();
        let source = "Please check `file.txt`.";
        let style = "Use short sentences.\nUse a \"warm\" tone. 请保持直接。";
        for selected in ["custom", "concise"] {
            let draft = Refinement::prepare(
                source,
                &json!({
                    "translate": true,
                    "target_language": "zh-TW",
                    "style": selected,
                    "custom_style": style,
                }),
            )
            .unwrap();
            let (_, payload) = request(&settings, &draft);
            let instructions = payload["instructions"].as_str().unwrap();
            let content = payload["input"][0]["content"].as_str().unwrap();
            let user: Value = serde_json::from_str(content).unwrap();
            assert!(instructions.contains("Translate all ordinary prose into Traditional Chinese."));
            assert!(!instructions.contains(style));
            assert_eq!(user["draft"], draft.masked);
            assert!(!content.contains("file.txt"));
            if selected == "custom" {
                assert!(instructions.contains("guidance for wording and tone only"));
                assert_eq!(user["custom_style"], style);
                assert!(draft.finish(json!({"refined_text":"請確認檔案。"})).is_none());
                assert_eq!(
                    draft.finish(json!({"refined_text":draft.masked})).as_deref(),
                    Some(source)
                );
            } else {
                assert!(user.get("custom_style").is_none());
            }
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
            Ok(Some(json!({"refined_text":"Synthetic draft."})))
        );
    }

    #[tokio::test]
    async fn request_uses_verified_loopback_and_never_follows_a_redirect() {
        let (base, worker) = mock_server(|address, mut conn| {
            let (headers, _) = read_request(&mut conn);
            assert!(headers.starts_with("POST /v1/chat/completions "));
            assert!(headers
                .to_ascii_lowercase()
                .contains("authorization: bearer synthetic"));
            let response = format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{address}/redirected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            conn.write_all(response.as_bytes()).unwrap();
        });
        let client = Client(Client::builder().no_proxy().build().unwrap());
        let settings = compatible_settings(&base, 3);
        assert_eq!(
            client
                .refine(
                    &settings,
                    Some("synthetic"),
                    "Synthetic draft.",
                    &Value::Null
                )
                .await,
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
            let result = client
                .refine(
                    &compatible_settings(&base, 3),
                    Some("synthetic"),
                    "Synthetic draft.",
                    &Value::Null,
                )
                .await;
            worker.join().unwrap();
            assert_eq!(result, Err(expected), "HTTP {status}");
        }
    }

    #[tokio::test]
    async fn loopback_refinement_sends_masked_text_and_restores_literals() {
        let (base, worker) = mock_server(|_, mut conn| {
            let (headers, body) = read_request(&mut conn);
            assert!(headers
                .to_ascii_lowercase()
                .contains("authorization: bearer synthetic-test-bearer\r\n"));
            let body = std::str::from_utf8(&body).unwrap();
            assert!(!body.contains("file.txt"));
            assert!(!body.contains("synthetic-test-bearer"));
            let payload: Value = serde_json::from_str(body).unwrap();
            let wrapped: Value =
                serde_json::from_str(payload["messages"][1]["content"].as_str().unwrap()).unwrap();
            let text = wrapped["draft"]
                .as_str()
                .unwrap()
                .replace("I has", "I have");
            let completion =
                json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant",
                "content":json!({"refined_text":text}).to_string()}}]})
                .to_string();
            write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{completion}", completion.len()).unwrap();
        });
        let client = Client(Client::builder().no_proxy().build().unwrap());
        let result = client
            .refine(
                &compatible_settings(&base, 3),
                Some("synthetic-test-bearer"),
                "I has \x60file.txt\x60.",
                &Value::Null,
            )
            .await;
        worker.join().unwrap();
        assert_eq!(result.as_deref(), Ok("I have \x60file.txt\x60."));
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
                let draft = wrapped["draft"].as_str().unwrap();
                let tail = draft.strip_prefix("I has").unwrap();
                let raw = json!({"refined_text":format!("I have{tail}")}).to_string();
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
            let result = client
                .refine_streaming(
                    &compatible_settings(&base, 3),
                    Some("synthetic"),
                    "I has \x60file.txt\x60.",
                    &Value::Null,
                    |preview| {
                        if first {
                            assert_eq!(preview, "I have");
                            ack.send(()).unwrap();
                            first = false;
                        }
                    },
                )
                .await;
            worker.join().unwrap();
            if completed {
                assert_eq!(result, Ok("I have \x60file.txt\x60.".into()));
            } else {
                assert_eq!(result, Err(Error::Output));
            }
        }
    }

    #[tokio::test]
    async fn chatgpt_without_content_type_requires_a_complete_sse_response() {
        let draft = Refinement::prepare("I has `file.txt`.", &Value::Null).unwrap();
        let revision = draft.masked.replace("I has", "I have");
        let created = json!({"type":"response.created","response":{"id":"resp",
            "status":"in_progress","output":[]}});
        let started = format!("\r\n: keepalive\r\n\r\ndata: {created}\r\n\r\n");
        let complete = json!({"type":"response.completed","response":{"id":"resp",
            "status":"completed","output":[response_item(&revision)]}});
        let complete_stream = format!("{started}data: {complete}\r\n\r\n");
        let damaged = json!({"type":"response.completed","response":{"id":"resp",
            "status":"completed","output":[response_item("I have a file.")]}});
        let client = Client::builder().no_proxy().build().unwrap();
        for (case, header, body, expected) in [
            (
                "complete",
                "",
                complete_stream.clone(),
                Ok("I have `file.txt`."),
            ),
            (
                "missing completion",
                "",
                started.clone(),
                Err(Error::Output),
            ),
            (
                "unfinished SSE frame",
                "",
                format!("{started}data: {complete}\r\n"),
                Err(Error::Output),
            ),
            (
                "unframed JSON",
                "",
                complete.to_string(),
                Err(Error::Output),
            ),
            (
                "protected text removed",
                "",
                format!("{started}data: {damaged}\r\n\r\n"),
                Err(Error::Output),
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
            let result = read_provider_response(response, "openai_chatgpt", &mut |_| {})
                .await
                .and_then(|value| draft.finish(value).ok_or(Error::Output));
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
            read_provider_response(response, "openai_chatgpt", &mut |_| {}),
        )
        .await;
        release.send(()).unwrap();
        worker.join().unwrap();
        assert_eq!(
            result.unwrap(),
            Ok(json!({"refined_text":"Synthetic revision."}))
        );
    }

    #[tokio::test]
    async fn configured_deadline_bounds_a_stalled_response() {
        let (release, keep_open) = mpsc::channel();
        let (base, worker) = mock_server(move |_, mut conn| {
            let _ = read_request(&mut conn);
            conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{")
                .unwrap();
            keep_open.recv_timeout(Duration::from_secs(3)).unwrap();
        });
        let client = Client(Client::builder().no_proxy().build().unwrap());
        let result = client
            .refine(
                &compatible_settings(&base, 1),
                Some("synthetic"),
                "Synthetic draft.",
                &Value::Null,
            )
            .await;
        release.send(()).unwrap();
        worker.join().unwrap();
        assert_eq!(result, Err(Error::Timeout));
    }

    #[test]
    fn tool_calls_refusals_and_truncation_are_not_chat_revisions() {
        let message =
            json!({"role":"assistant","content":"{\"refined_text\":\"Synthetic revision.\"}"});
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
