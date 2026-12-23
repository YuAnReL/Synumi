use crate::{
    desktop,
    host::capture_workflow_focus,
    input::{
        clipboard::{self, ReadError, ReadSource},
        Draft, Snapshot,
    },
    settings,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use synumi_refinement::modules::workflow::{
    self, Data, FailedCheck, Input, InputDiagnostic, InputFault, InputMismatch, InputMiss,
    InputOutcome, InputRead, Modality, Workflow,
};
use tauri::{AppHandle, Manager};
use uuid::Uuid;
use super::SavedWorkflow;

const ENTRY_LIMIT: usize = 64;
pub(super) fn entry_capabilities() -> Value {
    workflow::input_entry_capabilities()
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    id: String,
    revision: String,
    name: String,
    kind: Input,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default)]
    selected_only: bool,
}

fn default_entry(kind: Input) -> Option<Entry> {
    let (id, name) = match kind {
        Input::FocusedText => ("focused_text", "Focused text"),
        Input::SelectedText => ("selected_text", "Selected text"),
        Input::Clipboard => ("clipboard", "Clipboard"),
        Input::Microphone => ("microphone", "Microphone"),
        Input::File => return None,
    };
    Some(Entry {
        id: id.into(),
        revision: "builtin".into(),
        name: name.into(),
        kind,
        path: None,
        selected_only: false,
    })
}

impl Entry {
    fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.len() <= 240
            && !self.name.contains(['\n', '\r', '\0'])
            && (!self.selected_only || self.kind == Input::FocusedText)
            && match (&self.path, self.kind) {
                (Some(path), Input::File) => {
                    path.len() <= 4096 && !path.contains('\0') && Path::new(path).is_absolute()
                }
                (None, Input::File) | (Some(_), _) => false,
                (None, _) => true,
            }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EditEntry {
    id: Option<String>,
    name: String,
    kind: Input,
    path: Option<String>,
    #[serde(default)]
    selected_only: bool,
}

pub(crate) type Bindings = BTreeMap<String, Entry>;
pub(super) type BindingIds = BTreeMap<String, String>;

pub(crate) fn default_bindings(workflow: &Workflow) -> Bindings {
    workflow
        .scripted_input()
        .into_iter()
        .flat_map(|(input, _)| &input.sources)
        .filter_map(|(alias, kind)| default_entry(*kind).map(|entry| (alias.clone(), entry)))
        .collect()
}

pub(super) fn bindings_valid(workflow: &Workflow, bindings: &Bindings, require_all: bool) -> bool {
    workflow.scripted_input().map_or_else(
        || bindings.is_empty(),
        |(input, _)| {
            (!require_all || input.sources.len() == bindings.len())
                && bindings.iter().all(|(alias, entry)| {
                    input.sources.get(alias) == Some(&entry.kind) && entry.valid()
                })
        },
    )
}

pub(super) struct InputEntries {
    path: PathBuf,
    saved: Mutex<Vec<Entry>>,
}

impl InputEntries {
    pub(super) fn load(directory: &Path) -> Result<Self, &'static str> {
        let path = directory.join("input-entries.json");
        let saved: Vec<Entry> = match workflow::read_bounded(&path, super::MAX_FILE_BYTES) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "workflowInputEntriesRead")?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return Err("workflowInputEntriesRead"),
        };
        let mut ids = HashSet::new();
        if saved.len() > ENTRY_LIMIT
            || saved.iter().any(|entry| {
                !entry.valid()
                    || !super::valid_id(&entry.id)
                    || !super::valid_id(&entry.revision)
                    || !ids.insert(&entry.id)
            })
        {
            return Err("workflowInputEntriesRead");
        }
        Ok(Self {
            path,
            saved: Mutex::new(saved),
        })
    }

    pub(super) fn list(&self) -> Vec<Entry> {
        Input::entry_kinds()
            .filter_map(default_entry)
            .chain(self.saved.lock().unwrap().iter().cloned())
            .collect()
    }

    pub(super) fn save(&self, edit: EditEntry) -> Result<Entry, &'static str> {
        if matches!(edit.kind, Input::SelectedText | Input::Microphone) || (edit.id.is_none() && edit.kind != Input::File) {
            return Err("workflowInputEntryInvalid");
        }
        self.store(edit, false)
    }

    pub(super) fn bind_file(&self, path: &str) -> Result<String, &'static str> {
        let name = Path::new(path)
            .file_name()
            .and_then(|part| part.to_str())
            .ok_or("workflowInputEntryInvalid")?;
        self.store(EditEntry {
            id: None,
            name: name.into(),
            kind: Input::File,
            path: Some(path.into()),
            selected_only: false,
        }, true).map(|entry| entry.id)
    }

    fn store(&self, edit: EditEntry, reuse_file: bool) -> Result<Entry, &'static str> {
        let entry = Entry {
            id: edit
                .id
                .clone()
                .unwrap_or_else(|| Uuid::new_v4().to_string()),
            revision: Uuid::new_v4().to_string(),
            name: edit.name.trim().into(),
            kind: edit.kind,
            path: edit.path.filter(|path| !path.is_empty()),
            selected_only: edit.selected_only,
        };
        if !entry.valid()
            || entry
                .path
                .as_deref()
                .is_some_and(|path| !Path::new(path).is_file())
        {
            return Err("workflowInputEntryInvalid");
        }
        let mut saved = self.saved.lock().unwrap();
        if reuse_file {
            if let Some(existing) = saved.iter().find(|saved| {
                saved.kind == Input::File && saved.path == entry.path
            }) {
                return Ok(existing.clone());
            }
        }
        let mut next = saved.clone();
        if let Some(id) = edit.id {
            let current = next
                .iter_mut()
                .find(|saved| saved.id == id && saved.kind == entry.kind)
                .ok_or("workflowInputEntryInvalid")?;
            *current = entry.clone();
        } else {
            if next.len() >= ENTRY_LIMIT {
                return Err("workflowInputEntryLimit");
            }
            next.push(entry.clone());
        }
        let encoded = serde_json::to_vec(&next).map_err(|_| "workflowSaveFailed")?;
        settings::replace(&self.path, &encoded).map_err(|_| "workflowSaveFailed")?;
        *saved = next;
        Ok(entry)
    }

    pub(super) fn resolve(
        &self,
        workflow: &Workflow,
        ids: &BindingIds,
        require_all: bool,
    ) -> Result<Bindings, &'static str> {
        let mut bindings = default_bindings(workflow);
        if let Some((input, _)) = workflow.scripted_input() {
            let entries = self.list();
            for (alias, id) in ids {
                let kind = input.sources.get(alias).ok_or("workflowInputBindings")?;
                let entry = entries
                    .iter()
                    .find(|entry| entry.id == *id && entry.kind == *kind)
                    .ok_or("workflowInputBindings")?;
                bindings.insert(alias.clone(), entry.clone());
            }
        }
        if !bindings_valid(workflow, &bindings, require_all) {
            return Err("workflowInputBindings");
        }
        Ok(bindings)
    }

    pub(super) fn entry(&self, id: &str) -> Option<Entry> {
        self.list().into_iter().find(|entry| entry.id == id)
    }

    pub(super) fn binding_status(&self, workflow: &Workflow, ids: &BindingIds, pending_file: Option<&str>) -> Value {
        let Some((input, _)) = workflow.scripted_input() else {
            return Value::Null;
        };
        let entries = self.list();
        json!(input
            .sources
            .iter()
            .map(|(alias, kind)| {
                let bound = (*kind == Input::File && pending_file == Some(alias.as_str())) || ids.get(alias).map_or_else(
                    || default_entry(*kind).is_some(),
                    |id| {
                        entries
                            .iter()
                            .any(|entry| entry.id == *id && entry.kind == *kind)
                    },
                );
                json!({"alias":alias,"kind":kind,"bound":bound})
            })
            .collect::<Vec<_>>())
    }
}

#[derive(Clone, Serialize)]
#[serde(tag = "source", rename = "shortcut")]
pub(crate) struct ShortcutDiagnostic {
    pub request_id: u64,
    pub revision: String,
    pub result: InputDiagnostic,
}

pub(super) fn fault_message(code: InputFault) -> &'static str {
    match code {
        InputFault::FileBudgetExceeded => "workflowInputFault_file_budget_exceeded",
        InputFault::BindingMissing => "workflowInputFault_binding_missing",
        InputFault::PermissionDenied => "workflowInputFault_permission_denied",
        InputFault::ReadFailed => "workflowInputFault_read_failed",
        InputFault::InvalidRead => "workflowInputFault_invalid_read",
        InputFault::InvalidResult => "workflowInputFault_invalid_result",
        InputFault::ScriptFailed => "workflowInputFault_script_failed",
        InputFault::Timeout => "workflowInputFault_timeout",
    }
}

pub(crate) struct CaptureWorkspace(PathBuf);

impl CaptureWorkspace {
    pub(crate) fn create(root: &Path) -> Result<Arc<Self>, &'static str> {
        let directory = root.join("acquisition").join(Uuid::new_v4().to_string());
        fs::create_dir_all(&directory).map_err(|_| "workflowWorkspaceFailed")?;
        Ok(Arc::new(Self(directory)))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for CaptureWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

type CaptureKey = (String, String, Modality);
pub(crate) type SourceCapture = Result<(InputRead, Option<Snapshot>), InputFault>;

#[derive(Clone)]
pub(crate) struct FocusReads {
    focused: SourceCapture,
    selected: SourceCapture,
}

impl FocusReads {
    pub(crate) fn new(focused: Option<Snapshot>, selected: Option<Snapshot>) -> Self {
        let read = |snapshot: Option<Snapshot>| match snapshot {
            Some(snapshot) => Ok((InputRead::Found(Data::text(snapshot.text.clone())), Some(snapshot))),
            None => Ok((InputRead::Unavailable(InputMiss::Empty), None)),
        };
        Self { focused: read(focused), selected: read(selected) }
    }

    pub(crate) fn unavailable(reason: InputMiss) -> Self {
        let result = Ok((InputRead::Unavailable(reason), None));
        Self { focused: result.clone(), selected: result }
    }

    pub(crate) fn fault(fault: InputFault) -> Self {
        Self { focused: Err(fault), selected: Err(fault) }
    }
}

#[derive(Clone)]
pub(crate) struct Reader {
    app: AppHandle,
    original: isize,
    clipboard: ReadSource,
    pub(crate) workspace: Arc<CaptureWorkspace>,
    focus: Option<FocusReads>,
    cache: Arc<tokio::sync::Mutex<HashMap<CaptureKey, SourceCapture>>>,
}

impl Reader {
    pub(crate) fn new(
        app: &AppHandle, original: isize, clipboard: ReadSource, workspace: Arc<CaptureWorkspace>,
        focus: Option<FocusReads>,
    ) -> Self {
        Self { app: app.clone(), original, clipboard, workspace, focus, cache: Default::default() }
    }

    async fn scripted(&self, workflow: &Workflow, bindings: Bindings) -> (InputOutcome, Option<Draft>) {
        let outcome = workflow::acquire_input(workflow, self.workspace.path(), self.clipboard.copy_age(), {
            let reader = self.clone();
            let bindings = bindings.clone();
            move |alias, kind, modality| {
                let reader = reader.clone();
                let entry = bindings.get(&alias).filter(|entry| entry.kind == kind).cloned();
                async move {
                    reader.read(&entry.ok_or(InputFault::BindingMissing)?, modality).await.map(|(data, _)| data)
                }
            }
        }).await;
        let InputOutcome::Ready { data, original_source } = &outcome else { return (outcome, None); };
        let snapshot = if let Some(entry) = original_source.as_ref().and_then(|alias| bindings.get(alias)) {
            self.cache.lock().await.get(&(entry.id.clone(), entry.revision.clone(), Modality::Text))
                .and_then(|result| result.as_ref().ok())
                .and_then(|(_, snapshot)| snapshot.clone())
        } else {
            None
        };
        let draft = self.draft(data, snapshot);
        (outcome, Some(draft))
    }

    pub(crate) async fn candidate(&self, item: &SavedWorkflow) -> (InputOutcome, Option<Draft>) {
        if item.workflow.scripted_input().is_some() {
            return self.scripted(&item.workflow, item.input_bindings.clone()).await;
        }
        if item.workflow.input().is_none() {
            return (workflow::submit_form_input(&item.workflow, self.workspace.path(), Data::default()).await, None);
        }
        match self.legacy(item).await {
            Ok((_, InputRead::Found(data), snapshot)) => {
                let draft = self.draft(&data, snapshot);
                (InputOutcome::Ready { data, original_source: None }, Some(draft))
            }
            Ok((source, InputRead::Unavailable(reason), _)) => {
                let modalities = item.workflow.input().map_or(&[Modality::Text][..], |(_, modes)| modes);
                (InputOutcome::NoMatch(InputMismatch {
                    missing_modalities: modalities.to_vec(),
                    failed_checks: modalities.iter().map(|modality| FailedCheck {
                        source: (source == Input::Clipboard).then(|| "clipboard".into()),
                        modality: Some(*modality),
                        condition: "workflowLauncherReadInput".into(),
                        reason: reason.reason().into(),
                    }).collect(),
                }), None)
            }
            Err(error) => (InputOutcome::Error(error), None),
        }
    }


    async fn legacy(&self, item: &SavedWorkflow) -> Result<(Input, InputRead, Option<Snapshot>), InputFault> {
        let (kind, modalities) = item.workflow.input().ok_or(InputFault::InvalidRead)?;
        if kind == Input::File {
            let path = item.source.clone().ok_or(InputFault::BindingMissing)?;
            let entry = Entry { id: "legacy-file".into(), revision: path.clone(), name: String::new(),
                kind, path: Some(path), selected_only: false };
            for &modality in modalities {
                let result = self.read(&entry, modality).await?;
                if !matches!(result.0, InputRead::Unavailable(InputMiss::FormatMissing)) {
                    return Ok((kind, result.0, result.1));
                }
            }
            return Ok((kind, InputRead::Unavailable(InputMiss::FormatMissing), None));
        }
        if kind.is_focused() {
            let entry = default_entry(kind).ok_or(InputFault::InvalidRead)?;
            let result = self.read(&entry, Modality::Text).await?;
            if !matches!(result.0, InputRead::Unavailable(InputMiss::Unreadable)) {
                return Ok((kind, result.0, result.1));
            }
        }
        if self.clipboard.copy_age().is_none_or(|age| age > 15_000) {
            return Ok((Input::Clipboard, InputRead::Unavailable(InputMiss::Empty), None));
        }
        let entry = default_entry(Input::Clipboard).ok_or(InputFault::InvalidRead)?;
        let (read, snapshot) = self.read(&entry, Modality::Text).await?;
        Ok((Input::Clipboard, read, snapshot))
    }

    fn draft(&self, data: &Data, snapshot: Option<Snapshot>) -> Draft {
        snapshot.map_or_else(
            || Draft::Clipboard { text: data.text.clone().unwrap_or_default(), origin: self.original },
            Draft::Input,
        )
    }

    async fn read(&self, entry: &Entry, modality: Modality) -> SourceCapture {
        let key = (entry.id.clone(), entry.revision.clone(), modality);
        let mut cache = self.cache.lock().await;
        if let Some(result) = cache.get(&key) {
            return result.clone();
        }
        // The mutex serializes reservations and reads. Leave room for a full
        // new snapshot even when several aliases share this Reader.
        if modality == Modality::File {
            let used: usize = cache.values().filter_map(|capture| match capture {
                Ok((InputRead::Found(data), _)) => data.file.as_ref().map(|file| file.size()),
                _ => None,
            }).sum();
            if used + workflow::MAX_FILE > 64 * 1024 * 1024 {
                return Err(InputFault::FileBudgetExceeded);
            }
        }
        // Only launcher sessions share the workspace across several workflow definitions.
        // Each non-text read can leave up to MAX_SAMPLE_MEDIA bytes in the workspace.
        if self.focus.is_some() && modality != Modality::Text
            && cache.keys().filter(|(_, _, mode)| *mode != Modality::Text).count() >= 8
        {
            return Err(InputFault::ReadFailed);
        }
        let result = if let Some(focus) = self.focus.as_ref().filter(|_| entry.kind.is_focused()) {
            if modality != Modality::Text { return Err(InputFault::InvalidRead); }
            if entry.selected_only || entry.kind == Input::SelectedText { focus.selected.clone() } else { focus.focused.clone() }
        } else { read_entry(
            &self.app,
            self.original,
            self.clipboard,
            entry,
            modality,
            self.workspace.clone(),
        )
        .await };
        cache.insert(key, result.clone());
        result
    }
}

pub(crate) fn copy_collected_data(data: &Data, from: &Path, to: &Path) -> Result<Data, InputFault> {
    let mut copied = Data { text: data.text.clone(), ..Data::default() };
    for modality in workflow::input_data_modalities(from, data)? {
        let media = match modality {
            Modality::File | Modality::Document => {
                copied.assign(modality.field(), data);
                continue;
            }
            Modality::Text => continue,
            Modality::Audio => &data.audio,
            Modality::Image | Modality::Video => &data.vision,
        }.as_ref().ok_or(InputFault::InvalidResult)?;
        let bytes = workflow::read_workspace_file(from, &media.path, workflow::MAX_SAMPLE_MEDIA)
            .map_err(|_| InputFault::ReadFailed)?;
        let InputRead::Found(item) = workflow::acquire_bytes(to, bytes, modality)? else {
            return Err(InputFault::InvalidResult);
        };
        copied.assign(modality.field(), &item);
    }
    Ok(copied)
}

pub(super) async fn read_entry(
    app: &AppHandle,
    original: isize,
    clipboard: ReadSource,
    entry: &Entry,
    modality: Modality,
    workspace: Arc<CaptureWorkspace>,
) -> SourceCapture {
    let legacy_file = entry.kind == Input::File && modality == Modality::File;
    if !legacy_file && !entry.kind.modalities().contains(&modality) {
        return Err(InputFault::InvalidRead);
    }
    // Matching, probing a workflow and opening the launcher must never start capture.
    if entry.kind == Input::Microphone {
        return Ok((InputRead::Unavailable(InputMiss::RecordingRequired), None));
    }
    if entry.kind.is_focused() {
        return capture_workflow_focus(app, original, entry.selected_only || entry.kind == Input::SelectedText).await;
    }
    let entry = entry.clone();
    let result = tauri::async_runtime::spawn_blocking(move || match (entry.kind, modality) {
        (Input::File, _) => workflow::acquire_file(
            workspace.path(),
            Path::new(entry.path.as_deref().ok_or(InputFault::BindingMissing)?),
            modality,
        ),
        (Input::Clipboard, Modality::Text) => match clipboard::read_current_text(clipboard) {
            Ok(text) => Ok(InputRead::Found(Data::text(text))),
            Err(ReadError::NoText) => Ok(InputRead::Unavailable(InputMiss::FormatMissing)),
            Err(ReadError::Changed) => Ok(InputRead::Unavailable(InputMiss::SourceChanged)),
            #[cfg(target_os = "macos")]
            Err(ReadError::PermissionDenied) => Err(InputFault::PermissionDenied),
            Err(_) => Err(InputFault::ReadFailed),
        },
        (Input::Clipboard, Modality::Image) => {
            match clipboard::read_image(clipboard, workflow::MAX_SAMPLE_MEDIA) {
                Ok(Some(bytes)) => workflow::acquire_bytes(workspace.path(), bytes, modality),
                Ok(None) => Ok(InputRead::Unavailable(InputMiss::FormatMissing)),
                Err(ReadError::Changed) => Ok(InputRead::Unavailable(InputMiss::SourceChanged)),
                #[cfg(target_os = "macos")]
                Err(ReadError::PermissionDenied) => Err(InputFault::PermissionDenied),
                Err(_) => Err(InputFault::ReadFailed),
            }
        }
        _ => Err(InputFault::InvalidRead),
    })
    .await
    .map_err(|_| InputFault::ReadFailed)??;
    Ok((result, None))
}

pub(super) fn preview(data: &Data, workspace: &CaptureWorkspace) -> Value {
    json!({
        "text": data.text.as_deref().map(|text| text.chars().take(1000).collect::<String>()),
        "document":super::document_upload::input_summary(data),
        "excerpt":data.document.as_ref().and_then(workflow::Document::parsed).map(super::document_upload::excerpt),
        "file":data.file.as_ref().map(|file| json!({"name":file.name(), "size":file.size()})),
        "audio": data.audio.is_some(),
        "vision": data.vision.is_some(),
        "image": data.vision.as_ref().filter(|media| [".png", ".jpg", ".gif", ".webp"]
            .iter().any(|extension| media.path.ends_with(extension)))
            .and_then(|media| workflow::read_workspace_file(workspace.path(), &media.path, 1024 * 1024).ok())
            .map(|bytes| base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)),
    })
}

pub(super) async fn preview_input(
    workflow: &Workflow,
    workspace: &Path,
    sample: Option<Data>,
    launch: super::LaunchCondition,
) -> InputOutcome {
    match launch {
        super::LaunchCondition::OpenForm => workflow::submit_form_input(workflow, workspace, sample.unwrap_or_default()).await,
        super::LaunchCondition::MatchInput => simulate(workflow, workspace, sample).await,
    }
}

async fn simulate(
    workflow: &Workflow,
    workspace: &Path,
    sample: Option<Data>,
) -> InputOutcome {
    let age = sample.as_ref().map(|_| 0);
    let sample = sample.unwrap_or_default();
    let present = match workflow::input_data_modalities(workspace, &sample) {
        Ok(present) => present,
        Err(code) => return InputOutcome::Error(code),
    };
    let sample = Arc::new(sample);
    workflow::acquire_input(workflow, workspace, age, move |_, _, modality| {
        let result = if present.contains(&modality) {
            let mut selected = Data::default();
            selected.assign(modality.field(), &sample);
            InputRead::Found(selected)
        } else {
            InputRead::Unavailable(InputMiss::Empty)
        };
        async move { Ok(result) }
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProbeWorkflow {
    workflow: Workflow,
    microphone: Option<String>,
    #[serde(default)]
    entry_bindings: BindingIds,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProbeEntry {
    id: String,
    modality: Modality,
}

async fn probe_source(needs_focus: bool) -> (isize, ReadSource) {
    if needs_focus {
        // Give the user time to activate the source application from the Dashboard.
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
    (desktop::foreground(), ReadSource::at_shortcut())
}

impl InputEntries {
    pub(super) async fn probe_workflow(
        &self,
        app: &AppHandle,
        workspace: Arc<CaptureWorkspace>,
        probe: ProbeWorkflow,
    ) -> Result<Value, &'static str> {
        probe.workflow.validate()?;
        // Acquisition probes never invoke workflow model nodes.
        let revision = super::authoring::draft_revision(Some(&probe.workflow), None, Default::default(), &Default::default());
        let bindings = match self.resolve(&probe.workflow, &probe.entry_bindings, true) {
            Ok(bindings) => bindings,
            Err(_) => {
                let result = InputDiagnostic::Error { code: InputFault::BindingMissing };
                return Ok(json!({"source":"probe","revision":revision,"result":result,"preview":null}));
            }
        };
        let (original, clipboard) = probe_source(
            bindings
                .values()
                .any(|entry| entry.kind.is_focused()),
        )
        .await;
        let reader = Reader::new(app, original, clipboard, workspace.clone(), None);
        if let Some(audio) = probe.microphone {
            // Seed only this explicit acquisition check. Automatic readers never
            // receive this cache, and the recording is not a saved test case.
            let entry = bindings.values().find(|entry| entry.kind == Input::Microphone)
                .ok_or("workflowInputBindings")?;
            let data = workflow::sample_input(workspace.path(), workflow::Sample {
                audio: Some(audio), ..Default::default()
            }, &[Modality::Audio])?;
            reader.cache.lock().await.insert(
                (entry.id.clone(), entry.revision.clone(), Modality::Audio),
                Ok((InputRead::Found(data), None)),
            );
        }
        let (outcome, _) = reader.scripted(&probe.workflow, bindings).await;
        let contents = match &outcome {
            InputOutcome::Ready { data, .. } => preview(data, &workspace),
            _ => Value::Null,
        };
        Ok(json!({"source":"probe","revision":revision,"result":outcome.diagnostic(),"preview":contents}))
    }

    pub(super) async fn probe_entry(
        &self,
        app: &AppHandle,
        workspace: Arc<CaptureWorkspace>,
        probe: ProbeEntry,
    ) -> Result<Value, &'static str> {
        let entry = self.entry(&probe.id).ok_or("workflowInputBindings")?;
        if probe.modality == Modality::Document && entry.kind == Input::File {
            let path = entry.path.as_deref().ok_or("workflowInputBindings")?;
            let preview = super::document_upload::preview_upload(PathBuf::from(path)).await?;
            return Ok(json!({"source":"probe", "revision":entry.revision, "result":InputDiagnostic::Ready, "preview":preview}));
        }
        let (original, clipboard) = probe_source(entry.kind.is_focused()).await;
        let (result, contents) = match read_entry(
            app,
            original,
            clipboard,
            &entry,
            probe.modality,
            workspace.clone(),
        )
        .await
        {
            Ok((InputRead::Found(data), _)) => (InputDiagnostic::Ready, preview(&data, &workspace)),
            Ok((InputRead::Unavailable(code), _)) => (
                InputDiagnostic::NoMatch(InputMismatch {
                    missing_modalities: vec![probe.modality],
                    failed_checks: vec![FailedCheck {
                        source: Some(entry.name),
                        modality: Some(probe.modality),
                        condition: "Read the selected modality".into(),
                        reason: code.reason().into(),
                    }],
                }),
                Value::Null,
            ),
            Err(code) => (InputDiagnostic::Error { code }, Value::Null),
        };
        Ok(json!({"source":"probe","revision":entry.revision,"result":result,"preview":contents}))
    }
}

pub(super) async fn choose_file(app: &AppHandle) -> Result<Value, &'static str> {
    let window = app.get_webview_window(settings::WINDOW).ok_or("workflowInputFilePicker")?;
    Ok(json!(choose_files_for(&window, false, Vec::new()).await?.into_iter().next()))
}

pub(crate) async fn choose_files_for(
    window: &tauri::WebviewWindow,
    multiple: bool,
    extensions: Vec<&'static str>,
) -> Result<Vec<PathBuf>, &'static str> {
    let parent = desktop::review_focus(window).ok_or("workflowInputFilePicker")?;
    let (send, receive) = tokio::sync::oneshot::channel();
    window.run_on_main_thread(move || {
        let _ = send.send(native_file_dialog(parent, multiple, &extensions));
    })
    .map_err(|_| "workflowInputFilePicker")?;
    receive
        .await
        .map_err(|_| "workflowInputFilePicker")?
        .map_err(|_| "workflowInputFilePicker")
}

#[cfg(target_os = "macos")]
fn native_file_dialog(_: isize, multiple: bool, extensions: &[&str]) -> Result<Vec<PathBuf>, ()> {
    crate::platform_input::system::choose_input_files(multiple, extensions)
}

#[cfg(windows)]
fn native_file_dialog(parent: isize, multiple: bool, extensions: &[&str]) -> Result<Vec<PathBuf>, ()> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER,
        OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let patterns = extensions.iter().map(|ext| format!("*.{ext}")).collect::<Vec<_>>().join(";");
    // OPENFILENAME expects pairs of NUL-terminated display names and glob lists.
    let filter = format!("{patterns}\0{patterns}\0\0").encode_utf16().collect::<Vec<_>>();
    let mut path = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: parent as _,
        lpstrFilter: if extensions.is_empty() { std::ptr::null() } else { filter.as_ptr() },
        nFilterIndex: 1,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR
            | if multiple { OFN_EXPLORER | OFN_ALLOWMULTISELECT } else { 0 },
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(Vec::new())
        } else {
            Err(())
        };
    }
    selected_paths(&path, multiple)
}

#[cfg(windows)]
fn selected_paths(buffer: &[u16], multiple: bool) -> Result<Vec<PathBuf>, ()> {
    // Explorer returns either one full path or a directory followed by basenames.
    let mut parts = buffer.split(|&unit| unit == 0);
    let first = PathBuf::from(String::from_utf16(parts.next().ok_or(())?).map_err(|_| ())?);
    if !first.is_absolute() {
        return Err(());
    }
    let mut paths = Vec::new();
    if multiple {
        for part in parts.take_while(|part| !part.is_empty()) {
            let name = String::from_utf16(part).map_err(|_| ())?;
            if Path::new(&name).file_name() != Some(name.as_ref()) {
                return Err(());
            }
            paths.push(first.join(name));
        }
    }
    if paths.is_empty() {
        paths.push(first);
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn picker_preserves_selection_order_and_rejects_non_basename_entries() {
        let read = |s: &str| selected_paths(&s.encode_utf16().collect::<Vec<_>>(), true);
        assert_eq!(read("D:\\Test Files\\a.txt\0\0").unwrap(), [PathBuf::from(r"D:\Test Files\a.txt")]);
        assert_eq!(read("D:\\Test Files\0二.docx\0one file.xlsx\0\0").unwrap(), [
            PathBuf::from(r"D:\Test Files\二.docx"), PathBuf::from(r"D:\Test Files\one file.xlsx")
        ]);
        assert!(read("D:\\Test\0..\\other.txt\0\0").is_err());
    }

    #[test]
    fn shortcut_diagnostics_keep_the_latest_revision_in_memory() {
        use super::super::{Workflows, DEFAULT_WORKFLOW_ID};

        let parent = std::env::temp_dir().join(format!("synumi-diagnostic-{}", Uuid::new_v4()));
        let load = || Workflows::load(&parent, "Ctrl+Alt+R".into(), Value::Null).unwrap();
        let workflows = load();
        let prior = workflows.saved(DEFAULT_WORKFLOW_ID).unwrap();
        let mut current = prior.as_ref().clone();
        current.revision = Uuid::new_v4().to_string();
        workflows.input_diagnostic(&current, 2, InputDiagnostic::Ready);
        workflows.input_diagnostic(&prior, 1, InputDiagnostic::Error { code: InputFault::Timeout });
        assert_eq!(
            json!(workflows.input_diagnostics.lock().unwrap().get(DEFAULT_WORKFLOW_ID)),
            json!({"source":"shortcut","revision":current.revision,"request_id":2,"result":{"status":"ready"}})
        );
        assert!(load().input_diagnostics.lock().unwrap().is_empty());
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn a_formal_run_only_receives_the_chosen_candidate_media() {
        let parent = std::env::temp_dir().join(format!("synumi-launch-{}", Uuid::new_v4()));
        let captured = CaptureWorkspace::create(&parent).unwrap();
        let ready = CaptureWorkspace::create(&parent).unwrap();
        let selected = b"\x89PNG\r\n\x1a\nsynthetic selected image".to_vec();
        let InputRead::Found(mut candidate) = workflow::acquire_bytes(
            captured.path(), selected.clone(), Modality::Image,
        ).unwrap() else { panic!("expected an image"); };
        candidate.text = Some("selected".into());
        fs::write(captured.path().join("another-candidate"), "not part of this run").unwrap();

        let input = copy_collected_data(&candidate, captured.path(), ready.path()).unwrap();
        let image = input.vision.unwrap().path;
        assert_eq!(input.text.as_deref(), Some("selected"));
        assert_eq!(fs::read(ready.path().join(image)).unwrap(), selected);
        assert_eq!(fs::read_dir(ready.path()).unwrap().count(), 1);
        assert_eq!(fs::read_dir(captured.path()).unwrap().count(), 2);
        drop((captured, ready));
        fs::remove_dir_all(parent).unwrap();
    }

    #[tokio::test]
    async fn document_form_and_fixed_binding_use_the_same_content_without_reopening_on_submit() {
        let home = std::env::temp_dir().join(format!("synumi-doc-{}", Uuid::new_v4()));
        let captured = CaptureWorkspace::create(&home).unwrap();
        let ready = CaptureWorkspace::create(&home).unwrap();
        let source = home.join("source.txt");
        fs::write(&source, "selected").unwrap();
        let selected = super::super::document_upload::select_input(source.clone(), Modality::Document).await.unwrap();
        let InputRead::Found(fixed) = workflow::acquire_file(captured.path(), &source, Modality::Document).unwrap() else { panic!() };
        assert_eq!(selected, fixed);
        fs::write(&source, "new").unwrap();
        let submitted = copy_collected_data(&selected, captured.path(), ready.path()).unwrap();
        assert_eq!(submitted.document.unwrap().parsed().unwrap().blocks[0]["text"], "selected");
        assert!(submitted.file.is_none());
        assert_eq!(fs::read_dir(ready.path()).unwrap().count(), 0);
        let InputRead::Found(next) = workflow::acquire_document(&source).unwrap() else { panic!() };
        assert_eq!(next.document.unwrap().parsed().unwrap().blocks[0]["text"], "new");
        let modes = entry_capabilities();
        let file = modes.as_array().unwrap().iter().find(|entry| entry["kind"] == "file").unwrap();
        let modalities = file["modalities"].as_array().unwrap();
        assert!(modalities.contains(&json!("document")) && !modalities.contains(&json!("file")));
        drop((captured, ready));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn file_snapshots_move_between_capture_and_run_without_a_workspace_copy() {
        let home = std::env::temp_dir().join(format!("synumi-file-{}", Uuid::new_v4()));
        let captured = CaptureWorkspace::create(&home).unwrap();
        let ready = CaptureWorkspace::create(&home).unwrap();
        let source = home.join("source");
        fs::write(&source, b"old").unwrap();
        let InputRead::Found(data) = workflow::acquire_raw_file(&source).unwrap() else { panic!() };
        fs::write(&source, b"updated").unwrap();
        let input = copy_collected_data(&data, captured.path(), ready.path()).unwrap();
        assert_eq!(input.file.as_ref().unwrap().size(), 3);
        assert_eq!(fs::read_dir(ready.path()).unwrap().count(), 0);
        let InputRead::Found(next) = workflow::acquire_raw_file(&source).unwrap() else { panic!() };
        assert_eq!(next.file.unwrap().size(), 7);
        drop((captured, ready));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn agent_binding_reuses_the_file_and_selection_is_builtin() {
        let parent = std::env::temp_dir().join(format!("synumi-attach-{}", Uuid::new_v4()));
        fs::create_dir(&parent).unwrap();
        let path = parent.join("reference.png");
        fs::write(&path, "Synthetic reference").unwrap();
        let entries = InputEntries::load(&parent).unwrap();
        let first = entries.bind_file(path.to_str().unwrap()).unwrap();
        let second = entries.bind_file(path.to_str().unwrap()).unwrap();
        assert_eq!(first, second);
        assert!(entries.bind_file(parent.to_str().unwrap()).is_err());
        assert_eq!(entries.list().iter().filter(|entry| entry.kind == Input::File).count(), 1);
        let selection = entries.entry("selected_text").unwrap();
        assert_eq!(selection.kind, Input::SelectedText);
        assert_eq!(selection.revision, "builtin");
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn frozen_binding_keeps_its_file_when_an_entry_changes() {
        let parent = std::env::temp_dir();
        let home = parent.join(format!("synumi-entries-{}", Uuid::new_v4()));
        fs::create_dir(&home).unwrap();
        let first = home.join("first.txt");
        let second = home.join("second.txt");
        fs::write(&first, "initial").unwrap();
        fs::write(&second, "changed").unwrap();
        let entries = InputEntries::load(&home).unwrap();
        let make_edit = |id, path: &Path| EditEntry {
            id,
            name: "Reference file".into(),
            kind: Input::File,
            path: Some(path.to_string_lossy().into()),
            selected_only: false,
        };
        let old = entries.save(make_edit(None, &first)).unwrap();
        let mut workflow = json!(workflow::default_polish(&Value::Null));
        workflow["nodes"][0]["sources"] = json!({"file":"file"});
        let workflow: Workflow = serde_json::from_value(workflow).unwrap();
        let ids = BindingIds::from([("file".into(), old.id.clone())]);
        let frozen = entries.resolve(&workflow, &ids, true).unwrap();
        let file = entries.save(make_edit(Some(old.id), &second)).unwrap();
        let current = InputEntries::load(&home)
            .unwrap()
            .resolve(&workflow, &ids, true)
            .unwrap();
        assert_eq!(frozen["file"].path.as_deref(), first.to_str());
        assert_eq!(current["file"].path, file.path);
        assert_ne!(frozen["file"].revision, current["file"].revision);
        assert!(entries.resolve(&workflow, &BindingIds::new(), true).is_err());
        assert!(entries.resolve(&workflow, &BindingIds::new(), false).unwrap().is_empty());
        fs::remove_dir_all(home).unwrap();
    }
}
