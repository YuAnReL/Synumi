use crate::{
    host::copy_workflow_sample,
    module_host::ModuleHost,
    settings,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use synumi_refinement::modules::workflow::{
    self, AuthorKind, AuthorRequest, Input, Output, Report, Run, Sample, Workflow,
};
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
use uuid::Uuid;

const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_PACKAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_WORKFLOWS: usize = 32;
const HISTORY_LIMIT: usize = 10;
const DEFAULT_WORKFLOW_ID: &str = "78469c4e-9346-4b89-a614-76c1f5a421b7";

#[derive(Clone)]
pub(crate) struct SavedWorkflow {
    pub id: String,
    pub revision: String,
    pub source: Option<String>,
    pub profile: Option<String>,
    pub workflow: Workflow,
    pub shortcut: String,
    registered: Option<Shortcut>,
}

impl SavedWorkflow {
    fn value(&self) -> Value {
        json!({"id":self.id,"shortcut":self.shortcut,"workflow":self.workflow,"source":self.source,
            "profile":self.profile,"registered":self.registered.is_some(),"builtin":self.id == DEFAULT_WORKFLOW_ID})
    }

    fn stored(&self) -> Value {
        let mut value = json!({"id":self.id,"shortcut":self.shortcut,"source":self.source,"profile":self.profile});
        if self.revision.is_empty() {
            value["workflow"] = json!(self.workflow);
        } else {
            value["revision"] = json!(self.revision);
        }
        value
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    id: String,
    shortcut: String,
    revision: Option<String>,
    profile: Option<String>,
    source: Option<String>,
    workflow: Option<Workflow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Freeze {
    id: Option<String>,
    shortcut: String,
    source: Option<String>,
    profile: Option<String>,
    workflow: Workflow,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DebugRun {
    session: String,
    profile: Option<String>,
    source: Option<String>,
    workflow: Workflow,
    sample: Sample,
    #[serde(default)]
    real_actions: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Generate {
    request: AuthorRequest,
    session: String,
    id: Option<String>,
    profile: Option<String>,
    history: Option<String>,
    sample: Option<Sample>,
    #[serde(default)]
    include_trial: Option<String>,
}

pub struct Workflows {
    root: PathBuf,
    saved: Mutex<Vec<SavedWorkflow>>,
    freeze: tokio::sync::Mutex<()>,
    history: Mutex<()>,
}

impl Workflows {
    pub fn load(directory: &Path, shortcut: String, refinement: Value) -> Result<Self, &'static str> {
        let root = directory.join("modules");
        let records: Vec<Stored> =
            match workflow::read_bounded(&root.join("workflows.json"), MAX_FILE_BYTES) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "workflowReadFailed")?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
                Err(_) => return Err("workflowReadFailed"),
            };
        if records.iter().filter(|item| item.id != DEFAULT_WORKFLOW_ID).count() > MAX_WORKFLOWS {
            return Err("workflowReadFailed");
        }
        let mut saved: Vec<SavedWorkflow> = Vec::new();
        for record in records {
            if !valid_id(&record.id)
                || settings::shortcut(&record.shortcut).is_none()
                || saved.iter().any(|entry| entry.id == record.id)
            {
                return Err("workflowReadFailed");
            }
            let (workflow, revision) = match (record.workflow, record.revision) {
                (Some(workflow), None) => (workflow, String::new()),
                (None, Some(revision)) if valid_id(&revision) => {
                    let workflow = workflow::bundle::read_directory(&definition_path(
                        &root, &record.id, &revision,
                    ))?;
                    (workflow, revision)
                }
                _ => return Err("workflowReadFailed"),
            };
            workflow.validate()?;
            saved.push(SavedWorkflow {
                id: record.id,
                shortcut: record.shortcut,
                workflow,
                revision,
                profile: record.profile,
                source: record.source,
                registered: None,
            });
        }
        if !saved.iter().any(|entry| entry.id == DEFAULT_WORKFLOW_ID) {
            saved.insert(0, default_workflow(shortcut, refinement)?);
            fs::create_dir_all(&root).map_err(|_| "workflowSaveFailed")?;
            let bytes = serde_json::to_vec(&saved.iter().map(SavedWorkflow::stored).collect::<Vec<_>>())
                .map_err(|_| "workflowSaveFailed")?;
            if bytes.len() > MAX_FILE_BYTES {
                return Err("workflowLimit");
            }
            settings::replace(&root.join("workflows.json"), &bytes).map_err(|_| "workflowSaveFailed")?;
        }
        let store = Self {
            root,
            saved: Mutex::new(saved),
            freeze: Default::default(),
            history: Default::default(),
        };
        store.close_trials();
        Ok(store)
    }

    pub fn close_trials(&self) {
        let directory = self.root.join("trials");
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            if entry.file_name().to_str().is_some_and(valid_id)
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
            {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    pub fn register(&self, app: &AppHandle) -> bool {
        for item in self.saved.lock().unwrap().iter_mut() {
            if let Some((binding, _)) = settings::shortcut(&item.shortcut) {
                if app.global_shortcut().register(binding).is_ok() {
                    item.registered = Some(binding);
                }
            }
        }
        self.saved(DEFAULT_WORKFLOW_ID).is_ok_and(|item| item.registered.is_some())
    }

    pub fn default_shortcut(&self) -> String {
        self.saved(DEFAULT_WORKFLOW_ID).map_or_else(|_| settings::DEFAULT_SHORTCUT.into(), |item| item.shortcut)
    }

    fn saved(&self, id: &str) -> Result<SavedWorkflow, &'static str> {
        self.saved
            .lock()
            .unwrap()
            .iter()
            .find(|item| item.id == id)
            .cloned()
            .ok_or("workflowMissing")
    }

    pub fn for_shortcut(&self, id: u32) -> Option<SavedWorkflow> {
        self.saved
            .lock()
            .unwrap()
            .iter()
            .find(|item| item.registered.is_some_and(|binding| binding.id() == id))
            .cloned()
    }

    pub async fn invoke(
        &self,
        app: &AppHandle,
        module_host: Result<&ModuleHost, &'static str>,
        action: &str,
        value: Value,
    ) -> Result<Value, &'static str> {
        match action {
            "workflow_list" => Ok(Value::Array(self.saved.lock().unwrap().iter().map(|item| {
                json!({"id":item.id,"name":item.workflow.name,"shortcut":item.shortcut,"registered":item.registered.is_some(),
                    "builtin":item.id == DEFAULT_WORKFLOW_ID})
            }).collect())),
            "workflow_read" => self.saved(value.as_str().ok_or("workflowMissing")?).map(|item| item.value()),
            "workflow_profiles" => module_host?.workflow_profiles(),
            "workflow_profile_save" => module_host?.save_workflow_profile(value),
            "workflow_generate" => {
                let request = serde_json::from_value(value).map_err(|_| "workflowInvalidRequest")?;
                self.generate(app, module_host?, request).await
            }
            "workflow_debug" => {
                let request = serde_json::from_value(value).map_err(|_| "workflowInvalidDraft")?;
                self.debug(app, module_host?, request).await
            }
            "workflow_history" => {
                let item = self.saved(value.as_str().ok_or("workflowMissing")?)?;
                let _guard = self.history.lock().unwrap();
                Ok(json!(reports(&self.root.join("runs").join(item.id))))
            }
            "workflow_artifact" => self.artifact(&value),
            "workflow_session_close" => {
                if let Some(session) = value.as_str().filter(|value| valid_id(value)) {
                    let _ = fs::remove_dir_all(self.root.join("trials").join(session));
                }
                Ok(Value::Null)
            }
            "workflow_export" => {
                let item = self.saved(value.as_str().ok_or("workflowMissing")?)?;
                Ok(json!({"name":item.workflow.name,"bytes":STANDARD.encode(workflow::bundle::export(&item.workflow)?)}))
            }
            "workflow_import" => {
                let encoded = value.as_str().filter(|text| text.len() <= MAX_PACKAGE_BYTES.div_ceil(3) * 4)
                    .ok_or("workflowPackageInvalid")?;
                let bytes = STANDARD.decode(encoded).map_err(|_| "workflowPackageInvalid")?;
                Ok(json!(workflow::bundle::import(&bytes)?))
            }
            "workflow_freeze" => {
                let freeze = serde_json::from_value(value).map_err(|_| "workflowInvalidDraft")?;
                self.freeze(app, module_host?, freeze).await
            }
            _ => Err("workflowInvalidRequest"),
        }
    }

    async fn generate(
        &self,
        app: &AppHandle,
        host: &ModuleHost,
        mut generate: Generate,
    ) -> Result<Value, &'static str> {
        generate.request.validate()?;
        if !valid_id(&generate.session) {
            return Err("workflowInvalidRequest");
        }
        let selected = generate
            .id
            .as_deref()
            .map(|id| self.saved(id))
            .transpose()?;
        let history = if let (Some(item), Some(id)) = (&selected, &generate.history) {
            let record = self.report(&item.id, id)?;
            Some(bounded_context(&record))
        } else {
            None
        };
        let trial = if let Some(id) = &generate.include_trial {
            let record = read_report(&self.trial_directory(&generate.session, id)?)?;
            Some(bounded_context(&record))
        } else {
            None
        };
        let mut context = json!({"selected_run":history,"selected_trial":trial,
            "sample_available":generate.sample.is_some()});
        let profile = generate.profile.as_deref();
        let mut reply = host
            .author_workflow(&generate.request, profile, &context)
            .await?;
        match reply.kind {
            AuthorKind::ReadWorkflow => {
                context["read_workflow"] = json!(selected
                    .map(|item| item.workflow)
                    .or_else(|| generate.request.draft.clone()));
            }
            AuthorKind::DebugWorkflow => {
                context["debug_workflow"] =
                    match (generate.request.draft.clone(), generate.sample.take()) {
                        (Some(workflow), Some(sample)) => {
                            let debug = self
                                .debug(
                                    app,
                                    host,
                                    DebugRun {
                                        session: generate.session,
                                        profile: generate.profile.clone(),
                                        source: None,
                                        workflow,
                                        sample,
                                        real_actions: false,
                                    },
                                )
                                .await;
                            match debug {
                                Ok(record) => json!(bounded_context(&record)),
                                Err(error) => json!({"error":error}),
                            }
                        }
                        _ => json!({"error":"workflowSampleRequired"}),
                    };
            }
            _ => return Ok(json!(reply)),
        }
        context["tool_calls_remaining"] = json!(0);
        reply = host
            .author_workflow(&generate.request, profile, &context)
            .await?;
        Ok(json!(reply))
    }

    async fn debug(
        &self,
        app: &AppHandle,
        host: &ModuleHost,
        run: DebugRun,
    ) -> Result<Value, &'static str> {
        run.workflow.validate()?;
        let id = Uuid::new_v4().to_string();
        let directory = self.trial_directory(&run.session, &id)?;
        fs::create_dir_all(&directory).map_err(|_| "workflowWorkspaceFailed")?;
        let (source, modalities) = run.workflow.input().ok_or("workflowEndpoints")?;
        let input = match (source, run.source.as_deref()) {
            (Input::File, Some(path)) if Path::new(path).is_absolute() => {
                workflow::file_input(&directory, Path::new(path), modalities)
            }
            _ => workflow::sample_input(&directory, run.sample, modalities),
        };
        let mut result = match input {
            Ok(data) => {
                host.run_workflow(
                    &run.workflow,
                    data,
                    &directory,
                    run.profile.as_deref(),
                    run.real_actions,
                )
                .await
            }
            Err(error) => Run::input_error(&run.workflow, error),
        };
        if let Some(action) = result.report.action {
            let text = result
                .data
                .as_ref()
                .and_then(|data| data.text.as_deref())
                .unwrap_or_default();
            result.report.delivery = Some(match (action, run.real_actions) {
                (Output::Show, _) => "displayed",
                (Output::Copy, true) => {
                    let (reply, copied) = tokio::sync::oneshot::channel();
                    let text = text.to_owned();
                    let handle = app.clone();
                    app.run_on_main_thread(move || {
                        let _ = reply.send(copy_workflow_sample(&handle, &text));
                    })
                    .map_err(|_| "workflowCopyFailed")?;
                    if copied.await.unwrap_or(false) {
                        "executed"
                    } else {
                        result.report.error = Some("workflowCopyFailed");
                        "failed"
                    }
                }
                _ => "preview",
            });
        }
        let record = json!({"id":id,"started":now(),"report":result.report,
            "result":result.data.and_then(|data|data.text),"artifacts":artifacts(&directory)});
        save_report(&directory, &record)?;
        Ok(record)
    }

    fn trial_directory(&self, session: &str, id: &str) -> Result<PathBuf, &'static str> {
        if !valid_id(session) || !valid_id(id) {
            return Err("workflowInvalidRequest");
        }
        Ok(self.root.join("trials").join(session).join(id))
    }

    fn report(&self, workflow: &str, id: &str) -> Result<Value, &'static str> {
        if !valid_id(workflow) || !valid_id(id) {
            return Err("workflowMissing");
        }
        read_report(&self.root.join("runs").join(workflow).join(id))
    }

    fn artifact(&self, value: &Value) -> Result<Value, &'static str> {
        let id = value["id"]
            .as_str()
            .filter(|id| valid_id(id))
            .ok_or("workflowMissing")?;
        let directory = if let Some(session) = value["session"].as_str() {
            self.trial_directory(session, id)?
        } else {
            let item = self.saved(value["workflow"].as_str().ok_or("workflowMissing")?)?;
            self.root.join("runs").join(item.id).join(id)
        };
        let name = value["name"].as_str().ok_or("workflowMissing")?;
        if !artifacts(&directory).iter().any(|item| item == name) {
            return Err("workflowMissing");
        }
        let bytes = workflow::read_bounded(&directory.join(name), 16 * 1024 * 1024)
            .map_err(|_| "workflowReadFailed")?;
        Ok(json!(STANDARD.encode(bytes)))
    }

    pub fn start(&self, item: &SavedWorkflow) -> Result<FormalRun<'_>, &'static str> {
        let id = Uuid::new_v4().to_string();
        let root = self.root.join("runs").join(&item.id);
        let directory = root.join(&id);
        fs::create_dir_all(&directory).map_err(|_| "workflowWorkspaceFailed")?;
        Ok(FormalRun {
            store: self,
            root,
            directory,
            id,
            revision: item.revision.clone(),
            started: now(),
            report: None,
            outcome: "cancelled",
        })
    }

    async fn freeze(
        &self,
        app: &AppHandle,
        host: &ModuleHost,
        freeze: Freeze,
    ) -> Result<Value, &'static str> {
        freeze.workflow.validate()?;
        let source = freeze.source.filter(|path| !path.trim().is_empty());
        if freeze
            .workflow
            .input()
            .is_some_and(|(source, _)| source == Input::File)
            && !source
                .as_deref()
                .is_some_and(|path| Path::new(path).is_absolute() && Path::new(path).is_file())
        {
            return Err("workflowFileSourceRequired");
        }
        if freeze.profile.is_some()
            || freeze
                .workflow
                .nodes
                .iter()
                .any(|node| node.kind.model_modalities().is_some())
        {
            let capabilities = host.workflow_capabilities(freeze.profile.as_deref())?;
            if freeze.workflow.nodes.iter().filter_map(|node| node.kind.model_modalities())
                .flatten().any(|kind| !capabilities.contains(kind)) {
                return Err("workflowModelModality");
            }
        }
        let (binding, shortcut) =
            settings::shortcut(&freeze.shortcut).ok_or("workflowInvalidShortcut")?;
        let _guard = self.freeze.lock().await;
        let mut next = self.saved.lock().unwrap().clone();
        let index = match &freeze.id {
            Some(id) => next
                .iter()
                .position(|item| &item.id == id)
                .ok_or("workflowMissing")?,
            None if next.len() > MAX_WORKFLOWS => return Err("workflowLimit"),
            None => next.len(),
        };
        if next.iter().enumerate().any(|(position, item)| {
                position != index
                    && settings::shortcut(&item.shortcut).is_some_and(|(old, _)| old == binding)
            })
        {
            return Err("workflowShortcutUnavailable");
        }
        let old = next.get(index).and_then(|item| item.registered);
        let item = SavedWorkflow {
            id: freeze.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
            revision: Uuid::new_v4().to_string(),
            shortcut,
            workflow: freeze.workflow,
            source,
            profile: freeze.profile,
            registered: Some(binding),
        };
        if index == next.len() {
            next.push(item.clone());
        } else {
            next[index] = item.clone();
        }
        let bytes = serde_json::to_vec(&next.iter().map(SavedWorkflow::stored).collect::<Vec<_>>())
            .map_err(|_| "workflowSaveFailed")?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err("workflowLimit");
        }
        let directory = definition_path(&self.root, &item.id, &item.revision);
        fs::create_dir_all(directory.parent().ok_or("workflowSaveFailed")?)
            .map_err(|_| "workflowSaveFailed")?;
        if workflow::bundle::write_directory(&item.workflow, &directory).is_err() {
            let _ = fs::remove_dir_all(&directory);
            return Err("workflowSaveFailed");
        }
        let changed = old != Some(binding);
        if changed && app.global_shortcut().register(binding).is_err() {
            let _ = fs::remove_dir_all(&directory);
            return Err("workflowShortcutUnavailable");
        }
        if settings::replace(&self.root.join("workflows.json"), &bytes).is_err() {
            if changed {
                let _ = app.global_shortcut().unregister(binding);
            }
            let _ = fs::remove_dir_all(&directory);
            return Err("workflowSaveFailed");
        }
        *self.saved.lock().unwrap() = next;
        if let Some(old) = old.filter(|_| changed) {
            let _ = app.global_shortcut().unregister(old);
        }
        Ok(item.value())
    }
}

fn default_workflow(shortcut: String, options: Value) -> Result<SavedWorkflow, &'static str> {
    let workflow = workflow::default_polish(&options);
    workflow.validate()?;
    Ok(SavedWorkflow {
        id: DEFAULT_WORKFLOW_ID.into(),
        revision: String::new(),
        workflow,
        shortcut,
        source: None,
        profile: None,
        registered: None,
    })
}

pub(crate) struct FormalRun<'a> {
    store: &'a Workflows,
    root: PathBuf,
    pub directory: PathBuf,
    id: String,
    revision: String,
    started: u64,
    report: Option<Report>,
    outcome: &'static str,
}

impl FormalRun<'_> {
    pub fn mark(&mut self, report: Report) {
        self.outcome = if report.error.is_some() {
            "failed"
        } else {
            "ok"
        };
        self.report = Some(report);
    }

    pub fn failed(&mut self, workflow: &Workflow, error: &'static str) {
        if let Some(report) = self.report.as_mut() {
            report.error.get_or_insert(error);
            self.outcome = "failed";
        } else {
            self.mark(Run::input_error(workflow, error).report);
        }
    }

    pub fn delivered(&mut self, delivery: &'static str) {
        if let Some(report) = self.report.as_mut() {
            report.delivery = Some(delivery);
        }
    }
}

impl Drop for FormalRun<'_> {
    fn drop(&mut self) {
        let _guard = self.store.history.lock().unwrap();
        let record = json!({"id":self.id,"started":self.started,"revision":self.revision,"status":self.outcome,
            "report":self.report,"artifacts":artifacts(&self.directory)});
        if save_report(&self.directory, &record).is_err() {
            let _ = fs::remove_dir_all(&self.directory);
            return;
        }
        for record in reports(&self.root).iter().skip(HISTORY_LIMIT) {
            if let Some(id) = record["id"].as_str().filter(|id| valid_id(id)) {
                let _ = fs::remove_dir_all(self.root.join(id));
            }
        }
    }
}

fn definition_path(root: &Path, id: &str, revision: &str) -> PathBuf {
    root.join("definitions").join(id).join(revision)
}

fn valid_id(id: &str) -> bool {
    id.len() == 36 && Uuid::parse_str(id).is_ok()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn bounded_context(value: &Value) -> String {
    let mut text = value.to_string();
    if text.len() > 32768 {
        text.truncate(text.floor_char_boundary(32768));
    }
    text
}

fn save_report(directory: &Path, value: &Value) -> Result<(), &'static str> {
    let bytes = serde_json::to_vec(value).map_err(|_| "workflowSaveFailed")?;
    settings::replace(&directory.join(".synumi-run.json"), &bytes).map_err(|_| "workflowSaveFailed")
}

fn read_report(directory: &Path) -> Result<Value, &'static str> {
    let bytes = workflow::read_bounded(&directory.join(".synumi-run.json"), 8 * 1024 * 1024)
        .map_err(|_| "workflowReadFailed")?;
    serde_json::from_slice(&bytes).map_err(|_| "workflowReadFailed")
}

fn artifacts(directory: &Path) -> Vec<String> {
    let mut paths: Vec<_> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            (!name.starts_with(".synumi-") && entry.file_type().ok()?.is_file()).then_some(name)
        })
        .collect();
    paths.sort_unstable();
    paths.truncate(128);
    paths
}

fn reports(root: &Path) -> Vec<Value> {
    let mut records: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let id = entry.file_name().into_string().ok()?;
            if !valid_id(&id) || !entry.file_type().ok()?.is_dir() {
                return None;
            }
            let record = read_report(&entry.path()).ok()?;
            (record["id"] == id).then_some(record)
        })
        .collect();
    records.sort_by(|first, second| {
        second["started"]
            .as_u64()
            .cmp(&first["started"].as_u64())
            .then_with(|| second["id"].as_str().cmp(&first["id"].as_str()))
    });
    records
}
