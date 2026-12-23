use crate::{
    host::copy_workflow_sample,
    module_host::ModuleHost,
    settings,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use synumi_refinement::{NodeEfforts, OutputTokenLimit};
use synumi_refinement::modules::workflow::{
    self, AuthorRequest, Input, LaunchCondition, Output, Report, Run, Sample, Workflow,
};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
use uuid::Uuid;

pub(crate) mod acquisition;
mod authoring;
pub(crate) mod document_upload;
mod records;
mod test_cases;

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
    pub max_output_tokens: OutputTokenLimit,
    pub node_efforts: NodeEfforts,
    pub workflow: Workflow,
    pub shortcut: String,
    pub input_bindings: acquisition::Bindings,
    launch_condition: LaunchCondition,
    registered: Option<Shortcut>,
}

impl SavedWorkflow {
    pub(crate) fn is_builtin(&self) -> bool {
        self.id == DEFAULT_WORKFLOW_ID
    }

    pub(crate) fn opens_form(&self) -> bool {
        self.launch_condition == LaunchCondition::OpenForm
    }

    fn editor_workflow(&self) -> (Cow<'_, Workflow>, bool) {
        if !self.is_builtin() {
            return (Cow::Borrowed(&self.workflow), false);
        }
        let draft = workflow::upgrade_polish_draft(&self.workflow)
            .map_or(Cow::Borrowed(&self.workflow), Cow::Owned);
        match workflow::upgrade_polish_input(&draft) {
            Some(upgraded) => (Cow::Owned(upgraded), true),
            None => (draft, false),
        }
    }

    fn check_builtin_definition(&self, proposed: &Workflow) -> Result<(), &'static str> {
        let mut expected = self.editor_workflow().0.into_owned();
        for (key, parameter) in &mut expected.parameters {
            if let Some(update) = proposed.parameters.get(key) {
                parameter.value.clone_from(&update.value);
            }
        }
        if json!(expected) != json!(proposed) {
            return Err("workflowBuiltinReadOnly");
        }
        Ok(())
    }

    fn value(&self) -> Value {
        let (draft, input_migration) = self.editor_workflow();
        json!({"id":self.id,"revision":self.revision,"shortcut":self.shortcut,"workflow":draft,
            "node_efforts":self.node_efforts,
            "max_output_tokens":self.max_output_tokens,
            "source":self.source,"input_bindings":self.input_bindings,"profile":self.profile,"launch_condition":self.launch_condition,
            "registered":self.registered.is_some(),"builtin":self.is_builtin(),"input_migration":input_migration})
    }

    fn stored(&self) -> Value {
        let mut value = json!({"id":self.id,"shortcut":self.shortcut,"source":self.source,"profile":self.profile,
            "max_output_tokens":self.max_output_tokens,
            "launch_condition":self.launch_condition});
        if !self.node_efforts.is_empty() {
            value["node_efforts"] = json!(self.node_efforts);
        }
        if self.is_builtin() && !self.shortcut.is_empty() {
            value["shortcut_user_set"] = json!(true);
        }
        if !self.input_bindings.is_empty() {
            value["input_bindings"] = json!(self.input_bindings);
        }
        if self.revision.is_empty() {
            value["workflow"] = json!(self.workflow);
        } else {
            value["revision"] = json!(self.revision);
        }
        value
    }
}

fn validate_node_efforts(workflow: Option<&Workflow>, efforts: &NodeEfforts) -> Result<(), &'static str> {
    if efforts.keys().all(|id| workflow.is_some_and(|graph| graph.nodes.iter()
        .any(|node| node.id == *id && node.kind.model_modalities().is_some()))) {
        Ok(())
    } else {
        Err("workflowInvalidRequest")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    id: String,
    #[serde(default)]
    shortcut: String,
    #[serde(default)]
    shortcut_user_set: bool,
    revision: Option<String>,
    profile: Option<String>,
    #[serde(default)]
    max_output_tokens: OutputTokenLimit,
    #[serde(default)]
    node_efforts: NodeEfforts,
    source: Option<String>,
    workflow: Option<Workflow>,
    #[serde(default)]
    launch_condition: LaunchCondition,
    #[serde(default)]
    input_bindings: acquisition::Bindings,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Freeze {
    id: Option<String>,
    session: Option<String>,
    #[serde(default)]
    shortcut: String,
    source: Option<String>,
    profile: Option<String>,
    #[serde(default)]
    max_output_tokens: OutputTokenLimit,
    #[serde(default)]
    node_efforts: NodeEfforts,
    workflow: Workflow,
    launch_condition: Option<LaunchCondition>,
    #[serde(default)]
    entry_bindings: acquisition::BindingIds,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DebugRun {
    session: String,
    workflow_id: Option<String>,
    profile: Option<String>,
    #[serde(default)]
    max_output_tokens: OutputTokenLimit,
    #[serde(default)]
    node_efforts: NodeEfforts,
    source: Option<String>,
    #[serde(default)]
    choose_file: bool,
    workflow: Workflow,
    sample: Sample,
    #[serde(default)]
    real_actions: bool,
    #[serde(skip)]
    author: Option<authoring::TrialMetadata>,
    #[serde(skip)]
    test_case: Option<Arc<test_cases::TestCase>>,
    #[serde(skip)]
    replay_of: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalRename {
    previous_name: String,
    revision: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Generate {
    local_rename: Option<LocalRename>,
    request: AuthorRequest,
    #[serde(default)]
    launch_condition: LaunchCondition,
    #[serde(default)]
    launch_edited: bool,
    session: String,
    request_id: String,
    id: Option<String>,
    profile: Option<String>,
    #[serde(default)]
    max_output_tokens: OutputTokenLimit,
    #[serde(default)]
    node_efforts: NodeEfforts,
    history: Option<String>,
    sample: Option<Sample>,
    #[serde(default)]
    input_file: Option<String>,
    #[serde(default)]
    include_trial: Option<String>,
    #[serde(default)]
    dependency_error: Option<String>,
    #[serde(default)]
    entry_bindings: acquisition::BindingIds,
}

pub struct Workflows {
    root: PathBuf,
    // A trigger holds its revision even if the user freezes a newer one.
    saved: Mutex<Vec<Arc<SavedWorkflow>>>,
    freeze: tokio::sync::Mutex<()>,
    launcher_binding: Mutex<Option<Shortcut>>,
    history: Mutex<()>,
    test_cases: Mutex<()>,
    authoring: authoring::AuthorSessions,
    entries: Result<acquisition::InputEntries, &'static str>,
    input_diagnostics: Mutex<HashMap<String, acquisition::ShortcutDiagnostic>>,
}

impl Workflows {
    pub fn load(directory: &Path, legacy_shortcut: String, refinement: Value) -> Result<Self, &'static str> {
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
        let mut changed = false;
        for mut record in records {
            if !valid_id(&record.id)
                || (!record.shortcut.is_empty() && settings::shortcut(&record.shortcut).is_none())
                || saved.iter().any(|entry| entry.id == record.id)
            {
                return Err("workflowReadFailed");
            }
            if record.id == DEFAULT_WORKFLOW_ID && !record.shortcut_user_set
                && was_default_polish_shortcut(&record.shortcut)
            {
                record.shortcut.clear();
                changed = true;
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
            validate_node_efforts(Some(&workflow), &record.node_efforts)?;
            let launch_condition = record.launch_condition;
            if !acquisition::bindings_valid(&workflow, &record.input_bindings, false) {
                return Err("workflowInputBindings");
            }
            saved.push(SavedWorkflow {
                id: record.id,
                shortcut: record.shortcut,
                workflow,
                revision,
                profile: record.profile,
                max_output_tokens: record.max_output_tokens,
                node_efforts: record.node_efforts,
                source: record.source,
                input_bindings: record.input_bindings,
                launch_condition,
                registered: None,
            });
        }
        if !saved.iter().any(|entry| entry.id == DEFAULT_WORKFLOW_ID) {
            let shortcut = if was_default_polish_shortcut(&legacy_shortcut) {
                String::new()
            } else {
                legacy_shortcut
            };
            saved.insert(0, default_workflow(shortcut, refinement)?);
            changed = true;
        }
        if changed {
            fs::create_dir_all(&root).map_err(|_| "workflowSaveFailed")?;
            let bytes = serde_json::to_vec(&saved.iter().map(SavedWorkflow::stored).collect::<Vec<_>>())
                .map_err(|_| "workflowSaveFailed")?;
            if bytes.len() > MAX_FILE_BYTES {
                return Err("workflowLimit");
            }
            settings::replace(&root.join("workflows.json"), &bytes).map_err(|_| "workflowSaveFailed")?;
        }
        let store = Self {
            entries: acquisition::InputEntries::load(&root),
            input_diagnostics: Default::default(),
            root,
            saved: Mutex::new(saved.into_iter().map(Arc::new).collect()),
            freeze: Default::default(),
            launcher_binding: Default::default(),
            history: Default::default(),
            test_cases: Default::default(),
            authoring: Default::default(),
        };
        store.close_trials();
        Ok(store)
    }

    pub fn close_trials(&self) {
        let active = self.authoring.close_all();
        let directory = self.root.join("trials");
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            if entry.file_name().to_str().is_some_and(|id| valid_id(id) && !active.contains(id))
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
                    Arc::make_mut(item).registered = Some(binding);
                }
            }
        }
        let label = app.state::<settings::Settings>().launcher_shortcut();
        if let Some((binding, _)) = settings::shortcut(&label) {
            if !self.uses_direct_shortcut(binding) && app.global_shortcut().register(binding).is_ok() {
                *self.launcher_binding.lock().unwrap() = Some(binding);
            }
        }
        self.launcher_binding.lock().unwrap().is_some()
    }

    pub fn launcher_state(&self, settings: &settings::Settings) -> Value {
        json!({"shortcut": settings.launcher_shortcut(), "registered": self.launcher_binding.lock().unwrap().is_some()})
    }

    pub fn is_launcher_shortcut(&self, id: u32) -> bool {
        self.launcher_binding.lock().unwrap().is_some_and(|binding| binding.id() == id)
    }

    fn uses_direct_shortcut(&self, binding: Shortcut) -> bool {
        self.saved.lock().unwrap().iter().any(|item| {
            settings::shortcut(&item.shortcut).is_some_and(|(configured, _)| configured == binding)
        })
    }

    pub async fn change_launcher_shortcut(&self, app: &AppHandle, value: &Value) -> Result<Value, &'static str> {
        let (binding, label) = value.as_str().and_then(settings::shortcut).ok_or("workflowInvalidShortcut")?;
        let _guard = self.freeze.lock().await;
        if self.uses_direct_shortcut(binding) {
            return Err("workflowShortcutUnavailable");
        }
        let old = *self.launcher_binding.lock().unwrap();
        let changed = old != Some(binding);
        if changed {
            app.global_shortcut().register(binding).map_err(|_| "workflowShortcutUnavailable")?;
        }
        let settings = app.state::<settings::Settings>();
        if let Err(error) = settings.save_launcher_shortcut(label).await {
            if changed {
                let _ = app.global_shortcut().unregister(binding);
            }
            return Err(error);
        }
        *self.launcher_binding.lock().unwrap() = Some(binding);
        if let Some(old) = old.filter(|_| changed) {
            let _ = app.global_shortcut().unregister(old);
        }
        Ok(self.launcher_state(&settings))
    }

    pub fn launch_candidates(&self) -> Vec<Arc<SavedWorkflow>> {
        self.saved.lock().unwrap().clone()
    }

    pub fn is_current(&self, item: &SavedWorkflow) -> bool {
        self.saved(&item.id).is_ok_and(|current| std::ptr::eq(current.as_ref(), item))
    }

    fn saved(&self, id: &str) -> Result<Arc<SavedWorkflow>, &'static str> {
        self.saved
            .lock()
            .unwrap()
            .iter()
            .find(|item| item.id == id)
            .cloned()
            .ok_or("workflowMissing")
    }

    fn check_builtin_draft(&self, id: Option<&str>, workflow: &Workflow) -> Result<(), &'static str> {
        if let Some(id) = id.filter(|id| *id == DEFAULT_WORKFLOW_ID) {
            self.saved(id)?.check_builtin_definition(workflow)?;
        }
        Ok(())
    }

    pub fn for_shortcut(&self, id: u32) -> Option<Arc<SavedWorkflow>> {
        self.saved
            .lock()
            .unwrap()
            .iter()
            .find(|item| item.registered.is_some_and(|binding| binding.id() == id))
            .cloned()
    }

    pub(crate) fn capture_workspace(&self) -> Result<Arc<acquisition::CaptureWorkspace>, &'static str> {
        acquisition::CaptureWorkspace::create(&self.root)
    }

    pub(crate) fn input_diagnostic(&self, item: &SavedWorkflow, request_id: u64, result: workflow::InputDiagnostic) {
        let mut diagnostics = self.input_diagnostics.lock().unwrap();
        if diagnostics.get(&item.id).is_none_or(|prior| prior.request_id < request_id) {
            diagnostics.insert(item.id.clone(), acquisition::ShortcutDiagnostic {
                request_id, revision: item.revision.clone(), result,
            });
        }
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
            "workflow_input_methods" => Ok(acquisition::entry_capabilities()),
            "workflow_input_entries" => Ok(json!(self.entries.as_ref().map_err(|error| *error)?.list())),
            "workflow_input_entry_save" => {
                let edit = serde_json::from_value(value).map_err(|_| "workflowInputEntryInvalid")?;
                self.entries.as_ref().map_err(|error| *error)?.save(edit).map(|entry| json!(entry))
            }
            "workflow_input_entry_choose_file" => document_upload::choose_input(app, value.as_str()).await,
            "workflow_input_entry_probe" => {
                let probe = serde_json::from_value(value).map_err(|_| "workflowInvalidRequest")?;
                self.entries.as_ref().map_err(|error| *error)?.probe_entry(app, self.capture_workspace()?, probe).await
            }
            "workflow_input_probe" => {
                let probe = serde_json::from_value(value).map_err(|_| "workflowInvalidDraft")?;
                self.entries.as_ref().map_err(|error| *error)?.probe_workflow(app, self.capture_workspace()?, probe).await
            }
            "workflow_input_diagnostic" => {
                let item = self.saved(value.as_str().ok_or("workflowMissing")?)?;
                Ok(json!(self.input_diagnostics.lock().unwrap().get(&item.id)))
            }
            "workflow_profiles" => module_host?.workflow_profiles(
                value["pin_default"] == true, value["selected"].as_str(),
            ),
            "workflow_profile_save" => module_host?.save_workflow_profile(value),
            "workflow_test_case_get" => {
                let address = serde_json::from_value(value).map_err(|_| "workflowInvalidRequest")?;
                Ok(json!(self.load_test_case(&address)?.map(|case| case.view())))
            }
            "workflow_test_case_save" => {
                let edit = serde_json::from_value(value).map_err(|_| "workflowInvalidRequest")?;
                self.edit_test_case(edit)
            }
            "workflow_report_view" => self.report_view(&value),
            "workflow_report_node" => self.report_node(&value),
            "workflow_report_media" => self.report_media(&value),
            "workflow_replay" => self.replay(app, module_host?, value).await,
            "workflow_test_case_adopt" => self.adopt_test_case(value),
            "workflow_dependencies_status" => {
                let workflow = serde_json::from_value(value).map_err(|_| "workflowInvalidDraft")?;
                Ok(json!(module_host?.dependencies_ready(&workflow)))
            }
            "workflow_dependencies_prepare" => {
                let dependencies = serde_json::from_value(value).map_err(|_| "workflowDependenciesInvalid")?;
                Ok(module_host?.prepare_dependencies(dependencies).await)
            }
            "workflow_generate" => {
                let request: Generate = serde_json::from_value(value).map_err(|_| "workflowInvalidRequest")?;
                if request.id.as_deref() == Some(DEFAULT_WORKFLOW_ID) {
                    return Err("workflowBuiltinReadOnly");
                }
                self.generate(app, module_host?, request).await
            }
            "workflow_debug" => {
                let request = serde_json::from_value(value).map_err(|_| "workflowInvalidDraft")?;
                self.manual_debug(app, module_host?, request).await
            }
            "workflow_history" => {
                let item = self.saved(value.as_str().ok_or("workflowMissing")?)?;
                let _guard = self.history.lock().unwrap();
                Ok(json!(reports(&self.root.join("runs").join(&item.id))))
            }
            "workflow_artifact" => self.artifact(&value),
            "workflow_agent_cancel" => {
                self.authoring.cancel(&value);
                Ok(Value::Null)
            }
            "workflow_session_close" => {
                if let Some(session) = value.as_str().filter(|value| valid_id(value)) {
                    if !self.authoring.close(session) {
                        let _ = fs::remove_dir_all(self.root.join("trials").join(session));
                    }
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

    async fn debug(
        &self,
        app: &AppHandle,
        host: &ModuleHost,
        mut run: DebugRun,
    ) -> Result<Value, &'static str> {
        self.check_builtin_draft(run.workflow_id.as_deref(), &run.workflow)?;
        run.workflow.validate()?;
        validate_node_efforts(Some(&run.workflow), &run.node_efforts)?;
        if run.test_case.is_none() && run.sample.is_empty() && run.source.is_none() {
            let address = test_cases::CaseAddress { session: run.session.clone(), workflow: run.workflow_id.clone() };
            if let Some(case) = self.load_test_case(&address)?.filter(|case| !case.sample.is_empty()) {
                run.sample = case.sample.clone();
                run.test_case = Some(Arc::new(case));
            }
        }
        let attachment = if run.choose_file {
            let modality = run.workflow.attachment_modality().ok_or("workflowInvalidRequest")?;
            if run.author.is_some() || run.replay_of.is_some() {
                return Err("workflowInvalidRequest");
            }
            let selected = acquisition::choose_file(app).await?;
            let Some(path) = selected.as_str().map(PathBuf::from) else { return Ok(Value::Null) };
            Some(document_upload::select_input(path, modality).await?)
        } else if let Some(file) = run.author.as_ref().and_then(|author| author.file.clone()) {
            let mut data = workflow::Data::default();
            match run.workflow.attachment_modality() {
                Some(workflow::Modality::Document) => data.document = Some(file.parse_document()?),
                Some(workflow::Modality::File) => data.file = Some(file),
                _ => return Err("workflowInvalidRequest"),
            }
            Some(data)
        } else {
            None
        };
        let id = Uuid::new_v4().to_string();
        let directory = self.trial_directory(&run.session, &id)?;
        let workspace = directory.join("workspace");
        let trace = directory.join("trace");
        fs::create_dir_all(&workspace).map_err(|_| "workflowWorkspaceFailed")?;
        let preview_launch = run.author.as_ref()
            .filter(|_| run.replay_of.is_none() && run.workflow.scripted_input().is_some())
            .map(|author| author.launch_condition);
        let no_data_diagnostic = if let Some(launch) = preview_launch {
            Some(acquisition::preview_input(&run.workflow, &workspace, None, launch).await.diagnostic())
        } else { None };
        let (_, modalities) = run.workflow.input_spec().ok_or("workflowEndpoints")?;
        let input = match (run.workflow.input(), run.source.as_deref()) {
            (Some((Input::File, _)), Some(path)) if Path::new(path).is_absolute() => {
                workflow::file_input(&workspace, Path::new(path), modalities)
            }
            _ if attachment.is_some() && run.sample.is_empty() => Ok(workflow::Data::default()),
            _ => workflow::sample_input(&workspace, run.sample, modalities),
        };
        let mut sample_diagnostic = None;
        let input = input.map(|mut data| {
            if let Some(attachment) = attachment {
                data.file = attachment.file;
                data.document = attachment.document;
            }
            data
        });
        let preview_launch = preview_launch.or_else(|| {
            (run.replay_of.is_none() && (run.workflow.interactive_input().is_some() || run.workflow.attachment_modality().is_some()))
                .then_some(LaunchCondition::OpenForm)
        });
        let input = match (input, preview_launch) {
            (Ok(data), Some(launch)) => {
                let result = acquisition::preview_input(&run.workflow, &workspace, Some(data), launch).await;
                sample_diagnostic = Some(result.diagnostic());
                match result {
                    workflow::InputOutcome::Ready { data, .. } => Ok(data),
                    workflow::InputOutcome::NoMatch(_) => Err("workflowInputNoMatch"),
                    workflow::InputOutcome::Error(code) => Err(acquisition::fault_message(code)),
                }
            }
            (Ok(data), None) if run.workflow.scripted_input().is_some() || run.workflow.interactive_input().is_some() => {
                match workflow::validate_acquired_input(&run.workflow, &workspace, &data) {
                    Ok(None) => Ok(data),
                    Ok(Some(details)) => {
                        sample_diagnostic = Some(workflow::InputDiagnostic::NoMatch(details));
                        Err("workflowInputRequired")
                    }
                    Err(code) => {
                        sample_diagnostic = Some(workflow::InputDiagnostic::Error { code });
                        Err("workflowInvalidMedia")
                    }
                }
            }
            (input, _) => input,
        };
        let mut result = match input {
            Ok(data) => {
                host.run_workflow(
                    &run.workflow,
                    data,
                    &workspace,
                    &trace,
                    run.profile.as_deref(),
                    run.max_output_tokens,
                    &run.node_efforts,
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
        let output = result.data.and_then(|data|data.text);
        let mut record = json!({"id":id,"started":now(),"report":result.report,"replay_of":run.replay_of,
            "revision":authoring::draft_revision(Some(&run.workflow), run.profile.as_deref(), run.max_output_tokens, &run.node_efforts),
            "node_efforts":run.node_efforts,
            "max_output_tokens":run.max_output_tokens,
            "trace_available":trace.join("input.json").is_file(),
            "result":output,"artifacts":artifacts(&workspace)});
        if no_data_diagnostic.is_some() || sample_diagnostic.is_some() {
            record["input_acquisition"] = json!({"sample":sample_diagnostic,"empty":no_data_diagnostic});
        }
        if let Some(author) = run.author {
            record["launch_condition"] = json!(author.launch_condition);
            record["revision"] = json!(author.revision);
            record["request_id"] = json!(author.request);
        }
        if let Some(case) = run.test_case {
            record["test_case"] = case.snapshot();
            record["sample_id"] = json!(case.id);
            record["sample_source"] = json!(if case.input_source == test_cases::CaseSource::Agent { "generated" } else { "provided" });
            evaluate_test_case(&mut record, &case);
        }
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
            self.root.join("runs").join(&item.id).join(id)
        };
        let directory = artifact_workspace(&directory);
        let name = value["name"].as_str().ok_or("workflowMissing")?;
        if !artifacts(&directory).iter().any(|item| item == name) {
            return Err("workflowMissing");
        }
        let bytes = workflow::read_workspace_file(&directory, name, 16 * 1024 * 1024)
            .map_err(|_| "workflowReadFailed")?;
        Ok(json!(STANDARD.encode(bytes)))
    }

    pub fn start(&self, item: &SavedWorkflow) -> Result<FormalRun<'_>, &'static str> {
        self.start_with_workspace(item, None)
    }

    pub(crate) fn start_with_workspace(
        &self, item: &SavedWorkflow, captured: Option<&Path>,
    ) -> Result<FormalRun<'_>, &'static str> {
        let id = Uuid::new_v4().to_string();
        let root = self.root.join("runs").join(&item.id);
        let directory = root.join(&id);
        let workspace = directory.join("workspace");
        if let Some(captured) = captured {
            fs::create_dir_all(&directory).map_err(|_| "workflowWorkspaceFailed")?;
            if fs::rename(captured, &workspace).is_err() {
                let _ = fs::remove_dir(&directory);
                return Err("workflowWorkspaceFailed");
            }
        } else {
            fs::create_dir_all(&workspace).map_err(|_| "workflowWorkspaceFailed")?;
        }
        Ok(FormalRun {
            store: self,
            root,
            directory,
            workspace,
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
        let _guard = self.freeze.lock().await;
        self.check_builtin_draft(freeze.id.as_deref(), &freeze.workflow)?;
        freeze.workflow.validate()?;
        validate_node_efforts(Some(&freeze.workflow), &freeze.node_efforts)?;
        host.check_node_efforts(&freeze.workflow, freeze.profile.as_deref(), &freeze.node_efforts)?;
        let launch_condition = freeze.launch_condition.unwrap_or_default();
        let needs_sources = launch_condition == LaunchCondition::MatchInput;
        let input_bindings = if freeze.workflow.scripted_input().is_some() {
            self.entries.as_ref().map_err(|error| *error)?.resolve(&freeze.workflow, &freeze.entry_bindings, false)?
        } else {
            acquisition::Bindings::new()
        };
        let source = freeze.source.filter(|path| !path.trim().is_empty() && freeze.workflow.input().is_some());
        let (binding, shortcut) = if freeze.shortcut.trim().is_empty() {
            (None, String::new())
        } else {
            let (binding, label) = settings::shortcut(&freeze.shortcut).ok_or("workflowInvalidShortcut")?;
            (Some(binding), label)
        };
        let _test_guard = self.test_cases.lock().unwrap();
        let staged_case = if freeze.id.is_none() {
            freeze.session.as_ref().map(|session| self.load_test_case(&test_cases::CaseAddress {
                session: session.clone(), workflow: None,
            })).transpose()?.flatten()
        } else { None };
        let mut next = self.saved.lock().unwrap().clone();
        let index = match &freeze.id {
            Some(id) => next
                .iter()
                .position(|item| &item.id == id)
                .ok_or("workflowMissing")?,
            None if next.len() > MAX_WORKFLOWS => return Err("workflowLimit"),
            None => next.len(),
        };
        let launcher = settings::shortcut(&app.state::<settings::Settings>().launcher_shortcut());
        if binding.is_some_and(|binding| {
            launcher.is_some_and(|(configured, _)| configured == binding)
                || next.iter().enumerate().any(|(position, item)| {
                    position != index
                        && settings::shortcut(&item.shortcut).is_some_and(|(old, _)| old == binding)
                })
        }) {
            return Err("workflowShortcutUnavailable");
        }
        let old = next.get(index).and_then(|item| item.registered);
        let previous = next.get(index).filter(|item| {
            (item.launch_condition != launch_condition || item.max_output_tokens != freeze.max_output_tokens
                || item.node_efforts != freeze.node_efforts)
                && item.shortcut == shortcut
                && item.source == source && item.profile == freeze.profile && item.input_bindings == input_bindings
                && json!(item.workflow) == json!(freeze.workflow)
        });
        let write_definition = previous.is_none();
        if needs_sources && (write_definition || freeze.workflow.attachment_modality().is_some())
            && !acquisition::bindings_valid(&freeze.workflow, &input_bindings, true)
        {
            return Err("workflowInputBindings");
        }
        if write_definition {
            if !host.dependencies_ready(&freeze.workflow) {
                return Err("workflowDependenciesNotPrepared");
            }
            if needs_sources && freeze.workflow.input().is_some_and(|(kind, _)| kind == Input::File)
                && !source.as_deref().is_some_and(|path| Path::new(path).is_absolute() && Path::new(path).is_file())
            {
                return Err("workflowFileSourceRequired");
            }
            let modalities = freeze.workflow.nodes.iter().filter_map(|node| node.kind.model_modalities());
            if freeze.profile.is_some() || modalities.clone().next().is_some() {
                let capabilities = host.workflow_capabilities(freeze.profile.as_deref())?;
                if modalities.flatten().any(|kind| !capabilities.contains(&kind.model_capability())) {
                    return Err("workflowModelModality");
                }
            }
        }
        let revision = previous.map_or_else(|| Uuid::new_v4().to_string(), |item| item.revision.clone());
        let item = Arc::new(SavedWorkflow {
            id: freeze.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
            revision,
            shortcut,
            workflow: freeze.workflow,
            input_bindings,
            source,
            profile: freeze.profile,
            max_output_tokens: freeze.max_output_tokens,
            node_efforts: freeze.node_efforts,
            launch_condition,
            registered: binding,
        });
        if index == next.len() {
            next.push(Arc::clone(&item));
        } else {
            next[index] = Arc::clone(&item);
        }
        let bytes = serde_json::to_vec(&next.iter().map(|item| item.stored()).collect::<Vec<_>>())
            .map_err(|_| "workflowSaveFailed")?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err("workflowLimit");
        }
        let directory = write_definition.then(|| definition_path(&self.root, &item.id, &item.revision));
        if let Some(directory) = &directory {
            fs::create_dir_all(directory.parent().ok_or("workflowSaveFailed")?)
                .map_err(|_| "workflowSaveFailed")?;
            if workflow::bundle::write_directory(&item.workflow, directory).is_err() {
                let _ = fs::remove_dir_all(directory);
                return Err("workflowSaveFailed");
            }
        }
        let changed = old != binding;
        let new_registration = binding.filter(|_| changed);
        if let Some(binding) = new_registration {
            if app.global_shortcut().register(binding).is_err() {
                if let Some(directory) = &directory { let _ = fs::remove_dir_all(directory); }
                return Err("workflowShortcutUnavailable");
            }
        }
        let case_path = self.saved_case_path(&item.id);
        let saved = staged_case.as_ref().map(|case| test_cases::write_case(&case_path, case)).transpose()
            .and_then(|_| settings::replace(&self.root.join("workflows.json"), &bytes)
                .map_err(|_| "workflowSaveFailed"));
        if let Err(error) = saved {
            if let Some(binding) = new_registration {
                let _ = app.global_shortcut().unregister(binding);
            }
            if staged_case.is_some() {
                let _ = fs::remove_file(case_path);
            }
            if let Some(directory) = &directory { let _ = fs::remove_dir_all(directory); }
            return Err(error);
        }
        *self.saved.lock().unwrap() = next;
        if let Some(session) = freeze.session.as_deref() {
            self.authoring.published(session, &item.id);
        }
        if let Some(old) = old.filter(|_| changed) {
            let _ = app.global_shortcut().unregister(old);
        }
        Ok(item.value())
    }
}

fn evaluate_test_case(record: &mut Value, case: &test_cases::TestCase) {
    let Some(expectation) = &case.expectation else { return };
    let result = expectation.evaluate(record["result"].as_str(), &record["report"]);
    record["expectation_matched"] = json!(match result["status"].as_str() {
        Some("passed") => Some(true), Some("failed") => Some(false), _ => None,
    });
    let evaluation = json!({"case_revision":case.revision, "expectation":expectation,
        "source":case.expectation_source, "result":result});
    if let Some(previous) = record.get("test_evaluation").cloned() {
        if record["previous_evaluations"].is_null() {
            record["previous_evaluations"] = json!([]);
        }
        if let Some(items) = record["previous_evaluations"].as_array_mut() {
            items.push(previous);
        }
    }
    record["test_evaluation"] = evaluation;
}

fn was_default_polish_shortcut(label: &str) -> bool {
    #[cfg(windows)]
    let defaults = ["Ctrl+Alt+R", "Ctrl+Alt+Shift+R"];
    #[cfg(target_os = "macos")]
    let defaults = ["Super+Alt+R"];
    let Some((binding, _)) = settings::shortcut(label) else { return false };
    defaults.iter().any(|label| settings::shortcut(label).is_some_and(|(default, _)| default == binding))
}

fn default_workflow(shortcut: String, options: Value) -> Result<SavedWorkflow, &'static str> {
    let workflow = workflow::default_polish(&options);
    workflow.validate()?;
    let input_bindings = acquisition::default_bindings(&workflow);
    Ok(SavedWorkflow {
        id: DEFAULT_WORKFLOW_ID.into(),
        revision: String::new(),
        workflow,
        input_bindings,
        shortcut,
        source: None,
        profile: None,
        max_output_tokens: OutputTokenLimit::default(),
        node_efforts: NodeEfforts::new(),
        launch_condition: LaunchCondition::MatchInput,
        registered: None,
    })
}

pub(crate) struct FormalRun<'a> {
    store: &'a Workflows,
    root: PathBuf,
    pub directory: PathBuf,
    pub workspace: PathBuf,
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
            "trace_available":self.directory.join("trace").join("input.json").is_file(),
            "report":self.report,"artifacts":artifacts(&self.workspace)});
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

fn artifact_workspace(directory: &Path) -> PathBuf {
    let workspace = directory.join("workspace");
    if workspace.is_dir() { workspace } else { directory.to_owned() }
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

#[cfg(test)]
mod shortcut_tests {
    use super::*;

    #[cfg(windows)]
    const FORMER_DEFAULTS: &[&str] = &["Ctrl+Alt+R", "Ctrl+Alt+Shift+R"];
    #[cfg(target_os = "macos")]
    const FORMER_DEFAULTS: &[&str] = &["Super+Alt+R"];

    #[test]
    fn output_limit_is_local_to_each_workflow_and_defaults_for_legacy_records() {
        let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let root = directory.join("modules");
        fs::create_dir_all(&root).unwrap();
        let builtin = default_workflow(String::new(), Value::Null).unwrap();
        let mut legacy = builtin.stored();
        legacy.as_object_mut().unwrap().remove("max_output_tokens");
        let mut custom = builtin.clone();
        custom.id = Uuid::new_v4().to_string();
        custom.max_output_tokens = OutputTokenLimit::try_from(4096).unwrap();
        let node = custom.workflow.nodes.iter().find(|n| n.kind.model_modalities().is_some()).unwrap();
        custom.node_efforts = serde_json::from_value(json!({node.id.clone(): "low"})).unwrap();
        let invalid = serde_json::from_value(json!({"missing":"high"})).unwrap();
        assert!(validate_node_efforts(Some(&custom.workflow), &invalid).is_err());
        fs::write(root.join("workflows.json"), json!([legacy, custom.stored()]).to_string()).unwrap();

        let store = Workflows::load(&directory, String::new(), Value::Null).unwrap();
        let first = store.saved(&builtin.id).unwrap();
        let second = store.saved(&custom.id).unwrap();
        assert_eq!(first.value()["max_output_tokens"], 32_768);
        assert!(first.node_efforts.is_empty());
        assert_eq!(second.node_efforts, custom.node_efforts);
        assert_eq!(second.value()["node_efforts"][&node.id], "low");
        assert_eq!(second.value()["max_output_tokens"], 4096);
        assert_eq!(second.stored()["max_output_tokens"], 4096);
        assert_eq!(first.value()["workflow"], second.value()["workflow"]);
        assert!(second.value()["workflow"].get("max_output_tokens").is_none());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn builtin_is_seeded_without_a_shortcut_for_fresh_and_legacy_default_profiles() {
        for label in std::iter::once("").chain(FORMER_DEFAULTS.iter().copied()) {
            let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
            for _ in 0..2 {
                let store = Workflows::load(&directory, label.into(), Value::Null).unwrap();
                let candidates = store.launch_candidates();
                assert_eq!(candidates.len(), 1);
                assert!(candidates[0].is_builtin());
                assert!(candidates[0].shortcut.is_empty());
            }
            fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn builtin_definition_accepts_values_and_rejects_rewrites() {
        let builtin = default_workflow(String::new(), Value::Null).unwrap();
        let mut settings = builtin.workflow.clone();
        settings.parameters.get_mut("translate").unwrap().value = Some(json!(true));
        assert_eq!(builtin.check_builtin_definition(&settings), Ok(()));
        assert_eq!(settings.validate(), Ok(()));

        let mut graph = settings.clone();
        graph.name = "Replacement".into();
        let mut script = settings.clone();
        script.scripts.get_mut("scripts/polish_input.js").unwrap().push_str("\n// An edit");
        settings.parameters.get_mut("translate").unwrap().default = json!(true);
        for rewrite in [graph, script, settings] {
            assert_eq!(builtin.check_builtin_definition(&rewrite), Err("workflowBuiltinReadOnly"));
        }
    }

    #[test]
    fn migration_retires_old_defaults_and_preserves_user_assigned_shortcuts() {
        let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let root = directory.join("modules");
        let index = root.join("workflows.json");
        let old_default = FORMER_DEFAULTS[0];
        let mut builtin = default_workflow(old_default.into(), json!({"translate":true})).unwrap();
        builtin.revision = Uuid::new_v4().to_string();
        let definition = definition_path(&root, &builtin.id, &builtin.revision);
        fs::create_dir_all(definition.parent().unwrap()).unwrap();
        workflow::bundle::write_directory(&builtin.workflow, &definition).unwrap();

        let mut custom = default_workflow(FORMER_DEFAULTS.last().unwrap().to_string(), Value::Null).unwrap();
        custom.id = Uuid::new_v4().to_string();
        let mut old_record = builtin.stored();
        old_record.as_object_mut().unwrap().remove("shortcut_user_set");
        fs::write(&index, json!([old_record, custom.stored()]).to_string()).unwrap();

        let store = Workflows::load(&directory, old_default.into(), Value::Null).unwrap();
        let migrated = store.saved(&builtin.id).unwrap();
        assert!(migrated.shortcut.is_empty());
        assert_eq!(migrated.revision, builtin.revision);
        assert_eq!(migrated.value()["workflow"]["parameters"]["translate"]["value"], true);
        assert_eq!(store.saved(&custom.id).unwrap().shortcut, custom.shortcut);
        let records: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
        assert_eq!(records[0]["shortcut"], "");

        old_record["shortcut"] = json!("Ctrl+Alt+F8");
        for record in [old_record, builtin.stored()] {
            fs::write(&index, json!([record]).to_string()).unwrap();
            let store = Workflows::load(&directory, old_default.into(), Value::Null).unwrap();
            assert_eq!(store.saved(&builtin.id).unwrap().shortcut, record["shortcut"].as_str().unwrap());
        }
        fs::remove_dir_all(directory).unwrap();
    }
}
