use super::{module_loader::ModuleSources, workspace::Workspace, Data};
use base64::{engine::general_purpose::STANDARD, Engine};
use rquickjs::{function::Func, Context, Ctx, Exception, Object, Runtime};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    path::PathBuf,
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
    workspace: Rc<Workspace>,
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
        let result = self
            .workspace
            .read(path, FILE_LIMIT)
            .map_err(|error| error.to_string());
        self.record(
            operation,
            path,
            if result.is_ok() { "executed" } else { "failed" },
        );
        result
    }

    fn write(&self, operation: &'static str, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.remaining()?;
        if bytes.len() > FILE_LIMIT {
            return Err("File exceeds the size limit".into());
        }
        let result = self
            .workspace
            .write(path, bytes)
            .map_err(|error| error.to_string());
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

type ProgramResult = (Result<Data, String>, Vec<Action>);

#[cfg(test)]
pub async fn run(
    source: String,
    input: Data,
    parameters: super::parameters::ParameterValues,
    workspace: PathBuf,
    real_actions: bool,
) -> ProgramResult {
    run_script(source, input, parameters, workspace, real_actions, None).await
}

pub(super) async fn run_script(
    source: String,
    input: Data,
    parameters: super::parameters::ParameterValues,
    workspace: PathBuf,
    real_actions: bool,
    module: Option<(ModuleSources, String)>,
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
        let workspace = match Workspace::open(&workspace) {
            Ok(workspace) => Rc::new(workspace),
            Err(error) => {
                return (
                    Err(format!("Could not open the run workspace: {error}")),
                    Vec::new(),
                )
            }
        };
        let actions = Rc::new(RefCell::new(Vec::new()));
        let host = Host {
            workspace,
            real_actions,
            actions: actions.clone(),
            cancelled,
            deadline: Instant::now() + Duration::from_secs(15),
        };
        let output = execute(&source, &input, &parameters, host, module);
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
    module: Option<(ModuleSources, String)>,
) -> Result<Data, String> {
    let runtime = Runtime::new().map_err(|error| error.to_string())?;
    runtime.set_memory_limit(64 * 1024 * 1024);
    runtime.set_max_stack_size(512 * 1024);
    let entry = module.map(|(sources, entry)| {
        runtime.set_loader(sources.clone(), sources);
        entry
    });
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
            if let Some(entry) = &entry {
                use rquickjs::{Function, Module, Value};
                let module = Module::declare(ctx.clone(), entry.as_str(), source)?;
                let (module, evaluated) = module.eval()?;
                evaluated.result::<()>().ok_or_else(|| {
                    rquickjs::Error::new_loading_message(
                        entry,
                        "Async module initialization is unsupported",
                    )
                })??;
                let run: Function = module.get("run")?;
                let data: Value = ctx.globals().get("__synumiInput")?;
                let parameters: Value = ctx.globals().get("__synumiParameters")?;
                let result: Value = run.call((data, parameters))?;
                let encode: Function = ctx.eval(
                    "value => { if (typeof value?.then === 'function') throw new TypeError('run must return synchronously'); return JSON.stringify(value); }",
                )?;
                encode.call((result,))
            } else {
                ctx.eval::<(), _>(source)?;
                ctx.eval::<String, _>("JSON.stringify(run(__synumiInput, __synumiParameters))")
            }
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
    api.set(
        "workspace",
        host.workspace.path().to_string_lossy().to_string(),
    )?;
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
