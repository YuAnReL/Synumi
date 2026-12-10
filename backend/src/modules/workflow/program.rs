use super::{media, Data};
use base64::{engine::general_purpose::STANDARD, Engine};
use rquickjs::{function::Func, Context, Ctx, Exception, Object, Runtime};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

const FILE_LIMIT: usize = 16 * 1024 * 1024;
const RESPONSE_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
pub struct Action {
    pub operation: &'static str,
    pub target: String,
    pub status: &'static str,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Request {
    method: String,
    headers: std::collections::BTreeMap<String, String>,
    body: Option<String>,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            method: "GET".into(),
            headers: Default::default(),
            body: None,
        }
    }
}

#[derive(Clone)]
struct Host {
    workspace: PathBuf,
    real_actions: bool,
    deadline: Instant,
    actions: Rc<RefCell<Vec<Action>>>,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Host {
    fn record(&self, operation: &'static str, target: &str, status: &'static str) {
        let mut actions = self.actions.borrow_mut();
        if actions.len() < 64 {
            actions.push(Action {
                operation,
                target: target.chars().take(512).collect(),
                status,
            });
        }
    }

    fn remaining(&self) -> Result<Duration, String> {
        if self.cancelled.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("Script cancelled".into());
        }
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| "Script timed out".into())
    }

    fn read(&self, operation: &'static str, path: &str) -> Result<Vec<u8>, String> {
        self.remaining()?;
        let resolved = media::resolve(&self.workspace, path);
        let result = media::read_bounded(&resolved, FILE_LIMIT).map_err(|error| error.to_string());
        self.record(
            operation,
            path,
            if result.is_ok() { "executed" } else { "failed" },
        );
        result
    }

    fn write(&self, operation: &'static str, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.remaining()?;
        let resolved = media::resolve(&self.workspace, path);
        if !self.real_actions && !within_workspace(&self.workspace, &resolved) {
            self.record(operation, path, "preview");
            return Err("Writing outside the workspace requires real actions in this trial".into());
        }
        if bytes.len() > FILE_LIMIT {
            return Err("File exceeds the size limit".into());
        }
        let result = fs::write(&resolved, bytes).map_err(|error| error.to_string());
        self.record(
            operation,
            path,
            if result.is_ok() { "executed" } else { "failed" },
        );
        result
    }

    fn request(&self, url: &str, options: &str) -> Result<String, String> {
        use std::io::Read;
        let remaining = self.remaining()?;
        let parsed = url::Url::parse(url).map_err(|_| "Invalid request URL".to_owned())?;
        if !matches!(parsed.scheme(), "http" | "https") || !parsed.has_host() {
            return Err("Expected an HTTP or HTTPS URL".into());
        }
        let target = parsed.origin().ascii_serialization();
        if !self.real_actions {
            self.record("http", &target, "preview");
            return Err("Enable real actions in this trial to receive a network response".into());
        }
        let options: Request =
            serde_json::from_str(options).map_err(|_| "Invalid HTTP options".to_owned())?;
        let result = (|| {
            let method = reqwest::Method::from_bytes(options.method.as_bytes())
                .map_err(|error| error.to_string())?;
            let client = reqwest::blocking::Client::builder()
                .timeout(remaining.min(Duration::from_secs(10)))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|error| error.to_string())?;
            let mut request = client.request(method, parsed);
            for (name, value) in options.headers {
                request = request.header(name, value);
            }
            if let Some(body) = options.body {
                request = request.body(body);
            }
            let response = request
                .send()
                .map_err(|error| error.without_url().to_string())?;
            let status = response.status().as_u16();
            let mut bytes = Vec::new();
            response
                .take(RESPONSE_LIMIT as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            if bytes.len() > RESPONSE_LIMIT {
                return Err("Response exceeds the size limit".into());
            }
            let text = String::from_utf8_lossy(&bytes);
            Ok(
                serde_json::json!({"status":status,"text":text,"base64":STANDARD.encode(&bytes)})
                    .to_string(),
            )
        })();
        self.record(
            "http",
            &target,
            if result.is_ok() { "executed" } else { "failed" },
        );
        result
    }
}

fn within_workspace(workspace: &Path, path: &Path) -> bool {
    let Ok(root) = workspace.canonicalize() else {
        return false;
    };
    match path.canonicalize() {
        Ok(existing) => existing.starts_with(&root),
        Err(_) => {
            path.symlink_metadata().is_err()
                && path
                    .parent()
                    .and_then(|parent| parent.canonicalize().ok())
                    .is_some_and(|parent| parent.starts_with(root))
        }
    }
}

type ProgramResult = (Result<Data, String>, Vec<Action>);

pub async fn run(
    source: String,
    input: Data,
    parameters: super::parameters::ParameterValues,
    workspace: PathBuf,
    real_actions: bool,
) -> ProgramResult {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    struct Stop(Arc<AtomicBool>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let stop = Stop(Arc::new(AtomicBool::new(false)));
    let cancelled = stop.0.clone();
    tokio::task::spawn_blocking(move || {
        let actions = Rc::new(RefCell::new(Vec::new()));
        let host = Host {
            workspace,
            real_actions,
            actions: actions.clone(),
            cancelled,
            deadline: Instant::now() + Duration::from_secs(15),
        };
        let output = execute(&source, &input, &parameters, host);
        let actions = actions.take();
        (output, actions)
    })
    .await
    .unwrap_or_else(|_| (Err("JavaScript worker failed".into()), Vec::new()))
}

fn execute(
    source: &str,
    input: &Data,
    parameters: &super::parameters::ParameterValues,
    host: Host,
) -> Result<Data, String> {
    let runtime = Runtime::new().map_err(|error| error.to_string())?;
    runtime.set_memory_limit(64 * 1024 * 1024);
    runtime.set_max_stack_size(512 * 1024);
    let deadline = host.deadline;
    let cancelled = host.cancelled.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        Instant::now() >= deadline || cancelled.load(std::sync::atomic::Ordering::Relaxed)
    })));
    let context = Context::full(&runtime).map_err(|error| error.to_string())?;
    let input = serde_json::to_string(input).map_err(|error| error.to_string())?;
    let parameters = serde_json::to_string(parameters).map_err(|error| error.to_string())?;
    context.with(|ctx| {
        let invoke = || -> rquickjs::Result<String> {
            install(&ctx, host)?;
            ctx.globals()
                .set("__synumiInput", ctx.json_parse(input.as_bytes())?)?;
            ctx.globals()
                .set("__synumiParameters", ctx.json_parse(parameters.as_bytes())?)?;
            ctx.eval::<(), _>(source)?;
            ctx.eval::<String, _>("JSON.stringify(run(__synumiInput, __synumiParameters))")
        };
        let json = invoke().map_err(|error| {
            if error.is_exception() {
                let caught = ctx.catch();
                if let Some(exception) = caught.as_exception() {
                    return exception
                        .message()
                        .unwrap_or_else(|| "JavaScript exception".into());
                }
            }
            error.to_string()
        })?;
        let data: Data = serde_json::from_str(&json).map_err(|_| {
            "run(input) must return a dictionary with text, audio and/or vision".to_owned()
        })?;
        data.validate()
            .then_some(data)
            .ok_or_else(|| "Invalid JavaScript output".into())
    })
}

fn install<'js>(ctx: &Ctx<'js>, host: Host) -> rquickjs::Result<()> {
    let api = Object::new(ctx.clone())?;
    api.set("workspace", host.workspace.to_string_lossy().to_string())?;
    let read = host.clone();
    api.set(
        "readText",
        Func::from(move |ctx: Ctx<'js>, path: String| {
            let result = read
                .read("readText", &path)
                .and_then(|bytes| String::from_utf8(bytes).map_err(|error| error.to_string()));
            result.map_err(|error| Exception::throw_message(&ctx, &error))
        }),
    )?;
    let read = host.clone();
    api.set(
        "readBase64",
        Func::from(move |ctx: Ctx<'js>, path: String| {
            read.read("readBase64", &path)
                .map(|bytes| STANDARD.encode(bytes))
                .map_err(|error| Exception::throw_message(&ctx, &error))
        }),
    )?;
    let write = host.clone();
    api.set(
        "writeText",
        Func::from(move |ctx: Ctx<'js>, path: String, text: String| {
            write
                .write("writeText", &path, text.as_bytes())
                .map_err(|error| Exception::throw_message(&ctx, &error))
        }),
    )?;
    let write = host.clone();
    api.set(
        "writeBase64",
        Func::from(move |ctx: Ctx<'js>, path: String, encoded: String| {
            let bytes = STANDARD
                .decode(encoded)
                .map_err(|_| Exception::throw_message(&ctx, "Invalid base64"))?;
            write
                .write("writeBase64", &path, &bytes)
                .map_err(|error| Exception::throw_message(&ctx, &error))
        }),
    )?;
    api.set(
        "request",
        Func::from(move |ctx: Ctx<'js>, url: String, options: String| {
            let value = host
                .request(&url, &options)
                .map_err(|error| Exception::throw_message(&ctx, &error))?;
            ctx.json_parse(value.as_bytes())
        }),
    )?;
    ctx.globals().set("synumi", api)?;
    ctx.eval::<(), _>(
        "globalThis.http = (url, options = {}) => synumi.request(url, JSON.stringify(options));",
    )
}
