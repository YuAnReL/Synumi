use super::{definition::valid_text, media, Data, Field, Input, InputSource, Modality, ScriptedInput, Workflow};
use rquickjs::{
    prelude::Opt, promise::MaybePromise, AsyncContext, AsyncRuntime, Ctx, Function, Promise,
    Value as JsValue,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

const INPUT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InputFault {
    BindingMissing,
    PermissionDenied,
    ReadFailed,
    InvalidRead,
    InvalidResult,
    ScriptFailed,
    Timeout,
}

impl InputFault {
    pub fn reason(self) -> &'static str {
        match self {
            Self::BindingMissing => "An input entry must be bound on this device.",
            Self::PermissionDenied => "The system denied access to the input.",
            Self::ReadFailed => "The input could not be read.",
            Self::InvalidRead => "The script requested an unbound entry or unsupported modality.",
            Self::InvalidResult => "The Input script returned an invalid result.",
            Self::ScriptFailed => "The Input script failed.",
            Self::Timeout => "The Input script timed out.",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMiss {
    Empty,
    Unreadable,
    FormatMissing,
    FileMissing,
    SourceChanged,
}

impl InputMiss {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Empty => "The entry contains no usable data.",
            Self::Unreadable => "The focused control could not provide text.",
            Self::FormatMissing => "The requested format was not present.",
            Self::FileMissing => "The bound file could not be found.",
            Self::SourceChanged => "The source changed after the shortcut was pressed.",
        }
    }
}

#[derive(Clone, Debug)]
pub enum InputRead {
    Found(Data),
    Unavailable(InputMiss),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FailedCheck {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modality: Option<Modality>,
    pub condition: String,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputMismatch {
    pub missing_modalities: Vec<Modality>,
    pub failed_checks: Vec<FailedCheck>,
}

impl InputMismatch {
    fn validate(&self, input: &ScriptedInput, allowed: &[Modality]) -> bool {
        (1..=16).contains(&self.failed_checks.len())
            && self.missing_modalities.iter().collect::<HashSet<_>>().len()
                == self.missing_modalities.len()
            && self.missing_modalities.iter().all(|kind| {
                input.requires.contains(kind)
                    && self
                        .failed_checks
                        .iter()
                        .any(|check| check.modality == Some(*kind))
            })
            && self.failed_checks.iter().all(|check| {
                check
                    .source
                    .as_ref()
                    .is_none_or(|alias| input.sources.contains_key(alias))
                    && check.modality.is_none_or(|kind| allowed.contains(&kind))
                    && valid_text(&check.condition, 240)
                    && valid_text(&check.reason, 512)
            })
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum InputDiagnostic {
    Ready,
    NoMatch(InputMismatch),
    Error { code: InputFault },
}

#[derive(Debug)]
pub enum InputOutcome {
    Ready {
        data: Data,
        original_source: Option<String>,
    },
    NoMatch(InputMismatch),
    Error(InputFault),
}

impl InputOutcome {
    pub fn diagnostic(&self) -> InputDiagnostic {
        match self {
            Self::Ready { .. } => InputDiagnostic::Ready,
            Self::NoMatch(details) => InputDiagnostic::NoMatch(details.clone()),
            Self::Error(code) => InputDiagnostic::Error { code: *code },
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum ScriptResult {
    Ready { data: Data },
    NoMatch(InputMismatch),
}

/// Validates the effective input, including a test or replay snapshot.
pub fn validate_acquired_input(
    workflow: &Workflow,
    workspace: &Path,
    data: &Data,
) -> Result<Option<InputMismatch>, InputFault> {
    if !data.validate() {
        return Err(InputFault::InvalidResult);
    }
    let (required, allowed) = match workflow.input_spec() {
        Some((InputSource::Scripted(input), allowed)) => (input.requires.clone(), allowed),
        Some((InputSource::Interactive(input), allowed)) => (input.required_modalities().collect(), allowed),
        _ => return Ok(None),
    };
    let present = input_data_modalities(workspace, data)?;
    let missing_modalities: Vec<_> = required.into_iter()
        .filter(|kind| !present.contains(kind))
        .collect();
    if !missing_modalities.is_empty() || present.is_empty() {
        let failed_checks = if missing_modalities.is_empty() {
            vec![FailedCheck {
                source: None,
                modality: None,
                condition: "Provide usable input".into(),
                reason: InputMiss::Empty.reason().into(),
            }]
        } else {
            missing_modalities
                .iter()
                .map(|kind| FailedCheck {
                    source: None,
                    modality: Some(*kind),
                    condition: "Provide the required modality".into(),
                    reason: "The Input result did not contain this modality.".into(),
                })
                .collect()
        };
        return Ok(Some(InputMismatch {
            missing_modalities,
            failed_checks,
        }));
    }
    if present.iter().any(|kind| !allowed.contains(kind)) {
        return Err(InputFault::InvalidResult);
    }
    Ok(None)
}

pub fn input_data_modalities(workspace: &Path, data: &Data) -> Result<Vec<Modality>, InputFault> {
    let mut present = Vec::new();
    if data
        .text
        .as_ref()
        .is_some_and(|text| !text.trim().is_empty())
    {
        present.push(Modality::Text);
    }
    for (field, file) in [(Field::Audio, &data.audio), (Field::Vision, &data.vision)] {
        if let Some(file) = file {
            let bytes = super::read_workspace_file(workspace, &file.path, media::MAX_SAMPLE_MEDIA)
                .map_err(|_| InputFault::InvalidResult)?;
            let (kind, _, _) = media::media_type(&bytes).ok_or(InputFault::InvalidResult)?;
            if kind.field() != field {
                return Err(InputFault::InvalidResult);
            }
            present.push(kind);
        }
    }
    Ok(present)
}

type Reads = HashMap<(String, Modality), Result<InputRead, InputFault>>;

// Keep source identity and native error identity private to this invocation.
// The script receives the objects but cannot assign provenance to a new one.
const BIND_INPUT: &str = r#"
    (nativeRead, lastCopyAgeMs) => {
        const origins = new WeakMap();
        const errors = new WeakMap();
        const setOrigin = origins.set.bind(origins);
        const setError = errors.set.bind(errors);
        const ErrorType = Error;
        const api = Object.freeze({
            lastCopyAgeMs,
            async read(...arguments_) {
                const result = await nativeRead(...arguments_);
                if (result.status === "ok") {
                    setOrigin(result.data, arguments_[0]);
                } else if (result.status === "error") {
                    const error = new ErrorType(result.reason);
                    error.code = result.code;
                    setError(error, result.code);
                    throw error;
                }
                return result;
            }
        });
        return { api, sourceOf: origins.get.bind(origins), errorOf: errors.get.bind(errors) };
    }
"#;

pub async fn acquire_input<F, ReadFuture>(
    workflow: &Workflow,
    workspace: &Path,
    last_copy_age_ms: Option<u64>,
    read: F,
) -> InputOutcome
where
    F: Fn(String, Input, Modality) -> ReadFuture + Clone + Send + Sync + 'static,
    ReadFuture: Future<Output = Result<InputRead, InputFault>> + Send + 'static,
{
    let Some((input, allowed)) = workflow.scripted_input() else {
        return InputOutcome::Error(InputFault::InvalidResult);
    };
    evaluate(workflow, workspace, input, allowed, last_copy_age_ms, read).await
}

pub async fn submit_interactive_input(workflow: &Workflow, workspace: &Path, data: Data) -> InputOutcome {
    let Some((form, allowed)) = workflow.interactive_input() else {
        return InputOutcome::Error(InputFault::InvalidResult);
    };
    match validate_acquired_input(workflow, workspace, &data) {
        Ok(Some(details)) => return InputOutcome::NoMatch(details),
        Err(fault) => return InputOutcome::Error(fault),
        Ok(None) => {}
    }
    let Some(script) = form.script.clone() else {
        return InputOutcome::Ready { data, original_source: None };
    };
    let present = match input_data_modalities(workspace, &data) {
        Ok(present) => Arc::new(present),
        Err(fault) => return InputOutcome::Error(fault),
    };
    let submitted = ScriptedInput {
        script,
        sources: [("provided".into(), Input::File)].into(),
        requires: form.required_modalities().collect(),
    };
    let data = Arc::new(data);
    evaluate(workflow, workspace, &submitted, allowed, None, move |_, _, modality| {
        let data = data.clone();
        let present = present.contains(&modality);
        async move {
            Ok(if present {
                let mut field = Data::default();
                field.assign(modality.field(), &data);
                InputRead::Found(field)
            } else {
                InputRead::Unavailable(InputMiss::Empty)
            })
        }
    }).await
}

async fn evaluate<F, ReadFuture>(
    workflow: &Workflow, workspace: &Path, input: &ScriptedInput, allowed: &[Modality],
    last_copy_age_ms: Option<u64>, read: F,
) -> InputOutcome
where
    F: Fn(String, Input, Modality) -> ReadFuture + Clone + Send + Sync + 'static,
    ReadFuture: Future<Output = Result<InputRead, InputFault>> + Send + 'static,
{
    let Some(script) = workflow.scripts.get(&input.script).cloned() else {
        return InputOutcome::Error(InputFault::InvalidResult);
    };
    let cache = Arc::new(Mutex::new(Reads::new()));
    let reply = run(
        script,
        input.clone(),
        allowed.to_vec(),
        json!(workflow.parameter_values()),
        last_copy_age_ms,
        cache.clone(),
        read,
    )
    .await;
    let (result, origin) = match reply {
        Ok(reply) => reply,
        Err(fault) => return InputOutcome::Error(fault),
    };
    match result {
        ScriptResult::Ready { data } => match validate_acquired_input(workflow, workspace, &data) {
            Ok(None) => {
                let original_source = if let Some(alias) =
                    origin.filter(|alias| input.sources.get(alias).is_some_and(|kind| kind.is_focused()))
                {
                    matches!(cache.lock().await.get(&(alias.clone(), Modality::Text)), Some(Ok(InputRead::Found(original))) if original == &data)
                        .then_some(alias)
                } else {
                    None
                };
                InputOutcome::Ready {
                    data,
                    original_source,
                }
            }
            Ok(Some(details)) => InputOutcome::NoMatch(details),
            Err(fault) => InputOutcome::Error(fault),
        },
        ScriptResult::NoMatch(details) if details.validate(input, allowed) => {
            InputOutcome::NoMatch(details)
        }
        ScriptResult::NoMatch(_) => InputOutcome::Error(InputFault::InvalidResult),
    }
}

async fn run<F, ReadFuture>(
    script: String,
    input: ScriptedInput,
    allowed: Vec<Modality>,
    parameters: Value,
    last_copy_age_ms: Option<u64>,
    cache: Arc<Mutex<Reads>>,
    read: F,
) -> Result<(ScriptResult, Option<String>), InputFault>
where
    F: Fn(String, Input, Modality) -> ReadFuture + Clone + Send + Sync + 'static,
    ReadFuture: Future<Output = Result<InputRead, InputFault>> + Send + 'static,
{
    let runtime = AsyncRuntime::new().map_err(|_| InputFault::ScriptFailed)?;
    let deadline = Instant::now() + INPUT_TIMEOUT;
    runtime.set_memory_limit(64 * 1024 * 1024).await;
    runtime.set_max_stack_size(512 * 1024).await;
    runtime
        .set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)))
        .await;
    let context = AsyncContext::full(&runtime)
        .await
        .map_err(|_| InputFault::ScriptFailed)?;
    let execution = context.async_with(async move |ctx| {
        let script_error = |_| InputFault::ScriptFailed;
        let result_error = |_| InputFault::InvalidResult;
        let bind: Function = ctx.eval(BIND_INPUT).map_err(script_error)?;
        let bridge = bind_reader(&ctx, input, allowed, cache, read).map_err(script_error)?;
        let copy_age = last_copy_age_ms.map_or_else(
            || rquickjs::Value::new_null(ctx.clone()),
            |age| rquickjs::Value::new_float(ctx.clone(), age as f64),
        );
        let bindings: rquickjs::Object = bind
            .call((bridge, copy_age))
            .map_err(script_error)?;
        let api: rquickjs::Object = bindings.get("api").map_err(script_error)?;
        let source_of: Function = bindings.get("sourceOf").map_err(script_error)?;
        let error_of: Function = bindings.get("errorOf").map_err(script_error)?;
        let parameters = ctx
            .json_parse(parameters.to_string())
            .map_err(script_error)?;
        ctx.eval::<(), _>(script).map_err(script_error)?;
        let entry: Function = ctx.globals().get("run").map_err(script_error)?;
        let promise = entry.call::<_, MaybePromise>((api, parameters));
        let result = match promise {
            Ok(promise) => promise.into_future::<rquickjs::Object>().await,
            Err(error) => Err(error),
        };
        let result = match result {
            Ok(result) => result,
            Err(error) if error.is_exception() => {
                let code = error_of
                    .call::<_, Option<String>>((ctx.catch(),))
                    .ok()
                    .flatten()
                    .and_then(|code| serde_json::from_value(json!(code)).ok());
                return Err(code.unwrap_or(InputFault::ScriptFailed));
            }
            Err(_) => return Err(InputFault::InvalidResult),
        };
        let data: JsValue = result.get("data").map_err(result_error)?;
        let origin = source_of
            .call::<_, Option<String>>((data,))
            .map_err(result_error)?;
        let encoded = ctx
            .json_stringify(result)
            .map_err(result_error)?
            .ok_or(InputFault::InvalidResult)?
            .to_string()
            .map_err(result_error)?;
        let response = serde_json::from_str(&encoded).map_err(|_| InputFault::InvalidResult)?;
        Ok((response, origin))
    });
    match tokio::time::timeout_at(deadline.into(), execution).await {
        Ok(result) if Instant::now() < deadline => result,
        _ => Err(InputFault::Timeout),
    }
}

fn bind_reader<'js, F, ReadFuture>(
    ctx: &Ctx<'js>,
    input: ScriptedInput,
    allowed: Vec<Modality>,
    cache: Arc<Mutex<Reads>>,
    read: F,
) -> rquickjs::Result<Function<'js>>
where
    F: Fn(String, Input, Modality) -> ReadFuture + Clone + Send + Sync + 'static,
    ReadFuture: Future<Output = Result<InputRead, InputFault>> + Send + 'static,
{
    let sources = Arc::new(input.sources);
    let allowed = Arc::new(allowed);
    Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, alias: String, Opt(modality): Opt<String>| {
            let sources = sources.clone();
            let allowed = allowed.clone();
            let read = read.clone();
            let cache = cache.clone();
            let js = ctx.clone();
            Promise::wrap_future(&ctx, async move {
                let result = if let Some((kind, modality)) =
                    sources.get(&alias).copied().and_then(|kind| {
                        read_modality(kind, &allowed, modality.as_deref())
                            .map(|modality| (kind, modality))
                    }) {
                    let mut cache = cache.lock().await;
                    let key = (alias.clone(), modality);
                    if let Some(result) = cache.get(&key) {
                        result.clone()
                    } else {
                        let result = read(alias, kind, modality).await;
                        cache.insert(key, result.clone());
                        result
                    }
                } else {
                    Err(InputFault::InvalidRead)
                };
                let value = match result {
                    Ok(InputRead::Found(data)) => json!({"status":"ok","data":data}),
                    Ok(InputRead::Unavailable(code)) => {
                        json!({"status":"unavailable","code":code,"reason":code.reason()})
                    }
                    Err(code) => json!({"status":"error","code":code,"reason":code.reason()}),
                };
                js.json_parse(value.to_string())
            })
        },
    )
}

fn read_modality(kind: Input, allowed: &[Modality], requested: Option<&str>) -> Option<Modality> {
    let mut available = kind
        .modalities()
        .iter()
        .copied()
        .filter(|kind| allowed.contains(kind));
    if let Some(name) = requested {
        let requested: Modality = serde_json::from_value(json!(name)).ok()?;
        return available.find(|kind| *kind == requested);
    }
    let first = available.next()?;
    available.next().is_none().then_some(first)
}
