use percent_encoding::percent_decode_str;
use serde_json::Value;
use std::{
    env,
    ffi::c_void,
    mem::size_of,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use url::Url;
use windows_sys::{core::w, Win32::Networking::WinHttp::*};

pub const NETWORK_ERROR: &str =
    "Could not reach ChatGPT authorization. Check your network or proxy, then try again.";
pub const AUTH_ERROR: &str = "ChatGPT authorization did not complete. Try signing in again.";
type Result<T> = std::result::Result<T, &'static str>;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REPLY: usize = 1024 * 1024;

pub enum Request {
    Get,
    Form(String),
    Bearer(String),
}

pub async fn request(url: Url, request: Request) -> Result<Value> {
    let work = tokio::task::spawn_blocking(move || send(&url, request));
    tokio::time::timeout(REQUEST_TIMEOUT, work)
        .await
        .map_err(|_| NETWORK_ERROR)?
        .map_err(|_| NETWORK_ERROR)?
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() {
            Err(NETWORK_ERROR)
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

enum Proxy {
    Windows,
    Direct,
    Named {
        address: Vec<u16>,
        credentials: Option<(Vec<u16>, Vec<u16>)>,
    },
}

impl Proxy {
    fn from_config(host: &str, configured: Option<&str>, bypass: &str) -> Result<Self> {
        let bypassed = bypass.split(',').map(str::trim).any(|pattern| {
            let pattern = pattern
                .strip_suffix(":443")
                .unwrap_or(pattern)
                .trim_start_matches('.');
            pattern == "*"
                || (!pattern.is_empty()
                    && (host.eq_ignore_ascii_case(pattern)
                        || host
                            .to_ascii_lowercase()
                            .ends_with(&format!(".{}", pattern.to_ascii_lowercase()))))
        });
        if bypassed {
            return Ok(Self::Direct);
        }
        let Some(configured) = configured.filter(|value| !value.trim().is_empty()) else {
            return Ok(Self::Windows);
        };
        let prefix;
        let configured = if configured.contains("://") {
            configured
        } else {
            prefix = format!("http://{configured}");
            &prefix
        };
        let url = Url::parse(configured).map_err(|_| NETWORK_ERROR)?;
        if !matches!(url.scheme(), "http" | "https")
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(NETWORK_ERROR);
        }
        let host = url.host_str().ok_or(NETWORK_ERROR)?;
        let port = url.port_or_known_default().ok_or(NETWORK_ERROR)?;
        let address = if url.scheme() == "https" {
            format!("https://{host}:{port}")
        } else {
            format!("{host}:{port}")
        };
        let credentials = if !url.username().is_empty() || url.password().is_some() {
            let user = proxy_credential(url.username())?;
            let password = proxy_credential(url.password().unwrap_or(""))?;
            Some((user, password))
        } else {
            None
        };
        Ok(Self::Named {
            address: wide(&address),
            credentials,
        })
    }
}

fn proxy_credential(value: &str) -> Result<Vec<u16>> {
    let value = percent_decode_str(value)
        .decode_utf8()
        .map_err(|_| NETWORK_ERROR)?;
    if value.contains('\0') {
        return Err(NETWORK_ERROR);
    }
    Ok(wide(&value))
}

fn send(url: &Url, request: Request) -> Result<Value> {
    let deadline = Instant::now() + REQUEST_TIMEOUT;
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
    let (verb, headers, body) = match request {
        Request::Get => (w!("GET"), Vec::new(), String::new()),
        Request::Form(form) if host == "auth.openai.com" => (
            w!("POST"),
            wide("Content-Type: application/x-www-form-urlencoded\r\n"),
            form,
        ),
        Request::Bearer(token)
            if host == "api.openai.com" && token.bytes().all(|byte| byte.is_ascii_graphic()) =>
        {
            (
                w!("GET"),
                wide(&format!("Authorization: Bearer {token}\r\n")),
                String::new(),
            )
        }
        _ => return Err(AUTH_ERROR),
    };
    let configured = env::var("https_proxy")
        .or_else(|_| env::var("HTTPS_PROXY"))
        .ok();
    let bypass = env::var("no_proxy")
        .or_else(|_| env::var("NO_PROXY"))
        .unwrap_or_default();
    let proxy = Proxy::from_config(host, configured.as_deref(), &bypass)?;
    let (mode, proxy_name) = match &proxy {
        Proxy::Windows => (WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null()),
        Proxy::Direct => (WINHTTP_ACCESS_TYPE_NO_PROXY, null()),
        Proxy::Named { address, .. } => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, address.as_ptr()),
    };
    let path = wide(&url[url::Position::BeforePath..]);
    let host = wide(host);
    // The handles are used synchronously on a blocking task and closed in reverse order.
    unsafe {
        let session = Handle::new(WinHttpOpen(w!("Word Refiner"), mode, proxy_name, null(), 0))?;
        if WinHttpSetTimeouts(session.0, 5000, 6000, 6000, 6000) == 0 {
            return Err(NETWORK_ERROR);
        }
        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            verb,
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disabled = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES;
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&disabled as *const u32).cast(),
            size_of::<u32>() as u32,
        ) == 0
        {
            return Err(NETWORK_ERROR);
        }
        if let Proxy::Named {
            credentials: Some((user, password)),
            ..
        } = &proxy
        {
            if WinHttpSetCredentials(
                request.0,
                WINHTTP_AUTH_TARGET_PROXY,
                WINHTTP_AUTH_SCHEME_BASIC,
                user.as_ptr(),
                password.as_ptr(),
                null_mut(),
            ) == 0
            {
                return Err(NETWORK_ERROR);
            }
        }
        let (header_ptr, header_len) = if headers.is_empty() {
            (null(), 0)
        } else {
            (headers.as_ptr(), (headers.len() - 1) as u32)
        };
        let body_bytes = if body.is_empty() {
            null()
        } else {
            body.as_ptr().cast()
        };
        if WinHttpSendRequest(
            request.0,
            header_ptr,
            header_len,
            body_bytes,
            body.len() as u32,
            body.len() as u32,
            0,
        ) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(NETWORK_ERROR);
        }
        let mut status = 0u32;
        let mut status_len = size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut status_len,
            null_mut(),
        ) == 0
        {
            return Err(NETWORK_ERROR);
        }
        match status {
            200..=299 => {}
            407 => return Err(NETWORK_ERROR),
            429 => return Err("ChatGPT is rate limiting this connection. Try again later."),
            _ => return Err(AUTH_ERROR),
        }
        let mut output = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut size = 0u32;
            if Instant::now() >= deadline
                || WinHttpReadData(
                    request.0,
                    chunk.as_mut_ptr().cast(),
                    chunk.len() as u32,
                    &mut size,
                ) == 0
            {
                return Err(NETWORK_ERROR);
            }
            if size == 0 {
                break;
            }
            if output.len() + size as usize > MAX_REPLY {
                return Err(AUTH_ERROR);
            }
            output.extend_from_slice(&chunk[..size as usize]);
        }
        if output.is_empty() {
            Ok(Value::Null)
        } else {
            serde_json::from_slice(&output).map_err(|_| AUTH_ERROR)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorization_uses_configured_proxy_and_respects_bypass_boundaries() {
        assert!(matches!(
            Proxy::from_config("auth.openai.com", None, "").unwrap(),
            Proxy::Windows
        ));
        assert!(matches!(
            Proxy::from_config(
                "auth.openai.com",
                Some("http://127.0.0.1:8080"),
                "  .openai.com:443"
            )
            .unwrap(),
            Proxy::Direct
        ));
        assert!(matches!(
            Proxy::from_config("notopenai.com", Some("localhost:8080"), "openai.com").unwrap(),
            Proxy::Named { .. }
        ));
        assert!(Proxy::from_config("auth.openai.com", Some("file:///private/"), "").is_err());
        assert_eq!(
            send(
                &Url::parse("https://example.invalid/test").unwrap(),
                Request::Bearer("synthetic".into())
            ),
            Err(AUTH_ERROR)
        );
    }

    #[test]
    #[ignore = "optional probe of public metadata; sends no account or model credentials"]
    fn public_issuer_uses_windows_tls_and_proxy() {
        let data = send(
            &Url::parse("https://auth.openai.com/.well-known/openid-configuration").unwrap(),
            Request::Get,
        )
        .unwrap();
        assert_eq!(data["issuer"], "https://auth.openai.com");
        assert!(data["jwks_uri"].is_string());
    }
}
