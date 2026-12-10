use reqwest::redirect::Policy;
use serde_json::Value;
use std::time::Duration;
use url::Url;

const NETWORK_ERROR: &str =
    "Could not reach ChatGPT authorization. Check your network or proxy, then try again.";
pub const AUTH_ERROR: &str = "ChatGPT authorization did not complete. Try signing in again.";
const MAX_REPLY: usize = 1024 * 1024;

pub enum Request {
    Get,
    Form(String),
    Bearer(String),
}

pub async fn request(url: Url, request: Request) -> Result<Value, &'static str> {
    let host = url
        .host_str()
        .filter(|host| matches!(*host, "auth.openai.com" | "api.openai.com"))
        .ok_or(AUTH_ERROR)?;
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(AUTH_ERROR);
    }
    let client = reqwest::Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(30))
        .user_agent("Synumi")
        .build()
        .map_err(|_| NETWORK_ERROR)?;
    let request = match request {
        Request::Get => client.get(url),
        Request::Form(body) if host == "auth.openai.com" => client
            .post(url)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(body),
        Request::Bearer(token)
            if host == "api.openai.com"
                && !token.is_empty()
                && token.bytes().all(|byte| byte.is_ascii_graphic()) =>
        {
            client.get(url).bearer_auth(token)
        }
        _ => return Err(AUTH_ERROR),
    };
    let mut response = request.send().await.map_err(|_| NETWORK_ERROR)?;
    match response.status().as_u16() {
        200..=299 => {}
        407 => return Err(NETWORK_ERROR),
        429 => return Err("ChatGPT is rate limiting this connection. Try again later."),
        _ => return Err(AUTH_ERROR),
    }
    let mut output = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK_ERROR)? {
        if output.len() + chunk.len() > MAX_REPLY {
            return Err(AUTH_ERROR);
        }
        output.extend_from_slice(&chunk);
    }
    if output.is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_slice(&output).map_err(|_| AUTH_ERROR)
    }
}
