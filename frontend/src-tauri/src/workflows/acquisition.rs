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

const ENTRY_LIMIT: usize = 64;
const ENTRY_KINDS: [Input; 4] = [Input::FocusedText, Input::SelectedText, Input::Clipboard, Input::File];

pub(super) fn entry_capabilities() -> Value {
    json!(ENTRY_KINDS.map(|kind| json!({"kind": kind, "modalities": kind.modalities()})))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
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

pub(super) fn bindings_valid(workflow: &Workflow, bindings: &Bindings) -> bool {
    workflow.scripted_input().map_or_else(
        || bindings.is_empty(),
        |(input, _)| {
            input.sources.len() == bindings.len()
                && input.sources.iter().all(|(alias, kind)| {
                    bindings
                        .get(alias)
                        .is_some_and(|entry| entry.kind == *kind && entry.valid())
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
        ENTRY_KINDS
            .into_iter()
            .filter_map(default_entry)
            .chain(self.saved.lock().unwrap().iter().cloned())
            .collect()
    }

    pub(super) fn save(&self, edit: EditEntry) -> Result<Entry, &'static str> {
        if edit.kind == Input::SelectedText || (edit.id.is_none() && edit.kind != Input::File) {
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
        if !bindings_valid(workflow, &bindings) {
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
type SourceCapture = Result<(InputRead, Option<Snapshot>), InputFault>;

pub(crate) async fn collect(
    app: &AppHandle,
    original: isize,
    clipboard: ReadSource,
    workflow: &Workflow,
    bindings: Bindings,
    workspace: Arc<CaptureWorkspace>,
) -> (InputOutcome, Option<Draft>) {
    let snapshots = Arc::new(tokio::sync::Mutex::new(
        HashMap::<CaptureKey, SourceCapture>::new(),
    ));
    let outcome = workflow::acquire_input(workflow, workspace.path(), clipboard.copy_age(), {
        let reader = Reader {
            app: app.clone(),
            original,
            clipboard,
            workspace: workspace.clone(),
            cache: snapshots.clone(),
        };
        let bindings = bindings.clone();
        move |alias, kind, modality| {
            let reader = reader.clone();
            let entry = bindings
                .get(&alias)
                .filter(|entry| entry.kind == kind)
                .cloned();
            async move {
                reader
                    .read(&entry.ok_or(InputFault::BindingMissing)?, modality)
                    .await
                    .map(|(data, _)| data)
            }
        }
    })
    .await;
    let draft = match &outcome {
        InputOutcome::Ready {
            data,
            original_source,
        } => {
            let captured = if let Some(entry) = original_source
                .as_ref()
                .and_then(|alias| bindings.get(alias))
            {
                snapshots
                    .lock()
                    .await
                    .get(&(entry.id.clone(), entry.revision.clone(), Modality::Text))
                    .and_then(|capture| capture.as_ref().ok())
                    .and_then(|(_, snapshot)| snapshot.clone())
            } else {
                None
            };
            Some(captured.map_or_else(
                || Draft::Clipboard {
                    text: data.text.clone().unwrap_or_default(),
                    origin: original,
                },
                Draft::Input,
            ))
        }
        _ => None,
    };
    (outcome, draft)
}

#[derive(Clone)]
struct Reader {
    app: AppHandle,
    original: isize,
    clipboard: ReadSource,
    workspace: Arc<CaptureWorkspace>,
    cache: Arc<tokio::sync::Mutex<HashMap<CaptureKey, SourceCapture>>>,
}

impl Reader {
    async fn read(&self, entry: &Entry, modality: Modality) -> SourceCapture {
        let key = (entry.id.clone(), entry.revision.clone(), modality);
        let mut cache = self.cache.lock().await;
        if let Some(result) = cache.get(&key) {
            return result.clone();
        }
        let result = read_entry(
            &self.app,
            self.original,
            self.clipboard,
            entry,
            modality,
            self.workspace.clone(),
        )
        .await;
        cache.insert(key, result.clone());
        result
    }
}

pub(super) async fn read_entry(
    app: &AppHandle,
    original: isize,
    clipboard: ReadSource,
    entry: &Entry,
    modality: Modality,
    workspace: Arc<CaptureWorkspace>,
) -> SourceCapture {
    if !entry.kind.modalities().contains(&modality) {
        return Err(InputFault::InvalidRead);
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
        "audio": data.audio.is_some(),
        "vision": data.vision.is_some(),
        "image": data.vision.as_ref().filter(|media| [".png", ".jpg", ".gif", ".webp"]
            .iter().any(|extension| media.path.ends_with(extension)))
            .and_then(|media| workflow::read_workspace_file(workspace.path(), &media.path, 1024 * 1024).ok())
            .map(|bytes| base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)),
    })
}

pub(super) async fn simulate(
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
        let revision = super::authoring::draft_revision(Some(&probe.workflow), None);
        let bindings = match self.resolve(&probe.workflow, &probe.entry_bindings) {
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
        let (outcome, _) = collect(
            app,
            original,
            clipboard,
            &probe.workflow,
            bindings,
            workspace.clone(),
        )
        .await;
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
    let parent = app
        .get_webview_window(settings::WINDOW)
        .and_then(|window| desktop::review_focus(&window))
        .ok_or("workflowInputFilePicker")?;
    let (send, receive) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = send.send(native_file_dialog(parent));
    })
    .map_err(|_| "workflowInputFilePicker")?;
    let path = receive
        .await
        .map_err(|_| "workflowInputFilePicker")?
        .map_err(|_| "workflowInputFilePicker")?;
    Ok(json!(path))
}

#[cfg(target_os = "macos")]
fn native_file_dialog(_: isize) -> Result<Option<String>, ()> {
    crate::platform_input::system::choose_input_file()
}

#[cfg(windows)]
fn native_file_dialog(parent: isize) -> Result<Option<String>, ()> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let mut path = vec![0u16; 4096];
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: parent as _,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(None)
        } else {
            Err(())
        };
    }
    let end = path.iter().position(|unit| *unit == 0).ok_or(())?;
    String::from_utf16(&path[..end]).map(Some).map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let frozen = entries.resolve(&workflow, &ids).unwrap();
        let file = entries.save(make_edit(Some(old.id), &second)).unwrap();
        let current = InputEntries::load(&home)
            .unwrap()
            .resolve(&workflow, &ids)
            .unwrap();
        assert_eq!(frozen["file"].path.as_deref(), first.to_str());
        assert_eq!(current["file"].path, file.path);
        assert_ne!(frozen["file"].revision, current["file"].revision);
        assert!(entries.resolve(&workflow, &BindingIds::new()).is_err());
        fs::remove_dir_all(home).unwrap();
    }
}
