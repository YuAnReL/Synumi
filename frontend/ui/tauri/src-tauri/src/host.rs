use crate::{
    review::{Gate, Phase},
    worker::{Failure, Snapshot, Workers},
};
use serde_json::{json, Value};
use std::{
    future::Future,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::NewWindowResponse,
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, RunEvent, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

const REVIEW_WINDOW: &str = "review";
const TRAY_WINDOW: &str = "tray-menu";
const REVIEW_WIDTH: f64 = 624.0;
const REVIEW_HEIGHT: f64 = 88.0;
const HOTKEY: &str = "Ctrl+Alt+R";
const LIFETIME: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(200);

#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> isize;
    fn ShowWindowAsync(hwnd: isize, command: i32) -> i32;
}

#[derive(Clone, Copy)]
enum Notice {
    Hidden,
    Welcome,
    Problem(&'static str),
}

struct Review {
    gate: Gate<Snapshot>,
    notice: Notice,
}

impl Review {
    fn visible(&self) -> bool {
        self.gate
            .job()
            .is_some_and(|job| job.phase != Phase::Capturing)
            || !matches!(self.notice, Notice::Hidden)
    }

    fn view(&self) -> Value {
        if let Some(job) = self.gate.job() {
            let phase = match job.phase {
                Phase::Capturing => return json!({"phase":"paused"}),
                Phase::Refining => "refining",
                Phase::Ready => "ready",
                Phase::Applying => return json!({"id":job.id, "phase":"applying"}),
            };
            if let Some(snapshot) = &job.snapshot {
                return json!({"id":job.id, "phase":phase, "original":snapshot.text, "refined":job.proposal,
                    "unchanged":job.proposal.as_deref() == Some(snapshot.text.as_str())});
            }
        }
        match self.notice {
            Notice::Hidden => json!({"phase":"paused"}),
            Notice::Welcome => json!({"phase":"welcome", "shortcut":HOTKEY}),
            Notice::Problem(message) => json!({"phase":"setup-error", "message":message}),
        }
    }
}

struct Host {
    review: Mutex<Review>,
    window: tokio::sync::Mutex<()>,
    tray: tokio::sync::Mutex<()>,
    workers: Result<Workers, Failure>,
}

fn window_handle(window: &WebviewWindow) -> Option<isize> {
    window.hwnd().ok().map(|handle| handle.0 as isize)
}

fn companion(app: &AppHandle) -> Option<Value> {
    let hwnd = window_handle(&app.get_webview_window(REVIEW_WINDOW)?)?;
    Some(json!({"window_handle":hwnd.to_string(), "process_id":std::process::id()}))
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

fn place(window: &WebviewWindow, bounds: Option<(f64, f64, f64)>) {
    let Some((x, y, width)) = bounds else {
        let _ = window.center();
        return;
    };
    let Ok(Some(monitor)) = window.monitor_from_point(x, y) else {
        let _ = window.center();
        return;
    };
    let work = monitor.work_area();
    let scale = monitor.scale_factor();
    let card_width = (REVIEW_WIDTH * scale).min(work.size.width as f64);
    let card_height = (REVIEW_HEIGHT * scale).min(work.size.height as f64);
    let left = work.position.x as f64;
    let top = work.position.y as f64;
    let x = (x + width - card_width).clamp(left, left + work.size.width as f64 - card_width);
    let y =
        (y - card_height - 12.0 * scale).clamp(top, top + work.size.height as f64 - card_height);
    let _ = window.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    let _ = window.set_size(PhysicalSize::new(
        card_width.round() as u32,
        card_height.round() as u32,
    ));
}

fn popup(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, REVIEW_WINDOW, WebviewUrl::App("index.html".into()))
        .title("Word Refiner Tauri Preview")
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
        .build()
}

fn app_page(url: &tauri::Url) -> bool {
    matches!(
        (url.scheme(), url.host_str()),
        ("http", Some("tauri.localhost")) | ("tauri", Some("localhost"))
    )
}

async fn open_tray(app: &AppHandle, position: PhysicalPosition<f64>) -> tauri::Result<()> {
    let host = app.state::<Host>();
    let _ordered = host.tray.lock().await;
    if let Some(window) = app.get_webview_window(TRAY_WINDOW) {
        return window.destroy();
    }
    let window = WebviewWindowBuilder::new(app, TRAY_WINDOW, WebviewUrl::App("tray.html".into()))
        .title("Word Refiner tray")
        .inner_size(230.0, 125.0)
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
        let width = (230.0 * scale).min(work.size.width as f64);
        let height = (125.0 * scale).min(work.size.height as f64);
        let left = work.position.x as f64;
        let top = work.position.y as f64;
        let x = (position.x - width).clamp(left, left + work.size.width as f64 - width);
        let above = position.y - height - 5.0 * scale;
        let y = if above >= top { above } else { position.y + 5.0 * scale };
        let y = y.clamp(top, top + work.size.height as f64 - height);
        let _ = window.set_size(PhysicalSize::new(width.round() as u32, height.round() as u32));
        let _ = window.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    }
    window.show()?;
    window.set_focus()
}

#[tauri::command]
fn tray_action(window: WebviewWindow, app: AppHandle, action: String) -> Result<bool, &'static str> {
    if window.label() != TRAY_WINDOW || !matches!(action.as_str(), "help" | "quit" | "dismiss") {
        return Err("Invalid tray action");
    }
    let _ = window.destroy();
    match action.as_str() {
        "help" => welcome(&app),
        "quit" if cancel(&app, None, Notice::Hidden) => {
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(POLL * 2).await;
                app.exit(0);
            });
        }
        _ => {}
    }
    Ok(true)
}

fn refresh(app: &AppHandle) {
    let app = app.clone();
    // Creating WebView2 on a worker avoids blocking a Windows event callback.
    tauri::async_runtime::spawn(async move {
        let host = app.state::<Host>();
        let _ordered = host.window.lock().await;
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
        let (show, original, bounds) = {
            let review = host.review.lock().unwrap();
            let snapshot = review.gate.job().and_then(|job| job.snapshot.as_ref());
            (
                review.visible(),
                snapshot.map(|snapshot| snapshot.hwnd),
                snapshot.and_then(|snapshot| snapshot.bounds),
            )
        };
        if !show || original.is_some_and(|target| !original_or_review_has_focus(&app, target)) {
            let _ = window.hide();
            return;
        }
        let _ = app.emit_to(REVIEW_WINDOW, "review-changed", ());
        if !window.is_visible().unwrap_or(false) {
            place(&window, bounds);
            if let Some(hwnd) = window_handle(&window) {
                // SW_SHOWNOACTIVATE presents the card without changing the source window.
                unsafe {
                    ShowWindowAsync(hwnd, 4);
                }
            }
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
        refresh(app);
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

async fn capture_and_refine(app: &AppHandle, id: u64) -> Result<(), Failure> {
    let host = app.state::<Host>();
    let workers = host.workers.as_ref().map_err(|error| *error)?;
    let Some(snapshot) = while_live(app, id, None, workers.capture(companion(app))).await else {
        return Ok(());
    };
    let snapshot = snapshot?;
    let target = Some(snapshot.hwnd);
    if !live(app, id, target)
        || !host.review.lock().unwrap().gate.captured(
            id,
            snapshot.clone(),
            Instant::now() + LIFETIME,
        )
    {
        return Ok(());
    }
    refresh(app);
    let Some(proposal) = while_live(app, id, target, workers.refine(&snapshot.text)).await else {
        return Ok(());
    };
    let proposal = proposal?;
    let Some(verified) =
        while_live(app, id, target, workers.verify(&snapshot, companion(app))).await
    else {
        return Ok(());
    };
    verified?;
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
    while let Some(verified) = while_live(app, id, target, async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        workers.verify(&snapshot, companion(app)).await
    })
    .await
    {
        verified?;
    }
    Ok(())
}

fn shortcut(app: &AppHandle) {
    if app.get_webview_window(TRAY_WINDOW).is_some_and(|window| window.is_focused().unwrap_or(false)) {
        return;
    }
    let id = {
        let host = app.state::<Host>();
        let mut review = host.review.lock().unwrap();
        let Some(id) = review.gate.start() else {
            return;
        };
        review.notice = Notice::Hidden;
        id
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = capture_and_refine(&app, id).await {
            cancel(&app, Some(id), Notice::Problem(error.message()));
        }
    });
}

fn welcome(app: &AppHandle) {
    let Some(host) = app.try_state::<Host>() else {
        return;
    };
    let mut review = host.review.lock().unwrap();
    if review.gate.job().is_none() {
        review.notice = match &host.workers {
            Ok(_) => Notice::Welcome,
            Err(error) => Notice::Problem(error.message()),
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
    let view = app.state::<Host>().review.lock().unwrap().view();
    Ok(view)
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
async fn review_decision(
    window: WebviewWindow,
    app: AppHandle,
    id: u64,
    action: String,
    text: Option<String>,
) -> Result<bool, &'static str> {
    authorize(&window)?;
    match action.as_str() {
        "keep" | "cancel" => return Ok(cancel(&app, Some(id), Notice::Hidden)),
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
        .map(|snapshot| snapshot.hwnd);
    if !target.is_some_and(|target| original_or_review_has_focus(&app, target)) {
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
    let Some((snapshot, replacement)) = claim else {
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
    {
        let mut review = host.review.lock().unwrap();
        if review.gate.complete(id) {
            review.notice = result
                .as_ref()
                .err()
                .map_or(Notice::Hidden, |error| Notice::Problem(error.message()));
        }
    }
    refresh(&app);
    Ok(result.is_ok())
}

pub fn run() {
    let application = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| welcome(app)))
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|app, _, event| {
            if event.state() == ShortcutState::Pressed { shortcut(app); }
        }).build())
        .invoke_handler(tauri::generate_handler![review_state, review_edit, review_decision, review_dismiss, tray_action])
        .setup(|app| {
            app.manage(Host {
                review: Mutex::new(Review { gate: Gate::new(), notice: Notice::Hidden }),
                window: tokio::sync::Mutex::new(()), tray: tokio::sync::Mutex::new(()), workers: Workers::from_env(),
            });
            let icon = tauri::image::Image::from_bytes(include_bytes!("../../../electron/assets/tray.png"))?;
            TrayIconBuilder::with_id("companion").icon(icon).tooltip("Word Refiner Tauri Preview")
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { position, button: MouseButton::Right, button_state: MouseButtonState::Up, .. } = event {
                        let app = tray.app_handle().clone();
                        tauri::async_runtime::spawn(async move { let _ = open_tray(&app, position).await; });
                    }
                }).build(app)?;
            let hotkey = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyR);
            if app.global_shortcut().register(hotkey).is_err() {
                cancel(app.handle(), None, Notice::Problem("Ctrl+Alt+R is already in use. Quit the Electron app before testing this preview."));
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() != REVIEW_WINDOW {
                    return;
                }
                api.prevent_close();
                cancel(window.app_handle(), None, Notice::Hidden);
            }
        })
        .build(tauri::generate_context!());
    match application {
        Ok(app) => app.run(|_, event| {
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
            }
        }),
        Err(_) => eprintln!("Could not initialize the Word Refiner Tauri preview."),
    }
}
