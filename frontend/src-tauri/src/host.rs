use crate::{
    desktop,
    failure::Failure,
    input::{
        self,
        clipboard::{self, ReadSource},
        draft_after_capture, Draft, Snapshot,
    },
    module_host::ModuleHost,
    output,
    review::{Gate, Phase},
    settings::{self, Settings},
    workflows::{acquisition, FormalRun, SavedWorkflow, Workflows},
};
use serde_json::{json, Value};
use synumi_refinement::modules::workflow::{
    self, Data, Input as WorkflowInput, InputDiagnostic, InputFault, InputMiss, InputOutcome,
    InputRead, Output as WorkflowOutput, Run,
};
use std::{
    cell::Cell,
    future::{pending, Future},
    sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{
    tray::TrayIconBuilder,
    webview::{NewWindowResponse, PageLoadEvent},
    AppHandle, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, RunEvent, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
#[cfg(windows)]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri_plugin_global_shortcut::ShortcutState;
use tokio::sync::oneshot;

mod form;
mod launcher;
mod recording;
mod screenshot;

const REVIEW_WINDOW: &str = "review";
const TRAY_WINDOW: &str = "tray-menu";
const DEBUG_GUIDE_FLAG: &str = "--debug-guide";
const REVIEW_WIDTH: f64 = 624.0;
const REVIEW_HEIGHT: f64 = 88.0;
const PROBLEM_HEIGHT: f64 = 64.0;
const GUIDE_WIDTH: f64 = 900.0;
const GUIDE_HEIGHT: f64 = 810.0;
const MIN_REVIEW_HEIGHT: u32 = 52;
const LIFETIME: Duration = Duration::from_secs(300);
const PROBLEM_LIFETIME: Duration = Duration::from_secs(4);
const POLL: Duration = Duration::from_millis(200);

#[derive(Clone, Copy)]
enum Notice {
    Hidden,
    Welcome { first_launch: bool },
    Problem(Failure),
    LauncherShortcutUnavailable,
    DraftProblem {
        id: u64,
        error: Failure,
        original: isize,
        bounds: Option<(f64, f64, f64)>,
    },
}

impl Notice {
    fn for_failure(id: u64, error: Failure, original: isize, snapshot: Option<&Snapshot>) -> Self {
        let (original, bounds) = match snapshot {
            Some(Snapshot { origin, bounds: Some(bounds), .. }) => (*origin, Some(*bounds)),
            None if matches!(error, Failure::Capture) => (original, None),
            _ => return Self::Hidden,
        };
        Self::DraftProblem { id, error, original, bounds }
    }
}

struct Review {
    gate: Gate<Draft>,
    notice: Notice,
    dragged_id: Option<u64>,
    display_only: bool,
    workflow_delivery: Option<(u64, oneshot::Sender<Result<(), Failure>>)>,
}

impl Review {
    fn new() -> Self {
        Self { gate: Gate::new(), notice: Notice::Hidden, dragged_id: None, display_only: false, workflow_delivery: None }
    }

    fn capture(&mut self, id: u64, draft: Draft, now: Instant) -> bool {
        self.gate.captured(id, draft, now + LIFETIME)
    }

    fn track_delivery(&mut self, id: u64) -> oneshot::Receiver<Result<(), Failure>> {
        let (sender, receiver) = oneshot::channel();
        self.workflow_delivery = Some((id, sender));
        receiver
    }

    fn resolve_delivery(&mut self, id: u64, result: Result<(), Failure>) {
        if let Some((_, sender)) = self.workflow_delivery.take_if(|(review, _)| *review == id) {
            let _ = sender.send(result);
        }
    }

    fn cancel(&mut self, id: Option<u64>) -> bool {
        if !self.gate.cancel(id) {
            return false;
        }
        self.workflow_delivery = None;
        true
    }

    fn dismiss_clipboard(&mut self) -> bool {
        let id = self.gate.job().filter(|job| {
            matches!(job.snapshot, Some(Draft::Clipboard { .. }))
        }).map(|job| job.id);
        id.is_some_and(|id| self.cancel(Some(id)))
    }

    fn dismiss_draft_problem(&mut self, id: u64) -> bool {
        if !matches!(self.notice, Notice::DraftProblem { id: active, .. } if active == id) {
            return false;
        }
        self.notice = Notice::Hidden;
        true
    }

    fn visible(&self) -> bool {
        self.gate
            .job()
            .is_some_and(|job| job.phase != Phase::Capturing)
            || !matches!(self.notice, Notice::Hidden)
    }

    fn view(&self, shortcut: &str) -> Value {
        if let Some(job) = self.gate.job() {
            let phase = match job.phase {
                Phase::Capturing => return json!({"phase":"paused"}),
                Phase::Refining => "refining",
                Phase::Ready => "ready",
                Phase::Applying => return json!({"id":job.id, "phase":"applying"}),
            };
            if let Some(draft) = &job.snapshot {
                let (original, clipboard, copy_only) = match draft {
                    Draft::Input(snapshot) => (&snapshot.text, false, snapshot.copy_only),
                    Draft::Clipboard { text, .. } => (text, true, true),
                };
                return json!({"id":job.id, "phase":phase, "original":original, "refined":job.proposal, "preview":job.preview,
                    "clipboard":clipboard, "copy_only":copy_only, "display_only":self.display_only,
                    "unchanged":job.proposal.as_deref() == Some(original.as_str())});
            }
        }
        match self.notice {
            Notice::Hidden => json!({"phase":"paused"}),
            Notice::Welcome { .. } => json!({"phase":"welcome", "shortcut":shortcut}),
            Notice::Problem(error) | Notice::DraftProblem { error, .. } => {
                let mut view = json!({"phase":"setup-error", "message":error.message(), "message_key":error.message_key()});
                if let Failure::Workflow { document: Some(number), .. } = error {
                    view["document_number"] = json!(number);
                }
                view
            }
            Notice::LauncherShortcutUnavailable => {
                json!({"phase":"setup-error", "message_key":"workflowLauncherShortcutUnavailable",
                    "message":"The workflow list shortcut is unavailable. Choose another combination in Dashboard → General."})
            }
        }
    }
}

struct Host {
    review: Mutex<Review>,
    origin_epoch: AtomicU64,
    input_attempt: AtomicU64,
    launcher: launcher::Launcher,
    form: form::Forms,
    recorder: recording::Recorder,
    screenshots: screenshot::Screenshots,
    window_layout: tokio::sync::Mutex<PopupLayout>,
    tray: tokio::sync::Mutex<()>,
    module_host: Result<ModuleHost, Failure>,
    workflows: Result<Workflows, &'static str>,
    clipboard_listener: Option<clipboard::Listener>,
    #[cfg(windows)]
    focus_listener: Option<desktop::FocusListener>,
}

#[derive(PartialEq, Eq)]
enum PopupLayout {
    Review,
    Clipboard,
    Guide,
    DraftProblem,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PopupPlacement {
    NearInput,
    AboveInput,
    KeepPosition,
}

fn companion(app: &AppHandle) -> Option<isize> {
    desktop::review_focus(&app.get_webview_window(REVIEW_WINDOW)?)
}

fn original_or_review_has_focus(app: &AppHandle, original: isize) -> bool {
    if desktop::focus_epoch() != app.state::<Host>().origin_epoch.load(Ordering::Acquire) {
        return false;
    }
    let foreground = desktop::foreground();
    foreground == original || companion(app) == Some(foreground)
}

fn popup_monitor(
    window: &WebviewWindow,
    bounds: Option<(f64, f64, f64)>,
) -> Option<(Monitor, Option<(f64, f64, f64)>)> {
    if let Some((x, y, width)) = bounds {
        if let Ok(Some(monitor)) = window.monitor_from_point(x, y) {
            return Some((monitor, Some((x, y, width))));
        }
    }
    window.current_monitor().ok().flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
        .map(|monitor| (monitor, None))
}

fn max_review_height(monitor: &Monitor) -> u32 {
    (f64::from(monitor.work_area().size.height) / monitor.scale_factor()).floor() as u32
}

fn place(window: &WebviewWindow, bounds: Option<(f64, f64, f64)>, height: f64, placement: PopupPlacement) -> bool {
    let above_only = placement == PopupPlacement::AboveInput;
    let keep_position = placement == PopupPlacement::KeepPosition;
    let target = popup_monitor(window, if keep_position { None } else { bounds });
    if above_only && !target.as_ref().is_some_and(|(_, anchor)| anchor.is_some()) {
        return false;
    }
    let Some((monitor, anchor)) = target else {
        let sized = window.set_size(tauri::LogicalSize::new(REVIEW_WIDTH, height.min(REVIEW_HEIGHT)));
        return (keep_position || window.center().is_ok()) && sized.is_ok();
    };
    let work = monitor.work_area();
    let scale = monitor.scale_factor();
    let card_width = (REVIEW_WIDTH * scale).min(work.size.width as f64);
    let card_height = (height * scale).ceil().min(work.size.height as f64);
    let left = work.position.x as f64;
    let top = work.position.y as f64;
    let free_width = work.size.width as f64 - card_width;
    let free_height = work.size.height as f64 - card_height;
    let current_position = keep_position.then(|| window.outer_position().ok()).flatten();
    let (x, y) = if let Some((x, y, width)) = anchor {
        let above = y - card_height - 12.0 * scale;
        if above_only && above < top {
            return false;
        }
        (x + width - card_width, above)
    } else if let Some(position) = current_position {
        (f64::from(position.x), f64::from(position.y))
    } else {
        (left + free_width / 2.0, top + free_height / 2.0)
    };
    let position = PhysicalPosition::new(
        x.clamp(left, left + free_width).round() as i32,
        y.clamp(top, top + free_height).round() as i32,
    );
    let positioned = current_position == Some(position) || window.set_position(position).is_ok();
    let sized = window.set_size(PhysicalSize::new(
        card_width.round() as u32,
        card_height as u32,
    ));
    positioned && sized.is_ok()
}

fn fit_panel(
    window: &WebviewWindow,
    width: f64,
    height: f64,
    available: PhysicalSize<u32>,
    scale: f64,
) -> PhysicalSize<u32> {
    let width = width * scale;
    let height = height * scale;
    let zoom = 1.0_f64
        .min(f64::from(available.width) / width)
        .min(f64::from(available.height) / height);
    let _ = window.set_zoom(zoom);
    PhysicalSize::new(
        ((width * zoom).ceil() as u32).min(available.width),
        ((height * zoom).ceil() as u32).min(available.height),
    )
}

fn place_guide(window: &WebviewWindow) {
    let Ok(Some(monitor)) = window.current_monitor() else {
        let _ = window.set_size(tauri::LogicalSize::new(GUIDE_WIDTH, GUIDE_HEIGHT));
        let _ = window.center();
        return;
    };
    let work = monitor.work_area();
    let size = fit_panel(window, GUIDE_WIDTH, GUIDE_HEIGHT, work.size, monitor.scale_factor());
    let _ = window.set_size(size);
    let _ = window.set_position(PhysicalPosition::new(
        work.position.x + ((work.size.width - size.width) / 2) as i32,
        work.position.y + ((work.size.height - size.height) / 2) as i32,
    ));
}

fn popup(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let window = WebviewWindowBuilder::new(app, REVIEW_WINDOW, WebviewUrl::App("index.html".into()))
        .theme(app.state::<Settings>().window_theme())
        .title("Synumi")
        .inner_size(REVIEW_WIDTH, REVIEW_HEIGHT)
        .visible(false)
        .focused(false)
        .resizable(false)
        .maximizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .on_navigation(review_page)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()?;
    window.on_window_event({
        let window = window.clone();
        let last = Cell::new(None);
        move |event| {
            if !matches!(event, WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. }) {
                return;
            }
            let id = {
                let host = window.state::<Host>();
                let review = host.review.lock().unwrap();
                review.gate.job().filter(|job| {
                    job.shows_text() && review.dragged_id == Some(job.id)
                })
                    .map(|job| job.id)
            };
            let Some(id) = id else { return; };
            if let Ok(Some(monitor)) = window.current_monitor() {
                let max_height = max_review_height(&monitor);
                if last.replace(Some((id, max_height))) != Some((id, max_height)) {
                    let _ = window.emit_to(REVIEW_WINDOW, "review-work-area-changed", json!({"id": id, "max_height": max_height}));
                }
            }
        }
    });
    Ok(window)
}

fn app_page(url: &tauri::Url) -> bool {
    matches!(
        (url.scheme(), url.host_str()),
        ("http", Some("tauri.localhost")) | ("tauri", Some("localhost"))
    )
}

fn review_page(url: &tauri::Url) -> bool {
    // Tauri uses the bare custom-protocol origin for index.html on macOS.
    app_page(url) && matches!(url.path(), "" | "/" | "/index.html")
}

#[cfg(windows)]
async fn open_tray(app: &AppHandle, position: PhysicalPosition<f64>) -> tauri::Result<()> {
    const WIDTH: f64 = 230.0;
    // tray-panel in style.css: frame 16, heading 35, actions 90.
    const HEIGHT: f64 = 141.0;
    let host = app.state::<Host>();
    let _ordered = host.tray.lock().await;
    if let Some(window) = app.get_webview_window(TRAY_WINDOW) {
        return window.destroy();
    }
    let window = WebviewWindowBuilder::new(app, TRAY_WINDOW, WebviewUrl::App("tray.html".into()))
        .theme(app.state::<Settings>().window_theme())
        .title("Synumi tray")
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
        .on_navigation(|url| app_page(url) && url.path() == "/tray.html")
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()?;
    window.on_window_event({
        let window = window.clone();
        move |event| if let WindowEvent::Focused(false) = event {
            let _ = window.destroy();
        }
    });
    if let Ok(Some(monitor)) = window.monitor_from_point(position.x, position.y) {
        let work = monitor.work_area();
        let scale = monitor.scale_factor();
        let size = fit_panel(&window, WIDTH, HEIGHT, work.size, scale);
        let width = f64::from(size.width);
        let height = f64::from(size.height);
        let left = work.position.x as f64;
        let top = work.position.y as f64;
        let x = (position.x - width).clamp(left, left + work.size.width as f64 - width);
        let above = position.y - height - 5.0 * scale;
        let y = if above >= top { above } else { position.y + 5.0 * scale };
        let y = y.clamp(top, top + work.size.height as f64 - height);
        let _ = window.set_size(size);
        let _ = window.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    }
    window.show()?;
    window.set_focus()
}

#[tauri::command]
fn tray_action(window: WebviewWindow, app: AppHandle, action: String) -> Result<Value, &'static str> {
    if window.label() != TRAY_WINDOW {
        return Err("Invalid tray action");
    }
    if action == "language" {
        return Ok(json!(app.state::<Settings>().ui_language()));
    }
    if !matches!(action.as_str(), "settings" | "help" | "quit" | "dismiss") {
        return Err("Invalid tray action");
    }
    let _ = window.destroy();
    menu_action(&app, &action);
    Ok(json!(true))
}

fn menu_action(app: &AppHandle, action: &str) {
    match action {
        "settings" => request_settings(app),
        "help" => welcome(app, false),
        "quit" if cancel(app, None, Notice::Hidden) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(POLL * 2).await;
                app.exit(0);
            });
        }
        _ => {}
    }
}

fn request_settings(app: &AppHandle) {
    if cancel(app, None, Notice::Hidden) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move { let _ = open_settings(&app).await; });
    }
}

async fn open_settings(app: &AppHandle) -> tauri::Result<()> {
    let host = app.state::<Host>();
    let _ordered = host.tray.lock().await;
    let window = if let Some(window) = app.get_webview_window(settings::WINDOW) {
        window
    } else {
        let (width, height) = app.primary_monitor().ok().flatten().map_or((1440.0, 870.0), |monitor| {
            let work = monitor.work_area().size;
            let scale = monitor.scale_factor();
            ((f64::from(work.width) / scale - 24.0).clamp(400.0, 1440.0),
             (f64::from(work.height) / scale - 24.0).clamp(430.0, 870.0))
        });
        WebviewWindowBuilder::new(app, settings::WINDOW, WebviewUrl::App("settings.html".into()))
            .theme(app.state::<Settings>().window_theme())
            .title("Synumi Dashboard")
            .inner_size(width, height)
            .min_inner_size(width.min(700.0), height.min(520.0))
            .visible(false)
            .focused(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .center()
            .on_navigation(|url| app_page(url) && url.path() == "/settings.html")
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .build()?
    };
    if window.is_minimized()? {
        window.unminimize()?;
    }
    window.show()?;
    window.set_focus()
}

fn end_dashboard_session(app: &AppHandle) {
    app.state::<Host>().recorder.close(settings::WINDOW);
    app.state::<Settings>().cancel_login();
    if let Ok(workflows) = &app.state::<Host>().workflows {
        workflows.close_trials();
    }
}

#[tauri::command]
async fn settings_window(window: WebviewWindow, action: String) -> Result<bool, &'static str> {
    if window.label() != settings::WINDOW {
        return Err("Dashboard window required.");
    }
    let failed = |_| "Could not update the Dashboard window.";
    match action.as_str() {
        "state" => return window.is_maximized().map_err(failed),
        "drag" => window.start_dragging(),
        "minimize" => window.minimize(),
        "maximize" if window.is_maximized().map_err(failed)? => window.unmaximize(),
        "maximize" => window.maximize(),
        "close" => {
            end_dashboard_session(window.app_handle());
            window.destroy()
        }
        _ => return Err("Invalid window action."),
    }
    .map_err(failed)?;
    Ok(true)
}

#[tauri::command]
async fn settings_action(window: WebviewWindow, app: AppHandle, action: String, value: Option<Value>) -> Result<Value, &'static str> {
    let host = app.state::<Host>();
    let value = value.unwrap_or(Value::Null);
    if action == "workflow_recording" {
        if window.label() != settings::WINDOW { return Err("Dashboard window required."); }
        let command = serde_json::from_value(value).map_err(|_| "workflowInvalidRequest")?;
        if matches!(command, recording::Command::Start) && !launcher::owns_foreground(&window) {
            return Err("recordingExpired");
        }
        let (info, _) = host.recorder.action(window.label(), command)?;
        return Ok(info);
    }
    if action == "workflow_screenshot_open" {
        if window.label() != settings::WINDOW {
            return Err("Dashboard window required.");
        }
        screenshot::open(&window, false).await?;
        return Ok(Value::Null);
    }
    if matches!(action.as_str(), "launcher_shortcut_get" | "launcher_shortcut_set") {
        if window.label() != settings::WINDOW {
            return Err("Dashboard window required.");
        }
        let workflows = host.workflows.as_ref().map_err(|error| *error)?;
        return if action == "launcher_shortcut_get" {
            Ok(workflows.launcher_state(&app.state::<Settings>()))
        } else {
            workflows.change_launcher_shortcut(&app, &value).await
        };
    }
    if action.starts_with("workflow_") {
        if window.label() != settings::WINDOW {
            return Err("Dashboard window required.");
        }
        return host.workflows.as_ref().map_err(|error| *error)?.invoke(
            &app, host.module_host.as_ref().map_err(|error| error.message_key()), &action, value,
        ).await;
    }
    app.state::<Settings>()
        .invoke(
            &app,
            host.module_host.as_ref().map_err(|error| error.message()),
            &action,
            value,
            &window,
        )
        .await
}

fn refresh(app: &AppHandle) {
    let app = app.clone();
    // Creating WebView2 on a worker avoids blocking a Windows event callback.
    tauri::async_runtime::spawn(async move {
        let host = app.state::<Host>();
        let mut layout = host.window_layout.lock().await;
        let show = host.review.lock().unwrap().visible();
        if !show {
            if let Some(window) = app.get_webview_window(REVIEW_WINDOW) {
                let _ = window.destroy();
            }
            return;
        }
        let window = match app
            .get_webview_window(REVIEW_WINDOW)
            .map(Ok)
            .unwrap_or_else(|| popup(&app))
        {
            Ok(window) => window,
            Err(_) => {
                let mut review = host.review.lock().unwrap();
                review.cancel(None);
                review.notice = Notice::Hidden;
                return;
            }
        };
        let (show, original, bounds, welcome, draft_problem, focus_id, clipboard, compact_clipboard) = {
            let review = host.review.lock().unwrap();
            let job = review.gate.job();
            let draft = job.and_then(|job| job.snapshot.as_ref());
            let snapshot = draft.and_then(Draft::input);
            let (original, bounds, draft_problem) = match review.notice {
                Notice::DraftProblem { id, original, bounds, .. } => (Some(original), bounds, Some(id)),
                _ => (draft.map(Draft::origin), snapshot.and_then(|snapshot| snapshot.bounds), None),
            };
            let clipboard = matches!(draft, Some(Draft::Clipboard { .. }));
            (
                review.visible(),
                original,
                bounds,
                match review.notice {
                    Notice::Welcome { first_launch } if review.gate.job().is_none() => Some(first_launch),
                    _ => None,
                },
                draft_problem,
                job.filter(|job| job.phase == Phase::Ready).map(|job| job.id),
                clipboard,
                clipboard && !job.is_some_and(|job| job.shows_text()),
            )
        };
        if !show || original.is_some_and(|target| !original_or_review_has_focus(&app, target)) {
            let _ = window.hide();
            return;
        }
        let visible = window.is_visible().unwrap_or(false);
        let next_layout = if welcome.is_some() {
            PopupLayout::Guide
        } else if clipboard {
            PopupLayout::Clipboard
        } else if draft_problem.is_some() {
            PopupLayout::DraftProblem
        } else {
            PopupLayout::Review
        };
        let needs_layout = !visible || *layout != next_layout;
        if needs_layout {
            if next_layout == PopupLayout::Guide {
                place_guide(&window);
            } else {
                if *layout == PopupLayout::Guide {
                    let _ = window.set_zoom(1.0);
                }
                let height = if draft_problem.is_some() { PROBLEM_HEIGHT } else { REVIEW_HEIGHT };
                let placement = if draft_problem.is_some() && bounds.is_some() {
                    PopupPlacement::AboveInput
                } else {
                    PopupPlacement::NearInput
                };
                let anchor = bounds.or_else(|| {
                    if draft_problem.is_some() {
                        original.and_then(desktop::source_window_anchor)
                    } else {
                        None
                    }
                });
                if !place(&window, anchor, height, placement) && draft_problem.is_some() {
                    let _ = window.hide();
                    return;
                }
            }
            *layout = next_layout;
        } else if compact_clipboard {
            let _ = place(&window, None, REVIEW_HEIGHT, PopupPlacement::KeepPosition);
        }
        let _ = app.emit_to(REVIEW_WINDOW, "review-changed", ());
        if let Some(first_launch) = welcome {
            if visible || window.show().is_ok() {
                if first_launch {
                    app.state::<Settings>().mark_welcome_shown();
                }
                let _ = window.set_focus();
            }
        } else if let (Some(id), Some(original)) = (focus_id, original) {
            let app = app.clone();
            let review_window = window.clone();
            let _ = window.run_on_main_thread(move || {
                let active = app.state::<Host>().review.lock().unwrap().gate.job().is_some_and(|job| {
                    job.id == id && job.phase == Phase::Ready && !job.expired(Instant::now())
                });
                // The foreground window may have changed while this task was queued.
                if active && desktop::foreground() == original
                    && original_or_review_has_focus(&app, original) && review_window.show().is_ok() {
                    let _ = review_window.set_focus();
                }
            });
        } else if let (false, Some(id), Some(original)) = (visible, draft_problem, original) {
            let app = app.clone();
            let review_window = window.clone();
            let _ = window.run_on_main_thread(move || {
                let active = matches!(
                    app.state::<Host>().review.lock().unwrap().notice,
                    Notice::DraftProblem { id: current, .. } if current == id
                );
                if active && original_or_review_has_focus(&app, original) {
                    desktop::show_unfocused(&review_window);
                }
            });
        } else if !visible {
            desktop::show_unfocused(&window);
        }
    });
}

fn present_notice(app: &AppHandle, notice: Notice) {
    refresh(app);
    let Notice::DraftProblem { id, original, .. } = notice else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let deadline = Instant::now() + PROBLEM_LIFETIME;
        while Instant::now() < deadline && original_or_review_has_focus(&app, original) {
            tokio::time::sleep(POLL).await;
        }
        let dismissed = app.state::<Host>().review.lock().unwrap().dismiss_draft_problem(id);
        if dismissed {
            refresh(&app);
        }
    });
}

fn cancel(app: &AppHandle, id: Option<u64>, notice: Notice) -> bool {
    let cancelled = {
        let host = app.state::<Host>();
        let mut review = host.review.lock().unwrap();
        let changed = if id.is_none() && review.gate.job().is_none() {
            true
        } else {
            review.cancel(id)
        };
        if changed {
            review.notice = notice;
        }
        changed
    };
    if cancelled {
        present_notice(app, notice);
    }
    cancelled
}

fn live(app: &AppHandle, id: u64, target: isize) -> bool {
    let host = app.state::<Host>();
    let expired = {
        let review = host.review.lock().unwrap();
        let Some(job) = review
            .gate
            .job()
            .filter(|job| job.id == id && job.phase != Phase::Applying)
        else {
            return false;
        };
        job.expired(Instant::now())
    };
    if expired || !original_or_review_has_focus(app, target) {
        cancel(app, Some(id), Notice::Hidden);
        return false;
    }
    true
}

async fn while_live<T>(
    app: &AppHandle,
    id: u64,
    target: isize,
    operation: impl Future<Output = T>,
) -> Option<T> {
    tokio::pin!(operation);
    while live(app, id, target) {
        tokio::select! {
            response = &mut operation => return live(app, id, target).then_some(response),
            () = tokio::time::sleep(POLL) => {},
        }
    }
    None
}

async fn run_shortcut(
    app: &AppHandle,
    id: u64,
    original: isize,
    clipboard_source: ReadSource,
    item: &SavedWorkflow,
    record: &mut FormalRun<'_>,
) -> Result<(), Failure> {
    let host = app.state::<Host>();
    let module_host = host.module_host.as_ref().map_err(|error| *error)?;
    let text_input = &module_host.input;
    let source = item.workflow.input().map(|(source, _)| source);
    let draft = if source == Some(WorkflowInput::File) {
        Draft::Clipboard {
            text: item.source.clone().unwrap_or_default(),
            origin: original,
        }
    } else {
        let captured = if source == Some(WorkflowInput::Clipboard) {
            Err(Failure::Capture)
        } else {
            let Some(captured) = while_live(app, id, original, text_input.capture(original)).await else {
                return Ok(());
            };
            captured
        };
        let clipboard = while_live(app, id, original, input::read_clipboard(clipboard_source));
        let Some(draft) = draft_after_capture(captured, original, clipboard).await? else {
            cancel(app, Some(id), Notice::Hidden);
            return Ok(());
        };
        draft
    };
    let input = match item.workflow.input() {
        Some((WorkflowInput::File, allowed)) => item.source.as_deref()
            .ok_or("workflowFileSourceRequired")
            .and_then(|path| workflow::file_input(&record.workspace, std::path::Path::new(path), allowed)),
        _ => Ok(Data::text(draft.text().to_owned())),
    };
    run_workflow_input(app, id, original, item, record, draft, input).await
}

fn workflow_text(item: &SavedWorkflow, record: &mut FormalRun<'_>, result: Run) -> Result<String, Failure> {
    let text = result.data.and_then(|data| data.text).ok_or_else(|| {
        let failed = result.report.nodes.iter().find(|step| step.status == "failed");
        let error = failed.and_then(|step| step.error).or(result.report.error)
            .unwrap_or("workflowOutputTextRequired");
        Failure::workflow_step(error, failed.and_then(|step| step.detail.as_deref()), item.is_builtin())
    });
    record.mark(result.report);
    text
}

async fn run_workflow_input(
    app: &AppHandle,
    id: u64,
    original: isize,
    item: &SavedWorkflow,
    record: &mut FormalRun<'_>,
    draft: Draft,
    input: Result<Data, &'static str>,
) -> Result<(), Failure> {
    let host = app.state::<Host>();
    let module_host = host.module_host.as_ref().map_err(|error| *error)?;
    let text_input = &module_host.input;
    if !live(app, id, original)
        || !host.review.lock().unwrap().capture(id, draft.clone(), Instant::now())
    {
        return Ok(());
    }
    refresh(app);
    let processing = async {
        match input {
            Ok(input) => module_host.run_workflow(
                &item.workflow, input, &record.workspace, &record.directory.join("trace"),
                item.profile.as_deref(), item.max_output_tokens, &item.node_efforts, true,
            ).await,
            Err(error) => Run::input_error(&item.workflow, error),
        }
    };
    let Some(result) = while_live(app, id, original, processing).await else { return Ok(()); };
    let proposal = workflow_text(item, record, result)?;
    if let Some(snapshot) = draft.input() {
        let Some(verified) =
            while_live(app, id, original, text_input.verify(snapshot, companion(app))).await
        else {
            return Ok(());
        };
        verified?;
    }
    let action = item.workflow.output();
    if action == Some(WorkflowOutput::Copy) {
        let result = copy_workflow_result(app, id, original, proposal).await;
        record.delivered(match result { Ok(true) => "executed", Ok(false) => "cancelled", Err(_) => "failed" });
        return result.map(|_| ());
    }
    if action == Some(WorkflowOutput::WriteBack) && !item.opens_form() && item.workflow.scripted_input().is_none()
        && draft.input().is_none_or(|snapshot| snapshot.copy_only)
    {
        return Err(Failure::Verify);
    }
    let confirm = matches!(action, Some(WorkflowOutput::WriteBack | WorkflowOutput::Review));
    let delivery = {
        let mut review = host.review.lock().unwrap();
        if !review.gate.suggest(id, proposal, Instant::now()) {
            drop(review);
            cancel(app, Some(id), Notice::Hidden);
            return Ok(());
        }
        confirm.then(|| review.track_delivery(id))
    };
    refresh(app);
    record.delivered(if confirm { "pending_confirmation" } else { "displayed" });
    if let Some(snapshot) = draft.input() {
        while let Some(verified) = while_live(app, id, original, async {
            tokio::time::sleep(Duration::from_secs(2)).await;
            text_input.verify(snapshot, companion(app)).await
        }).await {
            verified?;
        }
    } else {
        while_live(app, id, original, pending::<()>()).await;
    }
    if let Some(delivery) = delivery {
        // The review stops accepting decisions as soon as Apply is claimed. Native
        // verification and writeback can still be in flight when that happens.
        let status = match delivery.await {
            Ok(Ok(())) => "executed",
            Ok(Err(error)) => {
                record.failed(&item.workflow, error.message_key());
                "failed"
            }
            Err(_) => "cancelled",
        };
        record.delivered(status);
    }
    Ok(())
}

pub(crate) async fn capture_workflow_focus(
    app: &AppHandle, original: isize, selected_only: bool,
) -> Result<(InputRead, Option<Snapshot>), InputFault> {
    let Some(text_input) = workflow_text_input(app, original)? else {
        return Ok((InputRead::Unavailable(InputMiss::Unreadable), None));
    };
    match text_input.capture_range(original, selected_only).await {
        Ok(Some(snapshot)) => Ok((InputRead::Found(Data::text(snapshot.text.clone())), Some(snapshot))),
        Ok(None) => Ok((InputRead::Unavailable(InputMiss::Empty), None)),
        Err(Failure::Capture) => Ok((InputRead::Unavailable(InputMiss::Unreadable), None)),
        Err(_) => Err(InputFault::ReadFailed),
    }
}

fn workflow_text_input(app: &AppHandle, original: isize) -> Result<Option<&input::TextInput>, InputFault> {
    if original == 0 || app.get_webview_window(settings::WINDOW)
        .and_then(|window| desktop::review_focus(&window)) == Some(original)
    {
        return Ok(None);
    }
    #[cfg(target_os = "macos")]
    if !crate::platform_input::system::accessibility_trusted() {
        return Err(InputFault::PermissionDenied);
    }
    let module = app.state::<Host>().inner().module_host.as_ref().map_err(|_| InputFault::ReadFailed)?;
    Ok(Some(&module.input))
}

pub(crate) fn copy_workflow_sample(app: &AppHandle, text: &str) -> bool {
    let host = app.state::<Host>();
    output::copy_workflow(text, host.clipboard_listener.as_ref())
}

async fn copy_workflow_result(app: &AppHandle, id: u64, origin: isize, proposal: String) -> Result<bool, Failure> {
    let (reply, result) = tokio::sync::oneshot::channel();
    let app_handle = app.clone();
    app.run_on_main_thread(move || {
        let copied = if live(&app_handle, id, origin) {
            let host = app_handle.state::<Host>();
            if output::copy_workflow(&proposal, host.clipboard_listener.as_ref()) {
                cancel(&app_handle, Some(id), Notice::Hidden);
                Ok(true)
            } else {
                Err(Failure::Copy)
            }
        } else {
            Ok(false)
        };
        let _ = reply.send(copied);
    }).map_err(|_| Failure::Copy)?;
    result.await.map_err(|_| Failure::Copy)?
}

fn shortcut(app: &AppHandle, workflow: Arc<SavedWorkflow>) {
    if let Some(window) = app.get_webview_window(settings::WINDOW)
        .filter(|window| window.is_focused().unwrap_or(false))
    {
        // Windows delivers the registered chord to the host before WebView2 can see it.
        let label = json!(workflow.shortcut);
        let _ = window.eval(format!("window.dispatchEvent(new CustomEvent('synumi-registered-shortcut', {{ detail: {label} }}))"));
        return;
    }
    if app.get_webview_window(TRAY_WINDOW).is_some_and(|window| window.is_focused().unwrap_or(false))
        || launcher::has_focus(app) || form::has_focus(app) || screenshot::has_focus(app)
    {
        return;
    }
    let guide_focused = app.get_webview_window(REVIEW_WINDOW)
        .is_some_and(|window| window.is_focused().unwrap_or(false));
    let epoch = desktop::focus_epoch();
    let original = desktop::foreground();
    if original == 0 {
        return;
    }
    let state = app.state::<Host>();
    if guide_focused && matches!(state.review.lock().unwrap().notice, Notice::Welcome { .. }) {
        return;
    }
    form::close_active(app);
    let attempt = state.input_attempt.fetch_add(1, Ordering::AcqRel) + 1;
    if workflow.opens_form() {
        if state.review.lock().unwrap().gate.job().is_none() {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = form::open(&app, attempt, original, epoch, workflow, None).await;
            });
        }
        return;
    }
    let clipboard_source = ReadSource::at_shortcut();
    if workflow.workflow.scripted_input().is_some() || workflow.workflow.interactive_input().is_some() {
        if state.review.lock().unwrap().gate.job().is_none() {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                matched_shortcut(&app, &workflow, attempt, epoch, original, clipboard_source).await;
            });
        }
        return;
    }
    let Some(id) = start_review(app, &workflow, epoch) else { return };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<Host>();
        let Some(mut record) = state.workflows.as_ref().ok().and_then(|store| store.start(&workflow).ok()) else {
            cancel(&app, Some(id), Notice::Problem(Failure::Setup));
            return;
        };
        if let Err(error) = run_shortcut(&app, id, original, clipboard_source, &workflow, &mut record).await {
            finish_shortcut_error(&app, id, original, error, &workflow, &mut record);
        }
    });
}

fn start_review(app: &AppHandle, workflow: &SavedWorkflow, epoch: u64) -> Option<u64> {
    let (id, had_notice) = {
        let host = app.state::<Host>();
        let mut review = host.review.lock().unwrap();
        let id = review.gate.start()?;
        review.display_only = !matches!(workflow.workflow.output(), Some(WorkflowOutput::WriteBack | WorkflowOutput::Review));
        host.origin_epoch.store(epoch, Ordering::Release);
        let had_notice = !matches!(review.notice, Notice::Hidden);
        review.notice = Notice::Hidden;
        (id, had_notice)
    };
    if had_notice {
        refresh(app);
    }
    Some(id)
}

async fn matched_shortcut(
    app: &AppHandle,
    item: &SavedWorkflow,
    attempt: u64,
    epoch: u64,
    original: isize,
    clipboard: ReadSource,
) {
    let host = app.state::<Host>();
    let Ok(store) = &host.workflows else { return };
    let current = || host.input_attempt.load(Ordering::Acquire) == attempt
        && desktop::focus_epoch() == epoch && desktop::foreground() == original && store.is_current(item);
    if !current() {
        return;
    }
    let Ok(workspace) = store.capture_workspace() else {
        store.input_diagnostic(item, attempt, InputDiagnostic::Error { code: InputFault::ReadFailed });
        let _ = app.emit_to(settings::WINDOW, "workflow-input-diagnostic", &item.id);
        return;
    };
    let (outcome, draft) = {
        let reader = acquisition::Reader::new(app, original, clipboard, workspace.clone(), None);
        let collect = reader.candidate(item);
        tokio::pin!(collect);
        loop {
            tokio::select! {
                result = &mut collect => break result,
                _ = tokio::time::sleep(POLL) => if !current() { return },
            }
        }
    };
    if !current() {
        return;
    }
    let (InputOutcome::Ready { data, .. }, Some(draft)) = (&outcome, draft) else {
        store.input_diagnostic(item, attempt, outcome.diagnostic());
        let _ = app.emit_to(settings::WINDOW, "workflow-input-diagnostic", &item.id);
        return;
    };
    let Some(id) = start_review(app, item, epoch) else { return };
    if !current() {
        cancel(app, Some(id), Notice::Hidden);
        return;
    }
    let Ok(mut record) = store.start_with_workspace(item, Some(workspace.path())) else {
        store.input_diagnostic(item, attempt, InputDiagnostic::Error { code: InputFault::ReadFailed });
        let _ = app.emit_to(settings::WINDOW, "workflow-input-diagnostic", &item.id);
        cancel(app, Some(id), Notice::Hidden);
        return;
    };
    store.input_diagnostic(item, attempt, InputDiagnostic::Ready);
    let _ = app.emit_to(settings::WINDOW, "workflow-input-diagnostic", &item.id);
    if let Err(error) = run_workflow_input(app, id, original, item, &mut record, draft, Ok(data.clone())).await {
        finish_shortcut_error(app, id, original, error, item, &mut record);
    }
}

fn finish_shortcut_error(
    app: &AppHandle, id: u64, original: isize, error: Failure,
    workflow: &SavedWorkflow, record: &mut FormalRun<'_>,
) {
    record.failed(&workflow.workflow, error.message_key());
    let notice = {
        let host = app.state::<Host>();
        let review = host.review.lock().unwrap();
        let draft = review.gate.job().filter(|job| job.id == id)
            .and_then(|job| job.snapshot.as_ref());
        match draft {
            Some(Draft::Clipboard { origin: original, .. }) => Notice::DraftProblem {
                id, error, original: *original, bounds: None,
            },
            _ => Notice::for_failure(id, error, original, draft.and_then(Draft::input)),
        }
    };
    cancel(app, Some(id), notice);
}

fn welcome(app: &AppHandle, first_launch: bool) {
    let Some(host) = app.try_state::<Host>() else {
        return;
    };
    let mut review = host.review.lock().unwrap();
    if review.gate.job().is_none() {
        review.notice = match &host.module_host {
            Ok(_) => Notice::Welcome { first_launch },
            Err(error) => Notice::Problem(*error),
        };
    }
    drop(review);
    refresh(app);
}

fn authorize(window: &WebviewWindow) -> Result<(), &'static str> {
    if window.label() == REVIEW_WINDOW {
        Ok(())
    } else {
        Err("Review window required")
    }
}

#[tauri::command]
fn review_state(window: WebviewWindow, app: AppHandle) -> Result<Value, &'static str> {
    authorize(&window)?;
    let settings = app.state::<Settings>();
    let host = app.state::<Host>();
    let shortcut = settings.launcher_shortcut();
    let (mut view, bounds) = {
        let review = host.review.lock().unwrap();
        let bounds = review.gate.job()
            .filter(|job| review.dragged_id != Some(job.id))
            .and_then(|job| job.snapshot.as_ref())
            .and_then(Draft::input)
            .and_then(|snapshot| snapshot.bounds);
        (review.view(&shortcut), bounds)
    };
    if view["phase"] == "ready" || view["preview"].is_string() {
        let max_height = popup_monitor(&window, bounds)
            .map_or(REVIEW_HEIGHT as u32, |(monitor, _)| max_review_height(&monitor));
        view["max_height"] = json!(max_height);
    }
    view["ui_language"] = json!(settings.ui_language());
    #[cfg(target_os = "macos")]
    {
        view["native_clipboard"] = json!(true);
        view["platform"] = json!("macos");
    }
    Ok(view)
}

#[tauri::command]
async fn review_resize(
    window: WebviewWindow,
    app: AppHandle,
    id: u64,
    height: u32,
) -> Result<bool, &'static str> {
    authorize(&window)?;
    if height < MIN_REVIEW_HEIGHT {
        return Ok(false);
    }
    let host = app.state::<Host>();
    let _ordered = host.window_layout.lock().await;
    let (bounds, placement) = {
        let review = host.review.lock().unwrap();
        let Some(job) = review.gate.job().filter(|job| {
            job.id == id && job.shows_text()
                && !job.expired(Instant::now())
        }) else {
            return Ok(false);
        };
        let placement = if review.dragged_id == Some(id) { PopupPlacement::KeepPosition } else { PopupPlacement::NearInput };
        (job.snapshot.as_ref().and_then(Draft::input).and_then(|snapshot| snapshot.bounds), placement)
    };
    Ok(place(&window, bounds, f64::from(height), placement))
}

#[tauri::command]
fn review_edit(
    window: WebviewWindow,
    app: AppHandle,
    id: u64,
    text: String,
) -> Result<bool, &'static str> {
    authorize(&window)?;
    let host = app.state::<Host>();
    let mut review = host.review.lock().unwrap();
    Ok(!review.display_only && review.gate.edit(id, text, Instant::now()))
}

#[tauri::command]
fn review_dismiss(window: WebviewWindow, app: AppHandle) -> Result<bool, &'static str> {
    authorize(&window)?;
    Ok(cancel(&app, None, Notice::Hidden))
}

#[tauri::command]
async fn popup_drag(window: WebviewWindow, app: AppHandle, id: Option<u64>) -> Result<bool, &'static str> {
    authorize(&window)?;
    let host = app.state::<Host>();
    let _ordered = host.window_layout.lock().await;
    let previous = {
        let mut review = host.review.lock().unwrap();
        match id {
            Some(id) if review.gate.job().is_some_and(|job| {
                job.id == id && matches!(job.phase, Phase::Refining | Phase::Ready) && !job.expired(Instant::now())
            }) => {},
            None if review.gate.job().is_none() && matches!(review.notice, Notice::Welcome { .. }) => {},
            _ => return Ok(false),
        }
        std::mem::replace(&mut review.dragged_id, id)
    };
    if window.start_dragging().is_err() {
        host.review.lock().unwrap().dragged_id = previous;
        return Err("Could not move the popup.");
    }
    Ok(true)
}

#[tauri::command]
async fn review_decision(
    window: WebviewWindow,
    app: AppHandle,
    id: u64,
    action: String,
    text: Option<String>,
) -> Result<bool, &'static str> {
    authorize(&window)?;
    if action != "cancel" && app.state::<Host>().review.lock().unwrap().display_only {
        return Ok(false);
    }
    match action.as_str() {
        #[cfg(target_os = "macos")]
        "copy" => return copy_review(&app, id, text).await,
        "keep" => {
            let host = app.state::<Host>();
            let mut review = host.review.lock().unwrap();
            if review.gate.job().is_some_and(|job| {
                job.id == id && job.phase == Phase::Ready && !job.expired(Instant::now())
                    && job.snapshot.as_ref().is_some_and(|draft| draft.input().is_none_or(|input| input.copy_only))
            }) {
                clipboard::ignore_copied_suggestion();
                review.resolve_delivery(id, Ok(()));
            }
            drop(review);
            return Ok(cancel(&app, Some(id), Notice::Hidden));
        }
        "cancel" => return Ok(cancel(&app, Some(id), Notice::Hidden)),
        "apply" => {}
        _ => return Ok(false),
    }
    let host = app.state::<Host>();
    let target = host
        .review
        .lock()
        .unwrap()
        .gate
        .job()
        .filter(|job| job.id == id)
        .and_then(|job| job.snapshot.as_ref())
        .and_then(Draft::input)
        .filter(|snapshot| !snapshot.copy_only)
        .map(|snapshot| snapshot.origin);
    let Some(target) = target else { return Ok(false); };
    if !original_or_review_has_focus(&app, target) {
        cancel(&app, Some(id), Notice::Hidden);
        return Ok(false);
    }
    let Ok(module_host) = &host.module_host else {
        return Ok(false);
    };
    let claim = host
        .review
        .lock()
        .unwrap()
        .gate
        .claim(id, text, Instant::now());
    let Some((Draft::Input(snapshot), replacement)) = claim else {
        return Ok(false);
    };
    refresh(&app);
    let result = async {
        module_host.input.verify(&snapshot, companion(&app)).await?;
        output::write_back(&module_host.input, &snapshot, &replacement, companion(&app)).await
    }
    .await;
    let notice = match &result {
        Ok(()) => Notice::Hidden,
        Err(error) => Notice::for_failure(id, *error, snapshot.origin, Some(&snapshot)),
    };
    let completed = {
        let mut review = host.review.lock().unwrap();
        let completed = review.gate.complete(id);
        if completed {
            review.resolve_delivery(id, result);
            review.notice = notice;
        }
        completed
    };
    if completed {
        present_notice(&app, notice);
    }
    Ok(result.is_ok())
}

#[cfg(target_os = "macos")]
async fn copy_review(app: &AppHandle, id: u64, text: Option<String>) -> Result<bool, &'static str> {
    let (reply, response) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let host = handle.state::<Host>();
        let target = host.review.lock().unwrap().gate.job()
            .filter(|job| job.id == id)
            .and_then(|job| job.snapshot.as_ref()).map(Draft::origin);
        let copied = target.is_some_and(|original| {
            if !original_or_review_has_focus(&handle, original) { return false; }
            let mut review = host.review.lock().unwrap();
            let Some(job) = review.gate.job().filter(|job| {
                job.id == id && job.phase == Phase::Ready && !job.expired(Instant::now())
                    && job.snapshot.as_ref().is_some_and(|draft| draft.input().is_none_or(|input| input.copy_only))
            }) else { return false; };
            let Some(text) = text.as_deref().or(job.proposal.as_deref()).filter(|text| crate::review::valid_draft(text))
            else { return false; };
            if !output::copy_suggestion(text) { return false; }
            review.resolve_delivery(id, Ok(()));
            review.cancel(Some(id))
        });
        if copied { refresh(&handle); }
        let _ = reply.send(copied);
    }).map_err(|_| "Could not copy the suggestion.")?;
    response.await.map_err(|_| "Could not copy the suggestion.")
}

pub fn run() {
    let application = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, arguments, _| {
            if arguments.iter().any(|argument| matches!(argument.as_str(), "--dashboard" | "--settings")) {
                request_settings(app);
            } else if arguments.iter().skip(1).any(|argument| argument == DEBUG_GUIDE_FLAG) {
                welcome(app, false);
            }
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|app, binding, event| {
            if event.state() != ShortcutState::Pressed { return; }
            let host = app.state::<Host>();
            let Ok(workflows) = &host.workflows else { return; };
            if workflows.is_launcher_shortcut(binding.id()) {
                launcher::shortcut(app, workflows);
            } else if let Some(workflow) = workflows.for_shortcut(binding.id()) {
                shortcut(app, workflow);
            }
        }).build())
        .invoke_handler(tauri::generate_handler![review_state, review_edit, review_resize, review_decision,
            review_dismiss, popup_drag, tray_action, settings_action, settings_window,
            launcher::launcher_state, launcher::launcher_action, form::input_form_state, form::input_form_action,
            screenshot::screenshot_state, screenshot::screenshot_action])
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Finished && app_page(payload.url()) {
                // A theme can change while a new window is loading.
                let window = webview.window();
                let _ = webview.run_on_main_thread(move || {
                    let _ = window.set_theme(window.state::<Settings>().window_theme());
                });
            }
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                crate::platform_input::system::track_activations();
            }
            let (settings, directory, legacy) = settings::initialize(app.handle())?;
            let (legacy_shortcut, refinement) = settings.default_workflow_seed();
            app.manage(Host {
                review: Mutex::new(Review::new()),
                origin_epoch: AtomicU64::new(0),
                input_attempt: AtomicU64::new(0),
                launcher: Default::default(),
                form: Default::default(),
                recorder: Default::default(),
                screenshots: Default::default(),
                window_layout: tokio::sync::Mutex::new(PopupLayout::Review),
                tray: tokio::sync::Mutex::new(()),
                workflows: Workflows::load(&directory, legacy_shortcut, refinement),
                module_host: ModuleHost::new(directory, legacy),
                clipboard_listener: clipboard::Listener::start(),
                #[cfg(windows)]
                focus_listener: desktop::FocusListener::start(),
            });
            app.manage(settings);
            let icon = tauri::image::Image::from_bytes(include_bytes!("../../renderer/synumi.png"))?;
            let tray = TrayIconBuilder::with_id("companion").icon(icon).tooltip("Synumi");
            #[cfg(windows)]
            tray
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { position, button: MouseButton::Right, button_state: MouseButtonState::Up, .. } = event {
                        let app = tray.app_handle().clone();
                        tauri::async_runtime::spawn(async move { let _ = open_tray(&app, position).await; });
                    }
                }).build(app)?;
            #[cfg(target_os = "macos")]
            {
                let menu = desktop::TrayMenu::new(app.handle(), &app.state::<Settings>().ui_language())?;
                tray.menu(&menu.menu).on_menu_event(|app, event| {
                    if let Some(action) = event.id().as_ref().strip_prefix("synumi-tray-") {
                        menu_action(app, action);
                    }
                }).build(app)?;
                app.manage(menu);
            }
            let startup = std::env::args_os().any(|argument| argument == "--startup");
            let settings = app.state::<Settings>();
            let launcher_registered = app.state::<Host>().workflows.as_ref().is_ok_and(|workflows| workflows.register(app.handle()));
            if !launcher_registered && !startup {
                cancel(app.handle(), None, Notice::LauncherShortcutUnavailable);
            }
            if std::env::args_os().skip(1).any(|argument| argument == "--dashboard" || argument == "--settings") {
                request_settings(app.handle());
            } else if std::env::args_os().skip(1).any(|argument| argument == DEBUG_GUIDE_FLAG) {
                welcome(app.handle(), false);
            } else if !startup
                && launcher_registered
                && app.state::<Host>().module_host.is_ok()
                && settings.needs_welcome()
            {
                welcome(app.handle(), true);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == settings::WINDOW && matches!(event, WindowEvent::Destroyed) {
                window.state::<Host>().recorder.close(settings::WINDOW);
            }
            if window.label() == REVIEW_WINDOW && matches!(event, WindowEvent::Focused(false)) {
                let app = window.app_handle();
                let host = app.state::<Host>();
                if host.review.lock().unwrap().dismiss_clipboard() {
                    refresh(app);
                }
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == settings::WINDOW {
                    if let Some(webview) = window.get_webview_window(settings::WINDOW) {
                        if webview.eval("if (typeof requestDashboardClose === 'function') requestDashboardClose(); else window.__TAURI__.core.invoke('settings_window', { action: 'close' });").is_ok() {
                            api.prevent_close();
                            return;
                        }
                    }
                    end_dashboard_session(window.app_handle());
                }
                if window.label() != REVIEW_WINDOW {
                    return;
                }
                api.prevent_close();
                cancel(window.app_handle(), None, Notice::Hidden);
            }
        })
        .build(tauri::generate_context!());
    match application {
        Ok(app) => app.run(|app, event| {
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
            } else if matches!(event, RunEvent::Exit) {
                if let Some(listener) = &app.state::<Host>().clipboard_listener {
                    listener.stop();
                }
                #[cfg(windows)]
                if let Some(listener) = &app.state::<Host>().focus_listener {
                    listener.stop();
                }
            }
        }),
        Err(_) => eprintln!("Could not initialize Synumi."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::clipboard::ReadError;

    #[test]
    fn review_accepts_both_platforms_homepage_urls() {
        for url in [
            "tauri://localhost",
            "tauri://localhost/",
            "http://tauri.localhost/",
            "tauri://localhost/index.html",
        ] {
            assert!(review_page(&url.parse().unwrap()), "{url}");
        }
        for url in [
            "tauri://localhost/settings.html",
            "tauri://other-host",
            "https://example.test/",
        ] {
            assert!(!review_page(&url.parse().unwrap()), "{url}");
        }
    }

    #[tokio::test]
    async fn a_shortcut_clipboard_draft_starts_refining_and_can_only_offer_copy() {
        let draft = draft_after_capture(Err(Failure::Capture), 1, async {
            Some(Ok("Clipboard draft".into()))
        }).await.unwrap().unwrap();
        assert_eq!(draft.origin(), 1);
        assert!(draft.input().is_none());

        let mut review = Review::new();
        let id = review.gate.start().unwrap();
        let now = Instant::now();
        assert!(review.capture(id, draft, now));
        assert_eq!(review.view("Ctrl+Alt+R")["phase"], "refining");
        assert_eq!(review.view("Ctrl+Alt+R")["original"], "Clipboard draft");
        assert!(review.gate.claim(id, None, now).is_none());
        assert!(review.gate.preview(id, "Suggested".into(), now));
        assert_eq!(review.view("Ctrl+Alt+R")["preview"], "Suggested");
        assert!(review.gate.suggest(id, "Suggested wording".into(), now));
        let ready = review.view("Ctrl+Alt+R");
        assert_eq!(ready["phase"], "ready");
        assert_eq!(ready["copy_only"], true);
        assert!(review.gate.job().unwrap().snapshot.as_ref().and_then(Draft::input).is_none());
        assert!(review.dismiss_clipboard());
        assert_eq!(review.view("Ctrl+Alt+R")["phase"], "paused");
        assert!(review.gate.start().is_some());
        assert!(!review.dismiss_clipboard());
    }

    #[test]
    fn claiming_apply_keeps_delivery_pending_until_writeback_finishes() {
        let mut review = Review::new();
        let id = review.gate.start().unwrap();
        let now = Instant::now();
        let draft = Draft::Clipboard { text: "Synthetic original".into(), origin: 1 };
        assert!(review.capture(id, draft, now));
        assert!(review.gate.suggest(id, "Synthetic suggestion".into(), now));
        let mut delivery = review.track_delivery(id);

        assert!(review.gate.claim(id, None, now).is_some());
        assert!(!review.cancel(Some(id)));
        assert!(matches!(delivery.try_recv(), Err(oneshot::error::TryRecvError::Empty)));

        assert!(review.gate.complete(id));
        review.resolve_delivery(id, Ok(()));
        assert!(matches!(delivery.try_recv(), Ok(Ok(()))));
    }

    #[test]
    fn dismissing_a_review_does_not_deliver_or_cancel_a_later_result() {
        let mut review = Review::new();
        let first = review.gate.start().unwrap();
        let mut cancelled = review.track_delivery(first);
        assert!(review.cancel(Some(first)));
        assert!(matches!(cancelled.try_recv(), Err(oneshot::error::TryRecvError::Closed)));

        let second = review.gate.start().unwrap();
        let mut delivery = review.track_delivery(second);
        assert!(!review.cancel(Some(first)));
        review.resolve_delivery(first, Ok(()));
        assert!(matches!(delivery.try_recv(), Err(oneshot::error::TryRecvError::Empty)));
        review.resolve_delivery(second, Err(Failure::Verify));
        assert!(matches!(delivery.try_recv(), Ok(Err(Failure::Verify))));
    }

    #[tokio::test]
    async fn unreadable_clipboard_retains_the_notice_but_a_cancelled_read_does_not() {
        let failure = draft_after_capture(Err(Failure::Capture), 1, async {
            Some(Err(ReadError::NoText))
        }).await;
        assert!(matches!(failure, Err(Failure::Capture)));
        assert!(draft_after_capture(Err(Failure::Capture), 1, async { None })
            .await.unwrap().is_none());
    }

    #[tokio::test]
    async fn empty_inputs_and_later_failures_do_not_read_the_fallback_clipboard() {
        async fn unexpected_read() -> Option<Result<String, ReadError>> {
            panic!("Unexpected clipboard fallback");
        }
        let verify = draft_after_capture(Err(Failure::Verify), 1, unexpected_read()).await;
        assert!(matches!(verify, Err(Failure::Verify)));
        assert!(draft_after_capture(Ok(None), 1, unexpected_read()).await.unwrap().is_none());
    }

    #[test]
    fn document_notices_show_only_the_input_number_and_localized_failure_key() {
        let mut review = Review::new();
        for (error, detail, number) in [
            ("workflowDocumentInvalid", "#2", json!(2)),
            ("workflowDocumentTooLarge", "private-text", Value::Null),
            ("workflowModelContextLimit", "private-text", Value::Null),
        ] {
            review.notice = Notice::Problem(Failure::workflow_step(error, Some(detail), false));
            let view = review.view("Ctrl+Alt+R");
            assert_eq!(view["message_key"], error);
            assert_eq!(view["document_number"], number);
            assert!(!view.to_string().contains("private-text"));
        }
    }

    #[test]
    fn only_a_failed_builtin_model_step_uses_the_refinement_notice() {
        let mut review = Review::new();
        for (error, detail, builtin, expected) in [
            ("workflowModelFailed", "private-text", true, "refinementFailed"),
            ("workflowModelFailed", "private-text", false, "workflowModelFailed"),
            ("workflowModelRequired", "private-text", false, "workflowModelRequired"),
            ("workflowProgramFailed", "private-text", true, "workflowProgramFailed"),
            ("workflowProgramFailed", "refinementFailed", false, "workflowProgramFailed"),
            ("workflowProgramFailed", "file_output_too_large", false, "file_output_too_large"),
            ("workflowDependenciesNotPrepared", "private-text", false, "workflowDependenciesNotPrepared"),
            ("unknown", "private-text", false, "workflowOperationFailed"),
        ] {
            review.notice = Notice::Problem(Failure::workflow_step(error, Some(detail), builtin));
            let view = review.view("Ctrl+Alt+R");
            assert_eq!(view["message_key"], expected);
            assert!(!view.to_string().contains("private-text"));
        }
    }

    #[tokio::test]
    async fn screenshot_program_reports_the_failing_step_without_a_model() {
        use workflow::{InputRead, Modality};
        let directory = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let store = Workflows::load(&directory, String::new(), Value::Null).unwrap();
        let mut item = (*store.launch_candidates()[0]).clone();
        item.id = uuid::Uuid::new_v4().to_string();
        item.workflow = serde_json::from_value(json!({
            "version":6, "name":"Screenshot",
            "nodes":[
                {"id":"source","name":"Screenshot","type":"input","mode":"interactive","modalities":["image"],
                 "fields":[{"modality":"image","label":"Capture","required":true,"methods":["screenshot"]}]},
                {"id":"split","name":"Split","type":"program","script":"scripts/split.js"},
                {"id":"output","name":"Result","type":"output","action":"show"}
            ],
            "routes":[{"from":"source","to":"split"},{"from":"split","to":"output"}],
            "wires":[{"from":"source","to":"split","field":"vision"},{"from":"split","to":"output","field":"text"}]
        })).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(9, 9).write_to(&mut png, image::ImageFormat::Png).unwrap();
        for (body, expected) in [
            ("throw Error('private-text')", Err("workflowProgramFailed")),
            ("return {}", Err("workflowOutputTextRequired")),
            ("return {text:'Done'}", Ok("Done".to_owned())),
        ] {
            item.workflow.scripts.insert("scripts/split.js".into(), format!(
                "function run(input) {{ synumi.readBase64(input.vision.path); {body} }}"
            ));
            let mut record = store.start(&item).unwrap();
            let InputRead::Found(data) = workflow::acquire_bytes(
                &record.workspace, png.get_ref().clone(), Modality::Image,
            ).unwrap() else { panic!("expected screenshot") };
            let InputOutcome::Ready { data, .. } =
                workflow::submit_form_input(&item.workflow, &record.workspace, data).await
            else { panic!("expected valid form input") };
            let result = workflow::execute(&item.workflow, data, &record.workspace, None, false).await;
            assert_eq!(result.report.error, expected.as_ref().err().copied());
            assert_eq!(workflow_text(&item, &mut record, result).map_err(Failure::message_key), expected);
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn capture_failure_shows_a_dismissible_notice_without_an_applicable_review() {
        let mut review = Review::new();
        let id = review.gate.start().unwrap();
        let snapshot = review.gate.job().unwrap().snapshot.as_ref().and_then(Draft::input);
        let notice = Notice::for_failure(id, Failure::Capture, 1, snapshot);
        assert!(review.gate.cancel(Some(id)));
        review.notice = notice;
        assert!(matches!(notice, Notice::DraftProblem { id: active, original: 1, bounds: None, .. } if active == id));
        assert!(review.visible());
        let view = review.view("Ctrl+Alt+R");
        assert_eq!(view["phase"], "setup-error");
        assert_eq!(view["message_key"], "captureFailed");
        assert!(review.gate.claim(id, None, Instant::now()).is_none());
        assert!(review.dismiss_draft_problem(id));
        assert!(!review.visible());
        assert!(review.gate.start().is_some());
    }

    #[test]
    fn a_draft_problem_timeout_only_dismisses_its_own_notice() {
        let mut review = Review {
            notice: Notice::DraftProblem {
                id: 2,
                error: Failure::Model,
                original: 1,
                bounds: Some((20.0, 200.0, 500.0)),
            },
            ..Review::new()
        };
        assert!(!review.dismiss_draft_problem(1));
        assert!(review.visible());
        assert!(review.dismiss_draft_problem(2));
        assert!(!review.visible());
    }
}
