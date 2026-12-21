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
    png_writes: Rc<RefCell<std::collections::HashSet<String>>>,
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
        // The diagnostic action list is capped and may redact its targets.
        // Track output eligibility independently, bounded to short local names.
        if result.is_ok() && path.len() <= 104 {
            let mut written = self.png_writes.borrow_mut();
            if operation == "writeBase64" && written.len() < 1024 {
                written.insert(path.to_owned());
            } else if operation != "writeBase64" {
                written.remove(path);
            }
        }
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

pub(super) struct ProgramOutput {
    pub data: Data,
    pub images: Vec<(String, Vec<u8>)>,
}

// Only names explicitly returned by the writer can become result images. Never
// enumerate the workspace, which also contains input and intermediate files.
fn result_images(
    files: Vec<String>,
    host: &Host,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let invalid = "workflowResultImagesInvalid";
    if files.len() > 16 {
        return Err(invalid.into());
    }
    let mut remaining = 32 * 1024 * 1024;
    let mut seen = std::collections::HashSet::new();
    let mut images = Vec::new();
    for name in files {
        let lower = name.to_ascii_lowercase();
        let stem = lower.strip_suffix(".png").ok_or(invalid)?;
        if stem.is_empty() || stem.len() > 100
            || !stem.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || matches!(stem, "con" | "aux" | "prn" | "nul")
            || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.as_bytes()[3].is_ascii_digit())
            || !seen.insert(lower)
            || !host.png_writes.borrow().contains(&name)
        {
            return Err(invalid.into());
        }
        host.remaining()?;
        let bytes = host.workspace.read(&name, remaining.min(FILE_LIMIT)).map_err(|_| invalid)?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(invalid.into());
        }
        remaining -= bytes.len();
        images.push((name, bytes));
    }
    Ok(images)
}

/// The exception text belongs to the local viewer. Only this classification
/// crosses the authoring boundary. Never derive it from a script's thrown text
/// after entering run().
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramStage {
    Load,
    Call,
    Return,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramFault {
    UnsupportedExport,
    InvalidReturn,
    ResultImages,
    Exception,
}

pub(super) struct ProgramFailure {
    pub detail: String,
    pub stage: ProgramStage,
    pub fault: ProgramFault,
}

impl ProgramFailure {
    fn new(stage: ProgramStage, detail: String) -> Self {
        let fault = match (stage, detail.as_str()) {
            (ProgramStage::Load, "unsupported keyword: export") => ProgramFault::UnsupportedExport,
            (ProgramStage::Return, "workflowResultImagesInvalid") => ProgramFault::ResultImages,
            (ProgramStage::Return, _) => ProgramFault::InvalidReturn,
            _ => ProgramFault::Exception,
        };
        Self {
            detail,
            stage,
            fault,
        }
    }
}

#[cfg(test)]
pub async fn run(
    source: String,
    input: Data,
    parameters: super::parameters::ParameterValues,
    workspace: PathBuf,
    real_actions: bool,
) -> (Result<Data, String>, Vec<Action>) {
    let (result, actions) = run_script(source, input, parameters, workspace, real_actions, None).await;
    (result.map(|output| output.data).map_err(|error| error.detail), actions)
}

pub(super) async fn run_script(
    source: String,
    input: Data,
    parameters: super::parameters::ParameterValues,
    workspace: PathBuf,
    real_actions: bool,
    module: Option<(ModuleSources, String)>,
) -> (Result<ProgramOutput, ProgramFailure>, Vec<Action>) {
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
                    Err(ProgramFailure::new(
                        ProgramStage::Load,
                        format!("Could not open the run workspace: {error}"),
                    )),
                    Vec::new(),
                )
            }
        };
        let actions = Rc::new(RefCell::new(Vec::new()));
        let host = Host {
            workspace,
            real_actions,
            actions: actions.clone(),
            png_writes: Default::default(),
            cancelled,
            deadline: Instant::now() + Duration::from_secs(15),
        };
        let mut stage = ProgramStage::Load;
        let mut output = execute(&source, &input, &parameters, host, module, &mut stage);
        let mut actions = actions.take();
        if input.file.is_some() {
            // Arbitrary exception strings and action targets can include the original document.
            if let Err(message) = &mut output {
                if super::file_error_key(message).is_none() {
                    *message = "workflowFileProcessingFailed".into();
                }
            }
            for action in &mut actions {
                if action.operation != "extractDocument" {
                    action.target.clear();
                }
            }
        }
        (
            output.map_err(|detail| ProgramFailure::new(stage, detail)),
            actions,
        )
    })
    .await
    .unwrap_or_else(|_| {
        (
            Err(ProgramFailure::new(
                ProgramStage::Load,
                "JavaScript worker failed".into(),
            )),
            Vec::new(),
        )
    })
}

fn execute(
    source: &str,
    input: &Data,
    parameters: &super::parameters::ParameterValues,
    host: Host,
    module: Option<(ModuleSources, String)>,
    stage: &mut ProgramStage,
) -> Result<ProgramOutput, String> {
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
    let snapshot = input.file.clone();
    let has_file = snapshot.is_some();
    let input = input.script_value().to_string();
    let parameters = serde_json::to_string(parameters).map_err(|error| error.to_string())?;
    context.with(|ctx| {
        let invoke = || -> rquickjs::Result<String> {
            install(&ctx, host.clone())?;
            let payload = ctx.json_parse(input.as_bytes())?;
            if let Some(file) = snapshot {
                install_file(&ctx, &payload, host.clone(), file)?;
            }
            ctx.globals().set("__synumiInput", payload)?;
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
                *stage = ProgramStage::Call;
                let result: Value = run.call((data, parameters))?;
                *stage = ProgramStage::Return;
                let encode: Function = ctx.eval(
                    "value => { if (typeof value?.then === 'function') throw new TypeError('run must return synchronously'); return JSON.stringify(value); }",
                )?;
                encode.call((result,))
            } else {
                ctx.eval::<(), _>(source)?;
                *stage = ProgramStage::Call;
                let result: rquickjs::Value = ctx.eval("run(__synumiInput, __synumiParameters)")?;
                *stage = ProgramStage::Return;
                let encode: rquickjs::Function = ctx.eval("value => JSON.stringify(value)")?;
                encode.call((result,))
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
        *stage = ProgramStage::Return;
        let invalid = "run(input) must return a dictionary with text, audio and/or vision";
        let mut value: serde_json::Value = serde_json::from_str(&json).map_err(|_| invalid)?;
        let files = value.as_object_mut().ok_or(invalid)?.remove("files");
        let data: Data = serde_json::from_value(value).map_err(|_| invalid)?;
        if has_file && data.text.as_ref().is_some_and(|text| text.len() > super::MAX_TEXT) {
            return Err("file_output_too_large".into());
        }
        if data.file.is_some() || !data.validate() {
            return Err("Invalid JavaScript output".into());
        }
        let images = match files {
            None => Vec::new(),
            Some(value) => result_images(
                serde_json::from_value(value).map_err(|_| "workflowResultImagesInvalid")?, &host,
            )?,
        };
        Ok(ProgramOutput { data, images })
    })
}

fn install_file<'js>(
    ctx: &Ctx<'js>,
    input: &rquickjs::Value<'js>,
    host: Host,
    file: super::FileSnapshot,
) -> rquickjs::Result<()> {
    use rquickjs::{Function, TypedArray};
    let bind: Function = ctx.eval(r#"
        (api, input, text, bytes, extract) => {
            const file = Object.freeze(input.file)
            const stringify = JSON.stringify
            const integer = Number.isSafeInteger
            function check(value) {
                if (value !== file) throw new TypeError("file_reference_invalid")
            }
            api.readFileText = value => { check(value); return text() }
            api.readFileBytes = (value, offset, length) => {
                check(value)
                if (!integer(offset) || !integer(length) || offset < 0 || length < 1 ||
                    length > 262144 || offset + length > file.size) throw new RangeError("file_range_invalid")
                return bytes(offset, length)
            }
            api.extractDocument = (value, options = {}) => {
                check(value)
                return extract(stringify(options))
            }
        }
    "#)?;
    let source = file.clone();
    let reader = host.clone();
    let text = Func::from(move |ctx: Ctx<'js>| {
        reader
            .remaining()
            .map_err(|e| Exception::throw_message(&ctx, &e))?;
        if source.size() > 1024 * 1024 {
            return Err(Exception::throw_message(&ctx, "file_text_too_large"));
        }
        let bytes = source.bytes();
        std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .map(str::to_owned)
            .map_err(|_| Exception::throw_message(&ctx, "file_encoding_invalid"))
    });
    let source = file.clone();
    let reader = host.clone();
    let bytes = Func::from(move |ctx: Ctx<'js>, start: usize, length: usize| {
        reader
            .remaining()
            .map_err(|e| Exception::throw_message(&ctx, &e))?;
        let slice = source
            .bytes()
            .get(start..start.saturating_add(length))
            .ok_or_else(|| Exception::throw_message(&ctx, "file_range_invalid"))?;
        TypedArray::<u8>::new_copy(ctx, slice)
    });
    let extract = Func::from(move |ctx: Ctx<'js>, options: String| {
        // Every partial extraction must still have room for a visible warning.
        if host.actions.borrow().len() >= 64 {
            return Err(Exception::throw_message(&ctx, "document_limit"));
        }
        let active = || host.remaining().is_ok();
        let result = super::documents::extract_report(
            file.bytes(),
            &options,
            active,
            |format, warnings, allowed| {
                let status = if warnings.is_empty() {
                    "executed"
                } else if allowed {
                    "partial"
                } else {
                    "incomplete"
                };
                let mut summary = format.to_uppercase();
                for warning in warnings {
                    summary.push_str(" · ");
                    summary.push_str(warning["code"].as_str().unwrap_or_default());
                    for key in ["page", "cell", "range", "index"] {
                        if let Some(value) = warning.get(key) {
                            summary.push(' ');
                            summary.push_str(&value.to_string());
                        }
                    }
                    if summary.len() > 450 {
                        summary.push_str(" …");
                        break;
                    }
                }
                host.record("extractDocument", &summary, status);
            },
        )
        .map_err(|e| Exception::throw_message(&ctx, e))?;
        ctx.json_parse(result.to_string())
    });
    let api: Object = ctx.globals().get("synumi")?;
    bind.call((api, input.clone(), text, bytes, extract))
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
