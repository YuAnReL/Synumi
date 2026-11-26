use crate::{
    clipboard::{self, ReadError, ReadSource},
    review::{Gate, Phase},
    settings::{self, Settings},
    worker::{Failure, Snapshot, Workers},
};
use serde_json::{json, Value};
use std::{
    cell::Cell,
    future::{pending, Future},
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::{NewWindowResponse, PageLoadEvent},
    AppHandle, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, RunEvent, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_global_shortcut::ShortcutState;
use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::GetWindowRect};

const REVIEW_WINDOW: &str = "review";
const TRAY_WINDOW: &str = "tray-menu";
const REVIEW_WIDTH: f64 = 624.0;
const REVIEW_HEIGHT: f64 = 88.0;
const PROBLEM_HEIGHT: f64 = 64.0;
const GUIDE_WIDTH: f64 = 704.0;
const GUIDE_HEIGHT: f64 = 210.0;
const MIN_REVIEW_HEIGHT: u32 = 52;
const LIFETIME: Duration = Duration::from_secs(300);
const PROBLEM_LIFETIME: Duration = Duration::from_secs(4);
const POLL: Duration = Duration::from_millis(200);

#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> isize;
    fn ShowWindowAsync(hwnd: isize, command: i32) -> i32;
}

#[derive(Clone, Copy)]
enum Notice {
    Hidden,
    Welcome { first_launch: bool },
    Problem(Failure),
    ClipboardProblem(Failure),
    ShortcutUnavailable,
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
            Some(Snapshot { hwnd, bounds: Some(bounds), .. }) => (*hwnd, Some(*bounds)),
            None if matches!(error, Failure::Capture) => (original, None),
            _ => return Self::Hidden,
        };
        Self::DraftProblem { id, error, original, bounds }
    }
}

#[derive(Clone)]
enum Draft {
    Input(Snapshot),
    Clipboard { text: String, origin: Option<isize> },
}

impl Draft {
    fn text(&self) -> &str {
        match self {
            Self::Input(snapshot) => &snapshot.text,
            Self::Clipboard { text, .. } => text,
        }
    }

    fn input(&self) -> Option<&Snapshot> {
        match self {
            Self::Input(snapshot) => Some(snapshot),
            Self::Clipboard { .. } => None,
        }
    }

    fn origin(&self) -> Option<isize> {
        match self {
            Self::Input(snapshot) => Some(snapshot.hwnd),
            Self::Clipboard { origin, .. } => *origin,
        }
    }
}

struct Review {
    gate: Gate<Draft>,
    notice: Notice,
    dragged_id: Option<u64>,
}

impl Review {
    fn capture(&mut self, id: u64, draft: Draft, now: Instant) -> bool {
        let requires_confirmation = matches!(draft, Draft::Clipboard { origin: None, .. });
        self.gate.captured(id, draft, now + LIFETIME, requires_confirmation)
    }

    fn dismiss_clipboard(&mut self) -> bool {
        let id = self.gate.job().filter(|job| {
            matches!(job.snapshot, Some(Draft::Clipboard { .. }))
        }).map(|job| job.id);
        if let Some(id) = id {
            return self.gate.cancel(Some(id));
        }
        if matches!(self.notice, Notice::ClipboardProblem(_)) {
            self.notice = Notice::Hidden;
            return true;
        }
        false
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
                Phase::Confirming => "confirming",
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
                    "clipboard":clipboard, "copy_only":copy_only,
                    "unchanged":job.proposal.as_deref() == Some(original.as_str())});
            }
        }
        match self.notice {
            Notice::Hidden => json!({"phase":"paused"}),
            Notice::Welcome { .. } => json!({"phase":"welcome", "shortcut":shortcut}),
            Notice::Problem(error) | Notice::ClipboardProblem(error) | Notice::DraftProblem { error, .. } => {
                json!({"phase":"setup-error", "message":error.message(), "message_key":error.message_key()})
            }
            Notice::ShortcutUnavailable => {
                json!({"phase":"setup-error", "message_key":"shortcutUnavailable",
                    "message":"The refinement shortcut is already in use. Choose another shortcut in Settings."})
            }
        }
    }
}

struct Host {
    review: Mutex<Review>,
    window_layout: tokio::sync::Mutex<PopupLayout>,
    tray: tokio::sync::Mutex<()>,
    workers: Result<Workers, Failure>,
    clipboard_listener: Option<clipboard::Listener>,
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

fn window_handle(window: &WebviewWindow) -> Option<isize> {
    window.hwnd().ok().map(|handle| handle.0 as isize)
}

fn companion(app: &AppHandle) -> Option<isize> {
    window_handle(&app.get_webview_window(REVIEW_WINDOW)?)
}

fn original_or_review_has_focus(app: &AppHandle, original: isize) -> bool {
    let foreground = unsafe { GetForegroundWindow() };
    foreground == original
        || app
            .get_webview_window(REVIEW_WINDOW)
            .as_ref()
            .and_then(window_handle)
            == Some(foreground)
}

fn source_window_anchor(original: isize) -> Option<(f64, f64, f64)> {
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(original as _, &mut rect) } == 0
        || rect.right <= rect.left
        || rect.bottom <= rect.top
    {
        return None;
    }
    let right = f64::from(rect.right);
    let x = (f64::from(rect.left) + right) / 2.0;
    let y = f64::from(rect.top);
    Some((x, y, right - x))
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
        .on_navigation(|url| app_page(url) && matches!(url.path(), "/" | "/index.html"))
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

async fn open_tray(app: &AppHandle, position: PhysicalPosition<f64>) -> tauri::Result<()> {
    const WIDTH: f64 = 230.0;
    // tray-panel in style.css: frame 16, heading 35, actions 118.
    const HEIGHT: f64 = 169.0;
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
    if action == "clipboard" {
        tauri::async_runtime::spawn(open_clipboard_review(app, window));
        return Ok(json!(true));
    }
    if !matches!(action.as_str(), "settings" | "help" | "quit" | "dismiss") {
        return Err("Invalid tray action");
    }
    let _ = window.destroy();
    match action.as_str() {
        "settings" => request_settings(&app),
        "help" => welcome(&app, false),
        "quit" if cancel(&app, None, Notice::Hidden) => {
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(POLL * 2).await;
                app.exit(0);
            });
        }
        _ => {}
    }
    Ok(json!(true))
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
    if let Some(window) = app.get_webview_window(settings::WINDOW) {
        window.show()?;
        if window.is_minimized()? {
            window.unminimize()?;
        }
        return window.set_focus();
    }
    WebviewWindowBuilder::new(app, settings::WINDOW, WebviewUrl::App("settings.html".into()))
        .theme(app.state::<Settings>().window_theme())
        .title("Synumi Settings")
        .inner_size(590.0, 655.0)
        .min_inner_size(400.0, 430.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .center()
        .on_navigation(|url| app_page(url) && url.path() == "/settings.html")
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()?;
    Ok(())
}

#[tauri::command]
async fn settings_window(window: WebviewWindow, action: String) -> Result<bool, &'static str> {
    if window.label() != settings::WINDOW {
        return Err("Settings window required.");
    }
    let failed = |_| "Could not update the Settings window.";
    match action.as_str() {
        "state" => return window.is_maximized().map_err(failed),
        "drag" => window.start_dragging(),
        "minimize" => window.minimize(),
        "maximize" if window.is_maximized().map_err(failed)? => window.unmaximize(),
        "maximize" => window.maximize(),
        "close" => window.close(),
        _ => return Err("Invalid window action."),
    }
    .map_err(failed)?;
    Ok(true)
}

#[tauri::command]
async fn settings_action(window: WebviewWindow, app: AppHandle, action: String, value: Option<Value>) -> Result<Value, &'static str> {
    let host = app.state::<Host>();
    app.state::<Settings>().invoke(&app, host.workers.as_ref().map_err(|error| error.message()),
        &action, value.unwrap_or(Value::Null), &window).await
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
                review.gate.cancel(None);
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
                _ => (draft.and_then(Draft::origin), snapshot.and_then(|snapshot| snapshot.bounds), None),
            };
            let clipboard = matches!(draft, Some(Draft::Clipboard { .. }))
                || matches!(review.notice, Notice::ClipboardProblem(_));
            (
                review.visible(),
                original,
                bounds,
                match review.notice {
                    Notice::Welcome { first_launch } if review.gate.job().is_none() => Some(first_launch),
                    _ => None,
                },
                draft_problem,
                job.filter(|job| matches!(job.phase, Phase::Confirming | Phase::Ready)).map(|job| job.id),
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
                        original.and_then(source_window_anchor)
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
        if clipboard && original.is_none() {
            if needs_layout && window.show().is_ok() {
                let _ = window.set_focus();
            }
        } else if let Some(first_launch) = welcome {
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
                    job.id == id && matches!(job.phase, Phase::Confirming | Phase::Ready) && !job.expired(Instant::now())
                });
                // The foreground window may have changed while this task was queued.
                if active && unsafe { GetForegroundWindow() } == original && review_window.show().is_ok() {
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
                    if let Some(hwnd) = window_handle(&review_window) {
                        unsafe { ShowWindowAsync(hwnd, 4); }
                    }
                }
            });
        } else if !visible {
            if let Some(hwnd) = window_handle(&window) {
                // SW_SHOWNOACTIVATE presents the card without changing the source window.
                unsafe { ShowWindowAsync(hwnd, 4); }
            }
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
            review.gate.cancel(id)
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

fn live(app: &AppHandle, id: u64, target: Option<isize>) -> bool {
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
    if expired || target.is_some_and(|target| !original_or_review_has_focus(app, target)) {
        cancel(app, Some(id), Notice::Hidden);
        return false;
    }
    true
}

async fn while_live<T>(
    app: &AppHandle,
    id: u64,
    target: Option<isize>,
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

fn publish_preview(app: &AppHandle, id: u64, target: Option<isize>, text: String) {
    if live(app, id, target)
        && app.state::<Host>().review.lock().unwrap().gate.preview(id, text, Instant::now())
    {
        let _ = app.emit_to(REVIEW_WINDOW, "review-changed", ());
    }
}

async fn show_tray_clipboard_review(app: &AppHandle, id: u64, text: String) {
    if !live(app, id, None) {
        return;
    }
    let captured = app.state::<Host>().review.lock().unwrap().capture(
        id, Draft::Clipboard { text, origin: None }, Instant::now(),
    );
    if captured {
        refresh(app);
        while_live(app, id, None, pending::<()>()).await;
    }
}

async fn read_clipboard(source: ReadSource) -> Result<String, ReadError> {
    match tokio::time::timeout(
        Duration::from_secs(2),
        tauri::async_runtime::spawn_blocking(move || clipboard::read_text(source)),
    ).await {
        Ok(Ok(result)) => result,
        _ => Err(ReadError::Unavailable),
    }
}

async fn open_clipboard_review(app: AppHandle, tray: WebviewWindow) {
    let host = app.state::<Host>();
    let Ok(ordered) = host.tray.try_lock() else { return; };
    if !tray.is_focused().unwrap_or(false) {
        return;
    }
    let id = {
        let mut review = host.review.lock().unwrap();
        review.gate.cancel(None);
        let Some(id) = review.gate.start() else { return; };
        review.notice = Notice::Hidden;
        id
    };
    let read = read_clipboard(ReadSource::Tray).await;
    if !tray.is_focused().unwrap_or(false) {
        cancel(&app, Some(id), Notice::Hidden);
        return;
    }
    let draft = match read {
        Ok(text) => Ok(text),
        Err(ReadError::NoText) => Err(Failure::ClipboardEmpty),
        Err(ReadError::TooLarge) => Err(Failure::ClipboardTooLarge),
        Err(ReadError::Unavailable) => Err(Failure::ClipboardUnavailable),
    };
    let _ = tray.destroy();
    drop(ordered);
    match draft {
        Ok(text) => show_tray_clipboard_review(&app, id, text).await,
        Err(error) => { cancel(&app, Some(id), Notice::ClipboardProblem(error)); }
    }
}

fn confirm_clipboard(app: &AppHandle, id: u64) -> bool {
    let Some(target) = companion(app) else { return false; };
    if unsafe { GetForegroundWindow() } != target {
        return false;
    }
    let host = app.state::<Host>();
    let Some(Draft::Clipboard { text, .. }) = host.review.lock().unwrap().gate.confirm(id, Instant::now())
    else {
        return false;
    };
    refresh(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let host = app.state::<Host>();
        let result = while_live(&app, id, Some(target), async {
            let workers = host.workers.as_ref().map_err(|error| *error)?;
            workers.refine(&text, app.state::<Settings>().options(), |preview| {
                publish_preview(&app, id, Some(target), preview);
            }).await
        }).await;
        match result {
            Some(Ok(proposal)) => {
                let ready = host.review.lock().unwrap().gate.suggest(id, proposal, Instant::now());
                if ready {
                    refresh(&app);
                }
            }
            Some(Err(error)) => { cancel(&app, Some(id), Notice::ClipboardProblem(error)); }
            None => {}
        }
    });
    true
}

async fn draft_after_capture(
    captured: Result<Option<Snapshot>, Failure>,
    original: isize,
    clipboard: impl Future<Output = Option<Result<String, ReadError>>>,
) -> Result<Option<Draft>, Failure> {
    match captured {
        Ok(snapshot) => Ok(snapshot.map(Draft::Input)),
        Err(Failure::Capture) => match clipboard.await {
            Some(Ok(text)) => Ok(Some(Draft::Clipboard { text, origin: Some(original) })),
            Some(Err(_)) => Err(Failure::Capture),
            None => Ok(None),
        },
        Err(error) => Err(error),
    }
}

async fn capture_and_refine(
    app: &AppHandle,
    id: u64,
    original: isize,
    clipboard_source: ReadSource,
) -> Result<(), Failure> {
    let host = app.state::<Host>();
    let workers = host.workers.as_ref().map_err(|error| *error)?;
    let target = Some(original);
    let Some(captured) = while_live(app, id, target, workers.capture(original)).await else {
        return Ok(());
    };
    let clipboard = while_live(app, id, target, read_clipboard(clipboard_source));
    let Some(draft) = draft_after_capture(captured, original, clipboard).await? else {
        cancel(app, Some(id), Notice::Hidden);
        return Ok(());
    };
    if !live(app, id, target)
        || !host.review.lock().unwrap().capture(id, draft.clone(), Instant::now())
    {
        return Ok(());
    }
    refresh(app);
    let options = app.state::<Settings>().options();
    let refinement = workers.refine(draft.text(), options, |preview| {
        publish_preview(app, id, target, preview);
    });
    let Some(proposal) = while_live(app, id, target, refinement).await else {
        return Ok(());
    };
    let proposal = proposal?;
    if let Some(snapshot) = draft.input() {
        let Some(verified) = while_live(app, id, target, workers.verify(snapshot, companion(app))).await
        else {
            return Ok(());
        };
        verified?;
    }
    let ready = host
        .review
        .lock()
        .unwrap()
        .gate
        .suggest(id, proposal, Instant::now());
    if !ready {
        cancel(app, Some(id), Notice::Hidden);
        return Ok(());
    }
    refresh(app);
    if let Some(snapshot) = draft.input() {
        while let Some(verified) = while_live(app, id, target, async {
            tokio::time::sleep(Duration::from_secs(2)).await;
            workers.verify(snapshot, companion(app)).await
        }).await {
            verified?;
        }
    } else {
        while_live(app, id, target, pending::<()>()).await;
    }
    Ok(())
}

fn shortcut(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(settings::WINDOW)
        .filter(|window| window.is_focused().unwrap_or(false))
    {
        // Windows delivers the registered chord to the host before WebView2 can see it.
        let _ = window.eval("window.dispatchEvent(new Event('synumi-registered-shortcut'))");
        return;
    }
    if app.get_webview_window(TRAY_WINDOW).is_some_and(|window| window.is_focused().unwrap_or(false)) {
        return;
    }
    let guide_focused = app.get_webview_window(REVIEW_WINDOW)
        .is_some_and(|window| window.is_focused().unwrap_or(false));
    let original = unsafe { GetForegroundWindow() };
    if original == 0 {
        return;
    }
    let clipboard_source = ReadSource::at_shortcut();
    let (id, had_notice) = {
        let host = app.state::<Host>();
        let mut review = host.review.lock().unwrap();
        if guide_focused && matches!(review.notice, Notice::Welcome { .. }) {
            return;
        }
        let Some(id) = review.gate.start() else {
            return;
        };
        let had_notice = !matches!(review.notice, Notice::Hidden);
        review.notice = Notice::Hidden;
        (id, had_notice)
    };
    if had_notice {
        refresh(app);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = capture_and_refine(&app, id, original, clipboard_source).await {
            let notice = {
                let host = app.state::<Host>();
                let review = host.review.lock().unwrap();
                let draft = review.gate.job().filter(|job| job.id == id)
                    .and_then(|job| job.snapshot.as_ref());
                match draft {
                    Some(Draft::Clipboard { origin: Some(original), .. }) => Notice::DraftProblem {
                        id, error, original: *original, bounds: None,
                    },
                    _ => Notice::for_failure(id, error, original, draft.and_then(Draft::input)),
                }
            };
            cancel(&app, Some(id), notice);
        }
    });
}

fn welcome(app: &AppHandle, first_launch: bool) {
    let Some(host) = app.try_state::<Host>() else {
        return;
    };
    let mut review = host.review.lock().unwrap();
    if review.gate.job().is_none() {
        review.notice = match &host.workers {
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
    let (_, shortcut) = settings.labels();
    let (mut view, bounds) = {
        let host = app.state::<Host>();
        let review = host.review.lock().unwrap();
        let bounds = review.gate.job()
            .filter(|job| review.dragged_id != Some(job.id))
            .and_then(|job| job.snapshot.as_ref())
            .and_then(Draft::input)
            .and_then(|snapshot| snapshot.bounds);
        (review.view(&shortcut), bounds)
    };
    if matches!(view["phase"].as_str(), Some("ready" | "confirming")) || view["preview"].is_string() {
        let max_height = popup_monitor(&window, bounds)
            .map_or(REVIEW_HEIGHT as u32, |(monitor, _)| max_review_height(&monitor));
        view["max_height"] = json!(max_height);
    }
    view["ui_language"] = json!(settings.ui_language());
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
    Ok(app
        .state::<Host>()
        .review
        .lock()
        .unwrap()
        .gate
        .edit(id, text, Instant::now()))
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
                job.id == id && matches!(job.phase, Phase::Confirming | Phase::Refining | Phase::Ready) && !job.expired(Instant::now())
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
    match action.as_str() {
        "keep" => {
            let host = app.state::<Host>();
            let review = host.review.lock().unwrap();
            if review.gate.job().is_some_and(|job| {
                job.id == id && job.phase == Phase::Ready && !job.expired(Instant::now())
                    && job.snapshot.as_ref().is_some_and(|draft| draft.input().is_none_or(|input| input.copy_only))
            }) {
                clipboard::ignore_copied_suggestion();
            }
            drop(review);
            return Ok(cancel(&app, Some(id), Notice::Hidden));
        }
        "cancel" => return Ok(cancel(&app, Some(id), Notice::Hidden)),
        "refine" => return Ok(confirm_clipboard(&app, id)),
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
        .map(|snapshot| snapshot.hwnd);
    let Some(target) = target else { return Ok(false); };
    if !original_or_review_has_focus(&app, target) {
        cancel(&app, Some(id), Notice::Hidden);
        return Ok(false);
    }
    let Ok(workers) = &host.workers else {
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
        workers.verify(&snapshot, companion(&app)).await?;
        workers
            .apply(&snapshot, &replacement, companion(&app))
            .await
    }
    .await;
    let notice = match &result {
        Ok(()) => Notice::Hidden,
        Err(error) => Notice::for_failure(id, *error, snapshot.hwnd, Some(&snapshot)),
    };
    let completed = {
        let mut review = host.review.lock().unwrap();
        let completed = review.gate.complete(id);
        if completed {
            review.notice = notice;
        }
        completed
    };
    if completed {
        present_notice(&app, notice);
    }
    Ok(result.is_ok())
}

pub fn run() {
    let application = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, arguments, _| {
            if arguments.iter().any(|argument| argument == "--settings") { request_settings(app); }
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|app, binding, event| {
            if event.state() == ShortcutState::Pressed && app.state::<Settings>().active(binding.id()) { shortcut(app); }
        }).build())
        .invoke_handler(tauri::generate_handler![review_state, review_edit, review_resize, review_decision, review_dismiss, popup_drag, tray_action, settings_action, settings_window])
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
            let (settings, directory, legacy) = settings::initialize(app.handle())?;
            app.manage(Host {
                review: Mutex::new(Review { gate: Gate::new(), notice: Notice::Hidden, dragged_id: None }),
                window_layout: tokio::sync::Mutex::new(PopupLayout::Review),
                tray: tokio::sync::Mutex::new(()), workers: Workers::new(directory, legacy),
                clipboard_listener: clipboard::Listener::start(),
            });
            app.manage(settings);
            let icon = tauri::image::Image::from_bytes(include_bytes!("../../renderer/synumi.png"))?;
            TrayIconBuilder::with_id("companion").icon(icon).tooltip("Synumi")
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { position, button: MouseButton::Right, button_state: MouseButtonState::Up, .. } = event {
                        let app = tray.app_handle().clone();
                        tauri::async_runtime::spawn(async move { let _ = open_tray(&app, position).await; });
                    }
                }).build(app)?;
            let startup = std::env::args_os().any(|argument| argument == "--startup");
            let settings = app.state::<Settings>();
            let registered = settings.register(app.handle());
            if !registered && !startup {
                cancel(app.handle(), None, Notice::ShortcutUnavailable);
            }
            if std::env::args_os().any(|argument| argument == "--settings") {
                request_settings(app.handle());
            } else if !startup && registered && app.state::<Host>().workers.is_ok() && settings.needs_welcome() {
                welcome(app.handle(), true);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == REVIEW_WINDOW && matches!(event, WindowEvent::Focused(false)) {
                let app = window.app_handle();
                let host = app.state::<Host>();
                if host.review.lock().unwrap().dismiss_clipboard() {
                    refresh(app);
                }
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == settings::WINDOW {
                    window.state::<Settings>().cancel_login();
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
            }
        }),
        Err(_) => eprintln!("Could not initialize Synumi."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_shortcut_clipboard_draft_starts_refining_and_can_only_offer_copy() {
        let draft = draft_after_capture(Err(Failure::Capture), 1, async {
            Some(Ok("Clipboard draft".into()))
        }).await.unwrap().unwrap();
        assert_eq!(draft.origin(), Some(1));
        assert!(draft.input().is_none());

        let mut review = Review { gate: Gate::new(), notice: Notice::Hidden, dragged_id: None };
        let id = review.gate.start().unwrap();
        let now = Instant::now();
        assert!(review.capture(id, draft, now));
        assert_eq!(review.view("Ctrl+Alt+R")["phase"], "refining");
        assert_eq!(review.view("Ctrl+Alt+R")["original"], "Clipboard draft");
        assert!(review.gate.confirm(id, now).is_none());
        assert!(review.gate.claim(id, None, now).is_none());
        assert!(review.gate.preview(id, "Suggested".into(), now));
        assert_eq!(review.view("Ctrl+Alt+R")["preview"], "Suggested");
        assert!(review.gate.suggest(id, "Suggested wording".into(), now));
        let ready = review.view("Ctrl+Alt+R");
        assert_eq!(ready["phase"], "ready");
        assert_eq!(ready["copy_only"], true);
        assert!(review.gate.job().unwrap().snapshot.as_ref().and_then(Draft::input).is_none());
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
    fn capture_failure_shows_a_dismissible_notice_without_an_applicable_review() {
        let mut review = Review { gate: Gate::new(), notice: Notice::Hidden, dragged_id: None };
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
            gate: Gate::new(),
            dragged_id: None,
            notice: Notice::DraftProblem {
                id: 2,
                error: Failure::Model,
                original: 1,
                bounds: Some((20.0, 200.0, 500.0)),
            },
        };
        assert!(!review.dismiss_draft_problem(1));
        assert!(review.visible());
        assert!(review.dismiss_draft_problem(2));
        assert!(!review.visible());
    }

    #[test]
    fn a_tray_clipboard_draft_still_waits_for_confirmation() {
        let mut review = Review { gate: Gate::new(), notice: Notice::Hidden, dragged_id: None };
        let now = Instant::now();
        let id = review.gate.start().unwrap();
        assert!(review.capture(
            id, Draft::Clipboard { text: "Clipboard draft".into(), origin: None }, now,
        ));
        let preview = review.view("Ctrl+Alt+R");
        assert_eq!(preview["phase"], "confirming");
        assert_eq!(preview["original"], "Clipboard draft");
        assert_eq!(preview["copy_only"], true);
        assert!(review.gate.confirm(id, now).is_some());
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
}
