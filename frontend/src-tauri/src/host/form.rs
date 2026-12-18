use super::{
    acquisition::{self, CaptureWorkspace},
    app_page, desktop, fit_panel,
    launcher::{self, Matched},
    recording, AppHandle, Draft, Host, SavedWorkflow, Settings,
};
use crate::workflows::document_upload;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{atomic::Ordering, Arc, Mutex},
    time::Duration,
};
use synumi_refinement::modules::workflow::{
    self, Data, FormField, FormMethod, InputOutcome, InputRead, Modality, MAX_SAMPLE_MEDIA,
};
use tauri::{
    webview::NewWindowResponse, Manager, PhysicalPosition, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tokio::sync::{oneshot, watch};

mod cards;
mod workspace;

const WINDOW_PREFIX: &str = "workflow-form-";
const STALE: &str = "workflowFormStale";
const LIFETIME: Duration = Duration::from_secs(600);
const WIDTH: f64 = 644.0;
const HEIGHT: f64 = 180.0;

#[derive(Default)]
pub(super) struct Forms(Mutex<Option<Session>>);

struct Session {
    id: u64,
    origin: isize,
    item: Arc<SavedWorkflow>,
    fields: Vec<FormField>,
    attachments: Vec<Arc<Attachment>>,
    pending: Option<workspace::PendingDrop>,
    cards: cards::Cards,
    busy: bool,
    _cancel_on_close: watch::Sender<()>,
}

struct Attachment {
    id: String,
    modality: Modality,
    method: FormMethod,
    name: String,
    data: Data,
    workspace: Arc<CaptureWorkspace>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum FormAction {
    File { modality: Option<Modality>, replace: Option<String> },
    Drop { token: String },
    Drag,
    Resize { height: u32 },
    PasteImage,
    Screenshot,
    Recording { command: recording::Command },
    Remove { modality: Modality, id: String },
    Submit { text: Option<String> },
    Stop { id: String },
    Restore { id: String },
    DiscardResult { id: String },
    CopyResult { id: String, text: String },
    SaveImage { id: String, index: usize },
    SaveImages { id: String },
    Cancel,
}

struct Activity {
    app: AppHandle,
    id: u64,
}

impl Drop for Activity {
    fn drop(&mut self) {
        let host = self.app.state::<Host>();
        let mut active = host.form.0.lock().unwrap();
        if let Some(session) = active.as_mut().filter(|session| session.id == self.id) {
            session.busy = false;
            session.cards.running = None;
        }
    }
}

fn label(id: u64) -> String {
    format!("{WINDOW_PREFIX}{id}")
}

fn window_id(window: &WebviewWindow) -> Result<u64, &'static str> {
    window
        .label()
        .strip_prefix(WINDOW_PREFIX)
        .and_then(|id| id.parse().ok())
        .ok_or(STALE)
}

pub(super) fn has_focus(app: &AppHandle) -> bool {
    app.webview_windows().values().any(|window| {
        window.label().starts_with(WINDOW_PREFIX) && launcher::owns_foreground(window)
    })
}

pub(super) fn close_active(app: &AppHandle) {
    let active = app.state::<Host>().form.0.lock().unwrap().take();
    if let Some(session) = active {
        app.state::<Host>().recorder.close(&label(session.id));
        if let Some(window) = app.get_webview_window(&label(session.id)) {
            let _ = window.destroy();
        }
    }
}

fn revoke(app: &AppHandle, id: u64) {
    let host = app.state::<Host>();
    let mut active = host.form.0.lock().unwrap();
    host.recorder.close(&label(id));
    if active.as_ref().is_some_and(|session| session.id == id) {
        active.take();
    }
}

fn close(app: &AppHandle, id: u64) {
    revoke(app, id);
    if let Some(window) = app.get_webview_window(&label(id)) {
        let _ = window.destroy();
    }
}

fn current(host: &Host, session: &Session) -> bool {
    host.input_attempt.load(Ordering::Acquire) == session.id
        && host
            .workflows
            .as_ref()
            .is_ok_and(|store| store.is_current(&session.item))
}

fn check<'a>(
    host: &Host,
    active: &'a mut Option<Session>,
    id: u64,
) -> Result<&'a mut Session, &'static str> {
    active
        .as_mut()
        .filter(|session| session.id == id && current(host, session) && !session.cards.expired())
        .ok_or(STALE)
}

fn begin(window: &WebviewWindow, id: u64) -> Result<Activity, &'static str> {
    if !launcher::owns_foreground(window) {
        return Err(STALE);
    }
    let host = window.state::<Host>();
    let mut active = host.form.0.lock().unwrap();
    let session = check(&host, &mut active, id)?;
    if session.busy {
        return Err("workflowFormBusy");
    }
    session.busy = true;
    Ok(Activity {
        app: window.app_handle().clone(),
        id,
    })
}

pub(super) async fn open(
    app: &AppHandle,
    id: u64,
    origin: isize,
    epoch: u64,
    item: Arc<SavedWorkflow>,
    parent: Option<&WebviewWindow>,
) -> Result<(), &'static str> {
    let host = app.state::<Host>();
    let (release, mut closed) = watch::channel(());
    let watch_result = cards::supported(&item);
    let session = Session {
        id,
        origin,
        fields: item.workflow.form_fields(),
        item,
        attachments: Vec::new(),
        pending: None,
        cards: cards::Cards::default(),
        busy: false,
        _cancel_on_close: release,
    };
    if session.fields.is_empty() || !current(&host, &session) || host.review.lock().unwrap().gate.job().is_some() {
        return Err(STALE);
    }
    {
        let mut active = host.form.0.lock().unwrap();
        if active.is_some() {
            return Err("workflowFormBusy");
        }
        *active = Some(session);
    }
    let shown = show(app, id, origin, epoch, parent).await;
    if shown.is_err() {
        close(app, id);
        return shown;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let deadline = tokio::time::sleep(LIFETIME);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = closed.changed() => return,
                _ = &mut deadline => break,
                _ = tokio::time::sleep(Duration::from_secs(1)), if watch_result => {
                    let host = app.state::<Host>();
                    if check(&host, &mut host.form.0.lock().unwrap(), id).is_err() {
                        break;
                    }
                }
            }
        }
        close(&app, id);
    });
    Ok(())
}

async fn show(
    app: &AppHandle,
    id: u64,
    origin: isize,
    epoch: u64,
    parent: Option<&WebviewWindow>,
) -> Result<(), &'static str> {
    let window =
        WebviewWindowBuilder::new(app, label(id), WebviewUrl::App("input-form.html".into()))
            .title("Synumi")
            .theme(app.state::<Settings>().window_theme())
            .inner_size(WIDTH, HEIGHT)
            .visible(false)
            .focused(false)
            .resizable(false)
            .maximizable(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .on_navigation(|url| app_page(url) && url.path() == "/input-form.html")
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .build()
            .map_err(|_| STALE)?;
    window.on_window_event({
        let source = window.clone();
        move |event| match event {
            WindowEvent::Destroyed => revoke(source.app_handle(), id),
            WindowEvent::DragDrop(event) => workspace::drag(&source, id, event),
            _ => {}
        }
    });
    let monitor = desktop::source_window_anchor(origin)
        .and_then(|(x, y, _)| window.monitor_from_point(x, y).ok().flatten())
        .or_else(|| window.current_monitor().ok().flatten());
    if let Some(monitor) = monitor {
        let work = monitor.work_area();
        let mut size = fit_panel(&window, WIDTH, workspace::MAX_HEIGHT, work.size, monitor.scale_factor());
        size.height = (HEIGHT * size.width as f64 / WIDTH).ceil() as u32;
        let _ = window.set_size(size);
        let _ = window.set_position(PhysicalPosition::new(
            work.position.x + (work.size.width.saturating_sub(size.width) / 2) as i32,
            work.position.y + (work.size.height.saturating_sub(size.height) / 3) as i32,
        ));
    }
    let parent = parent.cloned();
    let (reply, result) = oneshot::channel();
    let app = app.clone();
    window
        .clone()
        .run_on_main_thread(move || {
            let host = app.state::<Host>();
            let can_show = check(&host, &mut host.form.0.lock().unwrap(), id).is_ok()
                && desktop::focus_epoch() == epoch
                && parent.as_ref().map_or_else(
                    || desktop::foreground() == origin,
                    launcher::owns_foreground,
                );
            let shown = if can_show {
                window
                    .show()
                    .and_then(|_| window.set_focus())
                    .map_err(|_| STALE)
            } else {
                Err(STALE)
            };
            #[cfg(windows)]
            if shown.is_ok() && !launcher::owns_foreground(&window) {
                if let Some(target) = desktop::review_focus(&window) {
                    desktop::activate_source(target);
                }
            }
            let _ = reply.send(shown);
        })
        .map_err(|_| STALE)?;
    result.await.map_err(|_| STALE)?
}

#[tauri::command]
pub(super) fn input_form_state(window: WebviewWindow) -> Result<Value, &'static str> {
    let id = window_id(&window)?;
    let host = window.state::<Host>();
    let mut active = host.form.0.lock().unwrap();
    let session = check(&host, &mut active, id)?;
    Ok(json!({
        "name": session.item.workflow.name,
        "inline_result": cards::supported(&session.item),
        "uses_model": session.item.workflow.nodes.iter().any(|node| node.kind.model_modalities().is_some()),
        "sends_documents": session.item.workflow.nodes.iter().any(|node|
            node.kind.model_modalities().is_some_and(|m| m.contains(&Modality::Document))),
        "language": window.state::<Settings>().ui_language(),
        "fields": session.fields,
        "attachments": session.attachments.iter().map(|item| item.summary()).collect::<Vec<_>>(),
    }))
}

#[tauri::command]
pub(super) async fn input_form_action(
    window: WebviewWindow,
    action: FormAction,
) -> Result<Value, &'static str> {
    let id = window_id(&window)?;
    if matches!(action, FormAction::Cancel) {
        close(window.app_handle(), id);
        return Ok(Value::Null);
    }
    let host = window.state::<Host>();
    // Window movement must remain available while Submit owns the busy session.
    if matches!(action, FormAction::Drag) {
        if !launcher::owns_foreground(&window) {
            return Err(STALE);
        }
        check(&host, &mut host.form.0.lock().unwrap(), id)?;
        window.start_dragging().map_err(|_| "workflowOperationFailed")?;
        return Ok(Value::Null);
    }
    if let FormAction::Stop { id: run } = action {
        let mut active = host.form.0.lock().unwrap();
        check(&host, &mut active, id)?.cards.stop(&run)?;
        return Ok(Value::Null);
    }
    if let FormAction::Resize { height } = action {
        check(&host, &mut host.form.0.lock().unwrap(), id)?;
        workspace::resize(&window, height)?;
        return Ok(Value::Null);
    }
    // A native drop is a user gesture even while Explorer or Finder retains focus.
    // Only the single-use token from this exact window can consume those files.
    if let FormAction::Drop { token } = action {
        return workspace::consume_drop(&window, id, &token).await;
    }
    // A permission sheet may own focus. Polling and cancellation cannot start
    // capture or attach bytes, but still require the current form session.
    if let FormAction::Recording {
        command: command @ (recording::Command::Status { .. } | recording::Command::Cancel { .. }),
    } = action {
        if check(&host, &mut host.form.0.lock().unwrap(), id).is_err() {
            host.recorder.close(window.label());
            return Err(STALE);
        }
        return host.recorder.action(window.label(), command).map(|(info, _)| info);
    }
    let activity = begin(&window, id)?;
    if !matches!(action, FormAction::Recording { .. }) && host.recorder.active(window.label()) {
        return Err("recordingBusy");
    }
    match action {
        FormAction::Recording { command } => {
            authorize_method(&activity, Modality::Audio, FormMethod::Microphone)?;
            let (mut info, bytes) = {
                let mut active = host.form.0.lock().unwrap();
                check(&host, &mut active, id)?;
                host.recorder.action(window.label(), command)?
            };
            if let Some(bytes) = bytes {
                let mut attached = attach(
                    &activity,
                    Modality::Audio,
                    FormMethod::Microphone,
                    "Recording.wav".into(),
                    move |workspace| workflow::acquire_bytes(workspace, bytes, Modality::Audio),
                ).await?;
                attached["audio"] = info["audio"].take();
                attached["elapsed_ms"] = info["elapsed_ms"].take();
                return Ok(attached);
            }
            Ok(info)
        }
        FormAction::File { modality, replace } => {
            let kinds = {
                let mut active = host.form.0.lock().unwrap();
                let session = check(&host, &mut active, id)?;
                let kinds = session.file_modalities(modality);
                if kinds.is_empty() {
                    return Err("workflowInputFormInvalid");
                }
                kinds
            };
            let multiple = replace.is_none() && kinds.contains(&Modality::Document);
            let paths = acquisition::choose_files_for(&window, multiple, workspace::extensions(&kinds)).await?;
            if paths.is_empty() {
                return Ok(Value::Null);
            }
            workspace::add_files(&activity, paths, modality, replace.as_deref()).await
        }
        FormAction::PasteImage => {
            authorize_method(&activity, Modality::Image, FormMethod::Paste)?;
            let clipboard = super::ReadSource::at_shortcut();
            attach(
                &activity,
                Modality::Image,
                FormMethod::Paste,
                String::new(),
                move |workspace| match super::clipboard::read_image(clipboard, MAX_SAMPLE_MEDIA) {
                    Ok(Some(bytes)) => workflow::acquire_bytes(workspace, bytes, Modality::Image),
                    Ok(None) => Ok(InputRead::Unavailable(workflow::InputMiss::FormatMissing)),
                    #[cfg(target_os = "macos")]
                    Err(super::clipboard::ReadError::PermissionDenied) => {
                        Err(workflow::InputFault::PermissionDenied)
                    }
                    Err(_) => Err(workflow::InputFault::ReadFailed),
                },
            )
            .await
        }
        FormAction::Screenshot => {
            authorize_method(&activity, Modality::Image, FormMethod::Screenshot)?;
            let Some(png) = super::screenshot::open(&window, true).await? else { return Ok(Value::Null); };
            let preview = png.clone();
            let preview = tauri::async_runtime::spawn_blocking(move || super::screenshot::thumbnail(&preview)).await
                .map_err(|_| "workflowInvalidMedia")??;
            let mut attached = attach(
                &activity,
                Modality::Image,
                FormMethod::Screenshot,
                "Screenshot.png".into(),
                move |workspace| workflow::acquire_bytes(workspace, png, Modality::Image),
            ).await?;
            attached["preview"] = json!(preview);
            Ok(attached)
        }
        FormAction::Remove { modality, id } => {
            let mut active = host.form.0.lock().unwrap();
            let files = &mut check(&host, &mut active, activity.id)?.attachments;
            let position = files.iter().position(|file| file.id == id && file.modality == modality).ok_or(STALE)?;
            files.remove(position);
            Ok(Value::Null)
        }
        FormAction::Submit { text } => submit(&activity, &window, text).await,
        FormAction::Restore { id: result } => {
            let mut active = host.form.0.lock().unwrap();
            let session = check(&host, &mut active, id)?;
            session.attachments = session.cards.snapshot(&result)?.clone();
            session.pending = None;
            Ok(Value::Null)
        }
        FormAction::CopyResult { id: result, text } => cards::copy(window, id, result, text).await,
        FormAction::SaveImage { id: result, index } => cards::save(&window, id, &result, Some(index)).await,
        FormAction::SaveImages { id: result } => cards::save(&window, id, &result, None).await,
        FormAction::DiscardResult { id: result } => {
            let mut active = host.form.0.lock().unwrap();
            check(&host, &mut active, id)?.cards.discard(&result)?;
            Ok(Value::Null)
        }
        FormAction::Drag | FormAction::Stop { .. } => unreachable!(),
        FormAction::Cancel | FormAction::Resize { .. } | FormAction::Drop { .. } => unreachable!(),
    }
}

fn authorize_method(
    activity: &Activity,
    modality: Modality,
    method: FormMethod,
) -> Result<(), &'static str> {
    let host = activity.app.state::<Host>();
    let mut active = host.form.0.lock().unwrap();
    let session = check(&host, &mut active, activity.id)?;
    if !session.fields.iter().any(|field| field.modality == modality && field.methods.contains(&method))
    {
        return Err("workflowInputFormInvalid");
    }
    Ok(())
}

async fn attach(
    activity: &Activity,
    modality: Modality,
    method: FormMethod,
    name: String,
    read: impl FnOnce(&Path) -> Result<InputRead, workflow::InputFault> + Send + 'static,
) -> Result<Value, &'static str> {
    let file = stage(activity, modality, method, name, read).await?;
    // Only the explicit Record again operation replaces a previous take.
    // A capture must never silently discard an uploaded image or audio file.
    let replace = if method == FormMethod::Microphone {
        let host = activity.app.state::<Host>();
        let mut active = host.form.0.lock().unwrap();
        check(&host, &mut active, activity.id)?.attachments.iter()
            .find(|other| other.method == FormMethod::Microphone).map(|other| other.id.clone())
    } else {
        None
    };
    workspace::install(activity, vec![file], replace.as_deref())
}

async fn stage(
    activity: &Activity,
    modality: Modality,
    method: FormMethod,
    name: String,
    read: impl FnOnce(&Path) -> Result<InputRead, workflow::InputFault> + Send + 'static,
) -> Result<Arc<Attachment>, &'static str> {
    let host = activity.app.state::<Host>();
    let workspace = host
        .workflows
        .as_ref()
        .map_err(|error| *error)?
        .capture_workspace()?;
    let staging = workspace.clone();
    let reply = tauri::async_runtime::spawn_blocking(move || read(staging.path()))
        .await
        .map_err(|_| "workflowInvalidMedia")?;
    let data = match reply {
        Ok(InputRead::Found(data)) => data,
        Err(workflow::InputFault::PermissionDenied) => {
            return Err("workflowInputFault_permission_denied")
        }
        _ => return Err("workflowInvalidMedia"),
    };
    Ok(Arc::new(Attachment {
        id: uuid::Uuid::new_v4().to_string(), modality, method, name, data, workspace,
    }))
}

async fn submit(
    activity: &Activity,
    window: &WebviewWindow,
    text: Option<String>,
) -> Result<Value, &'static str> {
    let app = &activity.app;
    let host = app.state::<Host>();
    let (item, origin, attachments, allows_text) = {
        let mut active = host.form.0.lock().unwrap();
        let session = check(&host, &mut active, activity.id)?;
        (
            session.item.clone(),
            session.origin,
            session.attachments.clone(),
            session.fields.iter().any(|field| field.modality == Modality::Text),
        )
    };
    workspace::check_slots(attachments.iter().map(|file| file.modality))?;
    if text
        .as_ref()
        .is_some_and(|text| text.len() > workflow::MAX_TEXT || text.contains('\0'))
        || (text.is_some() && !allows_text)
    {
        return Err("workflowInputFormInvalid");
    }
    let text = text.filter(|text| !text.trim().is_empty());
    let workspace = host
        .workflows
        .as_ref()
        .map_err(|error| *error)?
        .capture_workspace()?;
    let staged = workspace.clone();
    let data = tauri::async_runtime::spawn_blocking(move || {
        let mut data = Data {
            text,
            ..Data::default()
        };
        let mut documents = Vec::new();
        for attachment in attachments {
            let copied = acquisition::copy_collected_data(
                &attachment.data,
                attachment.workspace.path(),
                staged.path(),
            )?;
            if attachment.modality == Modality::Document {
                documents.push(copied.document.ok_or(workflow::InputFault::InvalidResult)?);
            } else {
                data.assign(attachment.modality.field(), &copied);
            }
        }
        if !documents.is_empty() {
            data.document = Some(workflow::Document::combine(documents)
                .ok_or(workflow::InputFault::InvalidResult)?);
        }
        Ok::<Data, workflow::InputFault>(data)
    })
    .await
    .map_err(|_| "workflowInvalidMedia")?
    .map_err(|_| "workflowInvalidMedia")?;
    let outcome = workflow::submit_form_input(&item.workflow, workspace.path(), data).await;
    let InputOutcome::Ready { data, .. } = outcome else {
        return Ok(json!({"diagnostic": outcome.diagnostic()}));
    };
    if cards::supported(&item) {
        return cards::run(activity, window, &item, workspace.path(), data).await;
    }
    restore_origin(activity, window, origin).await?;
    let epoch = desktop::focus_epoch();
    check(&host, &mut host.form.0.lock().unwrap(), activity.id)?;
    close(app, activity.id);
    let draft = Draft::Clipboard {
        text: data.text.clone().unwrap_or_default(),
        origin,
    };
    tauri::async_runtime::spawn(launcher::run_prepared(
        app.clone(),
        activity.id,
        origin,
        epoch,
        item,
        Matched {
            data,
            draft,
            workspace,
        },
    ));
    Ok(Value::Null)
}

async fn restore_origin(
    activity: &Activity,
    window: &WebviewWindow,
    origin: isize,
) -> Result<(), &'static str> {
    let id = activity.id;
    let window = window.clone();
    let (reply, ready) = oneshot::channel();
    activity
        .app
        .run_on_main_thread(move || {
            let host = window.state::<Host>();
            let can_restore = check(&host, &mut host.form.0.lock().unwrap(), id).is_ok()
                && host.review.lock().unwrap().gate.job().is_none()
                && launcher::owns_foreground(&window);
            if can_restore {
                desktop::activate_source(origin);
            }
            let _ = reply.send(can_restore);
        })
        .map_err(|_| STALE)?;
    if !ready.await.map_err(|_| STALE)? {
        return Err(STALE);
    }
    tokio::time::timeout(Duration::from_millis(450), async {
        while desktop::foreground() != origin {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .map_err(|_| STALE)
}
