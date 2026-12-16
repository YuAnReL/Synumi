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
const FORM_ALIAS: &str = "$form";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InputFault {
    FileBudgetExceeded,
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
            Self::FileBudgetExceeded => "File input budget exceeded. Run this workflow directly.",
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
    RecordingRequired,
    FormatMissing,
    DocumentLimit,
    DocumentUnreadable,
    FileTooLarge,
    FileMissing,
    SourceChanged,
}

impl InputMiss {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Empty => "The entry contains no usable data.",
            Self::Unreadable => "The focused control could not provide text.",
            Self::RecordingRequired => "Open the input form and record audio.",
            Self::FormatMissing => "The requested format was not present.",
            Self::DocumentLimit => "The document exceeds the automatic parsing limits.",
            Self::DocumentUnreadable => "The document is damaged, encrypted or has no readable content.",
            Self::FileTooLarge => "The file exceeds 16 MiB.",
            Self::FileMissing => "The bound file could not be found.",
            Self::SourceChanged => "The source changed after the shortcut was pressed.",
        }
    }
}

#[derive(Clone, Debug)]
pub enum InputRead<T = Data> {
    Found(T),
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
                    .is_none_or(|alias| alias == FORM_ALIAS || input.sources.contains_key(alias))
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
    if workflow.scripted_input().is_none() && workflow.interactive_input().is_none() {
        return (data.file.is_none() && data.document.is_none() && data.validate()).then_some(None).ok_or(InputFault::InvalidResult);
    }
    validate_selected_input(workflow, workspace, data)
}

fn validate_selected_input(
    workflow: &Workflow,
    workspace: &Path,
    data: &Data,
) -> Result<Option<InputMismatch>, InputFault> {
    if !data.validate() {
        return Err(InputFault::InvalidResult);
    }
    let (_, allowed) = workflow.input_spec().ok_or(InputFault::InvalidResult)?;
    let present = input_data_modalities(workspace, data)?;
    let missing_modalities: Vec<_> = workflow.required_input_modalities().into_iter()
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
    if let Some(doc) = &data.document {
        if !doc.valid() { return Err(InputFault::InvalidResult); }
        present.push(Modality::Document);
    }
    if let Some(file) = &data.file {
        if !file.valid() { return Err(InputFault::InvalidResult); }
        present.push(Modality::File);
    }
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

struct InputContext {
    last_copy_age_ms: Option<u64>,
    form: Option<Arc<FormInput>>,
}

struct FormInput {
    data: Data,
    present: Vec<Modality>,
}

impl FormInput {
    fn read(&self, modality: Modality) -> InputRead {
        if !self.present.contains(&modality) {
            return InputRead::Unavailable(InputMiss::Empty);
        }
        let mut data = Data::default();
        data.assign(modality.field(), &self.data);
        InputRead::Found(data)
    }
}

// Keep source identity and native error identity private to this invocation.
// The script receives the objects but cannot assign provenance to a new one.
const BIND_INPUT: &str = r#"
    (nativeRead, lastCopyAgeMs, hasFormInput) => {
        const documents = new WeakMap();
        const rememberDocument = documents.set.bind(documents);
        const files = new WeakMap();
        const rememberFile = files.set.bind(files);
        const freeze = Object.freeze;
        const own = Object.hasOwn;
        const keys = Object.keys;
        function freezeDocument(value) {
            if (value === null || typeof value !== "object") return;
            freeze(value);
            const names = keys(value);
            for (let i = 0; i < names.length; i++) freezeDocument(value[names[i]]);
        }
        const origins = new WeakMap();
        const errors = new WeakMap();
        const setOrigin = origins.set.bind(origins);
        const setError = errors.set.bind(errors);
        const ErrorType = Error;
        const api = Object.freeze({
            lastCopyAgeMs,
            hasFormInput,
            async read(...arguments_) {
                const result = await nativeRead(...arguments_);
                if (result.status === "ok") {
                    setOrigin(result.data, result.source);
                    if (own(result.data, "document")) {
                        freezeDocument(result.data.document);
                        rememberDocument(result.data.document, result.source);
                    }
                    if (own(result.data, "file")) rememberFile(freeze(result.data.file), result.source);
                } else if (result.status === "error") {
                    const error = new ErrorType(result.reason);
                    error.code = result.code;
                    setError(error, result.code);
                    throw error;
                }
                return result;
            }
        });
        return { api, documentOf: documents.get.bind(documents), fileOf: files.get.bind(files), sourceOf: origins.get.bind(origins), errorOf: errors.get.bind(errors) };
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
    evaluate(workflow, workspace, input, allowed, InputContext { last_copy_age_ms, form: None }, read).await
}

pub async fn submit_form_input(workflow: &Workflow, workspace: &Path, data: Data) -> InputOutcome {
    match validate_selected_input(workflow, workspace, &data) {
        Ok(Some(details)) => return InputOutcome::NoMatch(details),
        Err(fault) => return InputOutcome::Error(fault),
        Ok(None) => {}
    }
    let legacy;
    let (input, allowed) = match workflow.input_spec() {
        Some((InputSource::Scripted(input), allowed)) => (input, allowed),
        Some((InputSource::Interactive(form @ super::InteractiveInput { script: Some(script), .. }), allowed)) => {
            legacy = ScriptedInput {
                script: script.clone(),
                sources: [("provided".into(), Input::File)].into(),
                requires: form.required_modalities().collect(),
            };
            (&legacy, allowed)
        }
        _ => return InputOutcome::Ready { data, original_source: None },
    };
    let present = match input_data_modalities(workspace, &data) {
        Ok(present) => present,
        Err(fault) => return InputOutcome::Error(fault),
    };
    let context = InputContext { last_copy_age_ms: None, form: Some(Arc::new(FormInput { data, present })) };
    evaluate(workflow, workspace, input, allowed, context, |_, _, _| async {
        Err(InputFault::InvalidRead)
    }).await
}

async fn evaluate<F, ReadFuture>(
    workflow: &Workflow, workspace: &Path, input: &ScriptedInput, allowed: &[Modality],
    context: InputContext, read: F,
) -> InputOutcome
where
    F: Fn(String, Input, Modality) -> ReadFuture + Clone + Send + Sync + 'static,
    ReadFuture: Future<Output = Result<InputRead, InputFault>> + Send + 'static,
{
    let Some(script) = workflow.scripts.get(&input.script).cloned() else {
        return InputOutcome::Error(InputFault::InvalidResult);
    };
    let cache = Arc::new(Mutex::new(Reads::new()));
    let has_form_input = context.form.is_some();
    let reply = run(
        script,
        input.clone(),
        allowed.to_vec(),
        json!(workflow.parameter_values()),
        context,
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
                let original_source = if let Some(alias) = origin.filter(|alias| {
                    !has_form_input && input.sources.get(alias).is_some_and(|kind| kind.is_focused())
                })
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

fn source_for<'js>(
    data: &JsValue<'js>, key: &str, lookup: Function<'js>,
) -> Result<Option<String>, InputFault> {
    let Some(object) = data.as_object() else { return Ok(None) };
    let value: JsValue = object.get(key).map_err(|_| InputFault::InvalidResult)?;
    if value.is_undefined() { return Ok(None); }
    let alias = lookup.call::<_, Option<String>>((value,)).map_err(|_| InputFault::InvalidResult)?;
    alias.map(Some).ok_or(InputFault::InvalidResult)
}

async fn run<F, ReadFuture>(
    script: String,
    input: ScriptedInput,
    allowed: Vec<Modality>,
    parameters: Value,
    sources: InputContext,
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
        let has_form_input = sources.form.is_some();
        let bridge = bind_reader(&ctx, input, allowed, sources.form.clone(), cache.clone(), read).map_err(script_error)?;
        let copy_age = sources.last_copy_age_ms.map_or_else(
            || rquickjs::Value::new_null(ctx.clone()),
            |age| rquickjs::Value::new_float(ctx.clone(), age as f64),
        );
        let bindings: rquickjs::Object = bind
            .call((bridge, copy_age, has_form_input))
            .map_err(script_error)?;
        let api: rquickjs::Object = bindings.get("api").map_err(script_error)?;
        let source_of: Function = bindings.get("sourceOf").map_err(script_error)?;
        let document_of: Function = bindings.get("documentOf").map_err(script_error)?;
        let file_of: Function = bindings.get("fileOf").map_err(script_error)?;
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
        let file_source = source_for(&data, "file", file_of)?;
        let document_source = source_for(&data, "document", document_of)?;
        let origin = source_of
            .call::<_, Option<String>>((data,))
            .map_err(result_error)?;
        let encoded = ctx
            .json_stringify(result)
            .map_err(result_error)?
            .ok_or(InputFault::InvalidResult)?
            .to_string()
            .map_err(result_error)?;
        // Only a document returned by this invocation can cross the boundary.
        // Compare the serialized body too, since getters or toJSON can substitute it.
        let mut response: ScriptResult = if let Some(alias) = document_source {
            let original = if let Some(form) = &sources.form {
                form.data.document.clone()
            } else {
                match cache.lock().await.get(&(alias, Modality::Document)) {
                    Some(Ok(InputRead::Found(original))) => original.document.clone(),
                    _ => None,
                }
            }.ok_or(InputFault::InvalidResult)?;
            let mut value: Value = serde_json::from_str(&encoded).map_err(|_| InputFault::InvalidResult)?;
            let body = value.get_mut("data").and_then(Value::as_object_mut)
                .and_then(|data| data.remove("document")).ok_or(InputFault::InvalidResult)?;
            if body != original.input_value().ok_or(InputFault::InvalidResult)? {
                return Err(InputFault::InvalidResult);
            }
            let mut result = serde_json::from_value(value).map_err(|_| InputFault::InvalidResult)?;
            let ScriptResult::Ready { data } = &mut result else { return Err(InputFault::InvalidResult) };
            data.document = Some(original);
            result
        } else {
            serde_json::from_str(&encoded).map_err(|_| InputFault::InvalidResult)?
        };
        if let ScriptResult::Ready { data } = &mut response {
            match (&data.file, file_source) {
                (Some(descriptor), Some(alias)) => {
                    let snapshot = if let Some(form) = &sources.form {
                        form.data.file.clone()
                    } else {
                        match cache.lock().await.get(&(alias, Modality::File)) {
                            Some(Ok(InputRead::Found(original))) => original.file.clone(),
                            _ => None,
                        }
                    };
                    data.file = Some(snapshot.filter(|f| f.matches(descriptor)).ok_or(InputFault::InvalidResult)?);
                }
                (None, None) => {}
                _ => return Err(InputFault::InvalidResult),
            }
        }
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
    form: Option<Arc<FormInput>>,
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
            let form = form.clone();
            let js = ctx.clone();
            Promise::wrap_future(&ctx, async move {
                let kind = if alias == FORM_ALIAS { Some(Input::File) } else { sources.get(&alias).copied() };
                let source = if form.is_some() { FORM_ALIAS.into() } else { alias.clone() };
                let result = if let Some((kind, modality)) =
                    kind.and_then(|kind| {
                        read_modality(kind, &allowed, modality.as_deref())
                            .map(|modality| (kind, modality))
                    }) {
                    if let Some(form) = form {
                        Ok(form.read(modality))
                    } else if alias == FORM_ALIAS {
                        Ok(InputRead::Unavailable(InputMiss::Empty))
                    } else {
                        let mut cache = cache.lock().await;
                        let key = (alias.clone(), modality);
                        if let Some(result) = cache.get(&key) {
                            result.clone()
                        } else {
                            let result = read(alias, kind, modality).await;
                            cache.insert(key, result.clone());
                            result
                        }
                    }
                } else {
                    Err(InputFault::InvalidRead)
                };
                let value = match result {
                    Ok(InputRead::Found(data)) => {
                        let mut value = data.script_value();
                        if let Some(doc) = &data.document {
                            value["document"] = doc.input_value().ok_or_else(||
                                rquickjs::Error::new_from_js("document", "parsed input"))?;
                        }
                        let mut reply = json!({"status":"ok","source":source});
                        reply["data"] = value;
                        reply
                    }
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
    // The raw capability is only valid for an explicit, declared v7 read.
    if requested == Some("file") {
        return (kind == Input::File && allowed.contains(&Modality::File)).then_some(Modality::File);
    }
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
    let legacy_file = kind == Input::File && allowed.contains(&Modality::File);
    (!legacy_file && available.next().is_none()).then_some(first)
}
