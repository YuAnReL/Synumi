use super::{
    acquisition::{self, CaptureWorkspace, FocusReads, Reader},
    app_page, cancel, desktop, finish_shortcut_error, fit_panel, form, run_workflow_input,
    screenshot, settings, start_review, workflow_text_input, AppHandle, Data, Draft, Failure, Host,
    InputDiagnostic, InputFault, InputMiss, InputOutcome, Notice, SavedWorkflow, Settings,
    Workflows, REVIEW_WINDOW, TRAY_WINDOW,
};
use serde_json::{json, Value};
use std::{
    future::pending,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use synumi_refinement::modules::workflow::{Input, Modality};
use tauri::{
    webview::NewWindowResponse, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tokio::{
    sync::{oneshot, watch, Semaphore},
    task::JoinSet,
    time::Instant,
};

const WINDOW_PREFIX: &str = "workflow-launcher-";
const CHANGE_EVENT: &str = "workflow-launcher-changed";
const SESSION_LIFETIME: Duration = Duration::from_secs(60);
const FOCUS_BUDGET: Duration = Duration::from_millis(650);
const MATCH_BUDGET: Duration = Duration::from_secs(5);
const MATCH_CONCURRENCY: usize = 4;
const WIDTH: f64 = 460.0;
const HEIGHT: f64 = 386.0;

#[derive(Default)]
pub(super) struct Launcher(Mutex<Option<Session>>);

struct Session {
    id: u64,
    origin: isize,
    epoch: u64,
    rows: Vec<Row>,
    _cancel_on_drop: watch::Sender<()>,
}

struct Row {
    item: Arc<SavedWorkflow>,
    diagnostic: Option<InputDiagnostic>,
    matched: Option<Matched>,
}

impl Row {
    fn copy_text_to_retry(&self) -> bool {
        let Some(InputDiagnostic::NoMatch(details)) = &self.diagnostic else {
            return false;
        };
        if !self.item.is_builtin() || !details.missing_modalities.contains(&Modality::Text) {
            return false;
        }
        let scripted = self.item.workflow.scripted_input();
        details.failed_checks.iter().any(|check| {
            check.modality == Some(Modality::Text)
                && check.source.as_deref().is_some_and(|alias| {
                    scripted.map_or(alias == "clipboard", |(input, _)| {
                        input.sources.get(alias) == Some(&Input::Clipboard)
                    })
                })
        })
    }
}

pub(super) struct Matched {
    pub(super) data: Data,
    pub(super) draft: Draft,
    pub(super) workspace: Arc<CaptureWorkspace>,
}

enum Selection {
    Run(Matched),
    Form,
}
fn label(id: u64) -> String {
    format!("{WINDOW_PREFIX}{id}")
}

fn window_id(window: &WebviewWindow) -> Result<u64, &'static str> {
    window
        .label()
        .strip_prefix(WINDOW_PREFIX)
        .and_then(|id| id.parse().ok())
        .ok_or("workflowLauncherStale")
}

fn close(app: &AppHandle, id: u64) {
    let host = app.state::<Host>();
    let mut active = host.launcher.0.lock().unwrap();
    if active.as_ref().is_some_and(|session| session.id == id) {
        active.take();
    }
    drop(active);
    if let Some(window) = app.get_webview_window(&label(id)) {
        let _ = window.destroy();
    }
}

pub(super) fn owns_foreground(window: &WebviewWindow) -> bool {
    desktop::review_focus(window) == Some(desktop::foreground())
}

pub(super) fn has_focus(app: &AppHandle) -> bool {
    app.webview_windows()
        .values()
        .any(|window| window.label().starts_with(WINDOW_PREFIX) && owns_foreground(window))
}

pub(super) fn shortcut(app: &AppHandle, store: &Workflows) {
    let host = app.state::<Host>();
    let previous = host
        .launcher
        .0
        .lock()
        .unwrap()
        .as_ref()
        .map(|session| session.id);
    if let Some(id) = previous {
        let focused = has_focus(app);
        close(app, id);
        if focused {
            return;
        }
    }
    if [settings::WINDOW, TRAY_WINDOW, REVIEW_WINDOW]
        .into_iter()
        .any(|label| {
            app.get_webview_window(label)
                .is_some_and(|window| window.is_focused().unwrap_or(false))
        })
        || form::has_focus(app) || screenshot::has_focus(app)
        || host.review.lock().unwrap().gate.job().is_some()
    {
        return;
    }
    let epoch = desktop::focus_epoch();
    let origin = desktop::foreground();
    if origin == 0 {
        return;
    }
    form::close_active(app);
    let clipboard = super::ReadSource::at_shortcut();
    let id = host.input_attempt.fetch_add(1, Ordering::AcqRel) + 1;
    let items = store.launch_candidates();
    let (release, mut closed) = watch::channel(());
    *host.launcher.0.lock().unwrap() = Some(Session {
        id,
        origin,
        epoch,
        _cancel_on_drop: release,
        rows: items
            .iter()
            .map(|item| Row {
                item: Arc::clone(item),
                diagnostic: None,
                matched: None,
            })
            .collect(),
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            _ = closed.changed() => {},
            _ = tokio::time::timeout(SESSION_LIFETIME, async {
                if populate(&app, id, origin, epoch, clipboard, items).await {
                    pending::<()>().await;
                }
            }) => close(&app, id),
        }
    });
}

async fn capture_focus(app: &AppHandle, origin: isize, epoch: u64) -> FocusReads {
    let result = match workflow_text_input(app, origin) {
        Ok(Some(input)) => tokio::time::timeout(FOCUS_BUDGET, input.capture_ranges(origin)).await,
        Ok(None) => return FocusReads::unavailable(InputMiss::Unreadable),
        Err(fault) => return FocusReads::fault(fault),
    };
    if desktop::foreground() != origin || desktop::focus_epoch() != epoch {
        return FocusReads::unavailable(InputMiss::SourceChanged);
    }
    match result {
        Ok(Ok((focused, selected))) => FocusReads::new(focused, selected),
        Ok(Err(Failure::Capture)) => FocusReads::unavailable(InputMiss::Unreadable),
        Ok(Err(_)) => FocusReads::fault(InputFault::ReadFailed),
        // A bounded focus read can finish before the connector reports an unsupported control.
        // Let the workflow apply its own fallback when focus cannot provide text in time.
        Err(_) => FocusReads::unavailable(InputMiss::Unreadable),
    }
}

async fn populate(
    app: &AppHandle,
    id: u64,
    origin: isize,
    epoch: u64,
    clipboard: super::ReadSource,
    mut items: Vec<Arc<SavedWorkflow>>,
) -> bool {
    items.retain(|item| item.workflow.interactive_input().is_none());
    let needs_focus = items
        .iter()
        .any(|item| match item.workflow.scripted_input() {
            Some((input, _)) => input.sources.values().any(|kind| kind.is_focused()),
            None => item
                .workflow
                .input()
                .is_some_and(|(kind, _)| kind.is_focused()),
        });
    let focus = if needs_focus {
        capture_focus(app, origin, epoch).await
    } else {
        FocusReads::unavailable(InputMiss::Unreadable)
    };
    if !origin_is_current(app, id, origin, epoch) || show(app, id, origin, epoch).await.is_err() {
        return false;
    }
    if items.is_empty() {
        return true;
    }
    let host = app.state::<Host>();
    let Ok(store) = &host.workflows else {
        return false;
    };
    let Ok(workspace) = store.capture_workspace() else {
        for item in &items {
            update(
                app,
                id,
                item,
                InputDiagnostic::Error {
                    code: InputFault::ReadFailed,
                },
                None,
            );
        }
        return true;
    };
    let reader = Reader::new(app, origin, clipboard, workspace, Some(focus));
    let available = Arc::new(Semaphore::new(MATCH_CONCURRENCY));
    let deadline = Instant::now() + MATCH_BUDGET;
    let mut tasks = JoinSet::new();
    for item in items {
        let reader = reader.clone();
        let available = available.clone();
        tasks.spawn(async move {
            let result = tokio::time::timeout_at(deadline, async {
                let _permit = available
                    .acquire()
                    .await
                    .expect("launcher semaphore stays open");
                reader.candidate(&item).await
            })
            .await
            .unwrap_or((InputOutcome::Error(InputFault::Timeout), None));
            let diagnostic = result.0.diagnostic();
            let matched = match result {
                (InputOutcome::Ready { data, .. }, Some(draft)) => Some(Matched {
                    data,
                    draft,
                    workspace: reader.workspace.clone(),
                }),
                _ => None,
            };
            (item, diagnostic, matched)
        });
    }
    while let Some(task) = tasks.join_next().await {
        if let Ok((item, diagnostic, matched)) = task {
            update(app, id, &item, diagnostic, matched);
        }
    }
    // A worker panic must not leave the row in a checking state for this session.
    let mut active = host.launcher.0.lock().unwrap();
    if let Some(session) = active.as_mut().filter(|session| session.id == id) {
        for row in session.rows.iter_mut().filter(|row| {
            row.diagnostic.is_none() && row.item.workflow.interactive_input().is_none()
        }) {
            row.diagnostic = Some(InputDiagnostic::Error {
                code: InputFault::ReadFailed,
            });
        }
    }
    drop(active);
    let _ = app.emit_to(label(id), CHANGE_EVENT, ());
    true
}

fn update(
    app: &AppHandle,
    id: u64,
    item: &SavedWorkflow,
    diagnostic: InputDiagnostic,
    matched: Option<Matched>,
) {
    let host = app.state::<Host>();
    let mut active = host.launcher.0.lock().unwrap();
    let Some(row) = active
        .as_mut()
        .filter(|session| session.id == id)
        .and_then(|session| session.rows.iter_mut().find(|row| row.item.id == item.id))
    else {
        return;
    };
    row.diagnostic = Some(diagnostic.clone());
    row.matched = matched;
    if let Ok(store) = &host.workflows {
        store.input_diagnostic(item, id, diagnostic);
    }
    drop(active);
    let _ = app.emit_to(label(id), CHANGE_EVENT, ());
    let _ = app.emit_to(settings::WINDOW, "workflow-input-diagnostic", &item.id);
}

fn origin_is_current(app: &AppHandle, id: u64, origin: isize, epoch: u64) -> bool {
    app.state::<Host>().input_attempt.load(Ordering::Acquire) == id
        && desktop::focus_epoch() == epoch
        && desktop::foreground() == origin
}

async fn show(app: &AppHandle, id: u64, origin: isize, epoch: u64) -> Result<(), &'static str> {
    let window = WebviewWindowBuilder::new(app, label(id), WebviewUrl::App("launcher.html".into()))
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
        .on_navigation(|url| app_page(url) && url.path() == "/launcher.html")
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()
        .map_err(|_| "workflowLauncherStale")?;
    // Building the WebView can take long enough for the user to switch apps or press the shortcut again.
    if !origin_is_current(app, id, origin, epoch)
        || !app
            .state::<Host>()
            .launcher
            .0
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|session| session.id == id)
    {
        let _ = window.destroy();
        return Err("workflowLauncherStale");
    }
    window.on_window_event({
        let window = window.clone();
        let focused = AtomicBool::new(false);
        move |event| match event {
            WindowEvent::Focused(true) => focused.store(true, Ordering::Release),
            WindowEvent::Focused(false) if focused.load(Ordering::Acquire) => {
                let window = window.clone();
                tauri::async_runtime::spawn(async move {
                    // WebView focus can move during activation. Close only after the
                    // native launcher has actually yielded the foreground.
                    tokio::time::sleep(Duration::from_millis(80)).await;
                    if !owns_foreground(&window) {
                        close(window.app_handle(), id);
                    }
                });
            }
            WindowEvent::Destroyed => {
                let host = window.state::<Host>();
                let mut active = host.launcher.0.lock().unwrap();
                if active.as_ref().is_some_and(|session| session.id == id) {
                    active.take();
                }
            }
            _ => {}
        }
    });
    let monitor = desktop::source_window_anchor(origin)
        .and_then(|(x, y, _)| window.monitor_from_point(x, y).ok().flatten())
        .or_else(|| window.current_monitor().ok().flatten());
    if let Some(monitor) = monitor {
        let work = monitor.work_area();
        let size = fit_panel(&window, WIDTH, HEIGHT, work.size, monitor.scale_factor());
        let _ = window.set_size(size);
        let _ = window.set_position(PhysicalPosition::new(
            work.position.x + (work.size.width.saturating_sub(size.width) / 2) as i32,
            work.position.y + (work.size.height.saturating_sub(size.height) / 3) as i32,
        ));
    }
    let (reply, result) = oneshot::channel();
    let active_app = app.clone();
    app.run_on_main_thread(move || {
        let shown = if origin_is_current(&active_app, id, origin, epoch) {
            window
                .show()
                .and_then(|_| window.set_focus())
                .map_err(|_| "workflowLauncherStale")
        } else {
            Err("workflowLauncherStale")
        };
        #[cfg(windows)]
        if shown.is_ok() && !owns_foreground(&window) {
            if let Some(target) = desktop::review_focus(&window) {
                desktop::activate_source(target);
            }
        }
        let _ = reply.send(shown);
    })
    .map_err(|_| "workflowLauncherStale")?;
    result.await.map_err(|_| "workflowLauncherStale")?
}

#[tauri::command]
pub(super) fn launcher_state(window: WebviewWindow) -> Result<Value, &'static str> {
    let id = window_id(&window)?;
    let host = window.state::<Host>();
    let active = host.launcher.0.lock().unwrap();
    let session = active
        .as_ref()
        .filter(|session| session.id == id)
        .ok_or("workflowLauncherStale")?;
    Ok(json!({
        "language": window.state::<Settings>().ui_language(),
        "rows": session.rows.iter().map(|row| json!({
            "id": row.item.id,
            "name": row.item.workflow.name,
            "builtin": row.item.is_builtin(),
            "shortcut": row.item.shortcut,
            "diagnostic": row.diagnostic,
            "copyTextToRetry": row.copy_text_to_retry(),
            "matched": row.matched.is_some(),
            "interactive": row.item.workflow.interactive_input().is_some(),
        })).collect::<Vec<_>>(),
    }))
}

#[tauri::command]
pub(super) async fn launcher_action(
    window: WebviewWindow,
    action: String,
    workflow_id: Option<String>,
) -> Result<(), &'static str> {
    let id = window_id(&window)?;
    let app = window.app_handle().clone();
    if action == "dismiss" {
        close(&app, id);
        return Ok(());
    }
    let workflow_id = workflow_id
        .filter(|_| action == "run")
        .ok_or("workflowLauncherStale")?;
    let (reply, selected) = oneshot::channel();
    let selected_app = app.clone();
    let source = window.clone();
    app.run_on_main_thread(move || {
        let result = claim(&selected_app, &window, id, &workflow_id);
        let _ = reply.send(result);
    })
    .map_err(|_| "workflowLauncherStale")?;
    let (origin, epoch, item, choice) = selected.await.map_err(|_| "workflowLauncherStale")??;
    match choice {
        Selection::Run(matched) => {
            tauri::async_runtime::spawn(run_selected(app, id, origin, epoch, item, matched));
            Ok(())
        }
        Selection::Form => {
            let result = form::open(&app, id, origin, epoch, item, Some(&source)).await;
            let _ = source.destroy();
            result
        }
    }
}

fn claim(
    app: &AppHandle,
    window: &WebviewWindow,
    id: u64,
    workflow_id: &str,
) -> Result<(isize, u64, Arc<SavedWorkflow>, Selection), &'static str> {
    let host = app.state::<Host>();
    let store = host.workflows.as_ref().map_err(|error| *error)?;
    let mut active = host.launcher.0.lock().unwrap();
    let session = active
        .as_mut()
        .filter(|session| {
            session.id == id
                && desktop::focus_epoch() == session.epoch
                && host.input_attempt.load(Ordering::Acquire) == id
                && owns_foreground(window)
        })
        .ok_or("workflowLauncherStale")?;
    let row = session
        .rows
        .iter_mut()
        .find(|row| row.item.id == workflow_id)
        .filter(|row| store.current_revision(&row.item))
        .ok_or("workflowLauncherStale")?;
    let choice = if row.item.workflow.interactive_input().is_some() {
        Selection::Form
    } else {
        Selection::Run(row.matched.take().ok_or("workflowInputNoMatch")?)
    };
    let (origin, epoch, item) = (session.origin, session.epoch, row.item.clone());
    let previous = active.take();
    drop(active);
    if matches!(choice, Selection::Run(_)) {
        desktop::activate_source(origin);
        let _ = window.destroy();
    }
    drop(previous);
    Ok((origin, epoch, item, choice))
}

async fn run_selected(
    app: AppHandle,
    attempt: u64,
    origin: isize,
    epoch: u64,
    item: Arc<SavedWorkflow>,
    matched: Matched,
) {
    let host = app.state::<Host>();
    let Ok(store) = &host.workflows else {
        return;
    };
    let restored = tokio::time::timeout(Duration::from_millis(450), async {
        while desktop::foreground() != origin {
            if desktop::focus_epoch() != epoch {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        true
    })
    .await;
    let current =
        || origin_is_current(&app, attempt, origin, epoch) && store.current_revision(&item);
    if restored != Ok(true) || !current() {
        return;
    }
    if let Some(snapshot) = matched.draft.input() {
        let Ok(module) = &host.module_host else {
            return;
        };
        if module.input.verify(snapshot, None).await.is_err() {
            if current() {
                cancel(&app, None, Notice::Problem(Failure::Verify));
            }
            return;
        }
    }
    let workspace = match store.capture_workspace() {
        Ok(workspace) => workspace,
        Err(_) => {
            if current() {
                cancel(&app, None, Notice::Problem(Failure::Setup));
            }
            return;
        }
    };
    let input = tauri::async_runtime::spawn_blocking({
        let workspace = workspace.clone();
        let captured = matched.workspace;
        let data = matched.data;
        move || acquisition::copy_collected_data(&data, captured.path(), workspace.path())
    })
    .await;
    if !current() {
        return;
    }
    let Ok(Ok(data)) = input else {
        cancel(&app, None, Notice::Problem(Failure::Capture));
        return;
    };
    run_prepared(
        app,
        attempt,
        origin,
        epoch,
        item,
        Matched {
            data,
            draft: matched.draft,
            workspace,
        },
    )
    .await;
}

pub(super) async fn run_prepared(
    app: AppHandle,
    attempt: u64,
    origin: isize,
    epoch: u64,
    item: Arc<SavedWorkflow>,
    matched: Matched,
) {
    let host = app.state::<Host>();
    let Ok(store) = &host.workflows else {
        return;
    };
    let current =
        || origin_is_current(&app, attempt, origin, epoch) && store.current_revision(&item);
    if !current() {
        return;
    }
    let Some(id) = start_review(&app, &item, epoch) else {
        return;
    };
    if !current() {
        cancel(&app, Some(id), Notice::Hidden);
        return;
    }
    let Ok(mut record) = store.start_with_workspace(&item, Some(matched.workspace.path())) else {
        cancel(&app, Some(id), Notice::Problem(Failure::Setup));
        return;
    };
    if let Err(error) = run_workflow_input(
        &app,
        id,
        origin,
        &item,
        &mut record,
        matched.draft,
        Ok(matched.data),
    )
    .await
    {
        finish_shortcut_error(&app, id, origin, error, &item, &mut record);
    }
}
