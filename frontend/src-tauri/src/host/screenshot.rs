use super::{app_page, launcher, Host, Settings};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{io::Cursor, path::PathBuf, sync::Mutex, time::Duration};
use synumi_refinement::modules::workflow::MAX_SAMPLE_MEDIA;
#[cfg(windows)]
use tauri::Monitor;
use tauri::{
    webview::NewWindowResponse, AppHandle, Manager, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tokio::sync::oneshot;

const PREFIX: &str = "workflow-screenshot-";
const FAILED: &str = "workflowScreenshotFailed";
const DENIED: &str = "workflowScreenshotPermission";
const STALE: &str = "workflowScreenshotStale";
const PIXEL_LIMIT: u64 = 34_000_000;

#[derive(Default)]
pub(super) struct Screenshots(Mutex<Option<Session>>);

struct Session {
    label: String,
    parent: WebviewWindow,
    display: Display,
    use_in_form: bool,
    phase: Phase,
    complete: oneshot::Sender<Option<Vec<u8>>>,
}

#[derive(Clone)]
struct Display {
    id: isize,
    #[cfg(windows)]
    monitor: Monitor,
}

enum Phase {
    Selecting,
    Capturing,
    Editing { width: u32, height: u32 },
    Failed(&'static str),
    Delivering { width: u32, height: u32 },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Action {
    Capture { region: [f64; 4] },
    Reselect,
    Copy { image: String },
    Save { image: String },
    UseImage { image: String },
    OpenPermissions,
    Cancel,
}

pub(super) fn has_focus(app: &AppHandle) -> bool {
    app.webview_windows()
        .values()
        .any(|window| window.label().starts_with(PREFIX) && launcher::owns_foreground(window))
}

fn session_for<'a>(
    active: &'a mut Option<Session>,
    window: &WebviewWindow,
) -> Result<&'a mut Session, &'static str> {
    if !window.label().starts_with(PREFIX) {
        return Err(STALE);
    }
    active
        .as_mut()
        .filter(|session| session.label == window.label())
        .ok_or(STALE)
}

pub(super) async fn open(
    parent: &WebviewWindow,
    use_in_form: bool,
) -> Result<Option<Vec<u8>>, &'static str> {
    let app = parent.app_handle();
    let display = selected_display(parent).await?;
    let label = format!("{PREFIX}{}", uuid::Uuid::new_v4());
    let (complete, wait) = oneshot::channel();
    {
        let host = app.state::<Host>();
        let mut active = host.screenshots.0.lock().unwrap();
        if active.is_some() {
            return Err("workflowScreenshotBusy");
        }
        *active = Some(Session {
            label: label.clone(),
            parent: parent.clone(),
            display,
            use_in_form,
            phase: Phase::Selecting,
            complete,
        });
    }
    if let Err(error) = open_window(app, &label).await {
        finish(app, &label, None, true);
        return Err(error);
    }
    match tokio::time::timeout(Duration::from_secs(600), wait).await {
        Ok(Ok(result)) => Ok(result),
        Ok(Err(_)) => Err(STALE),
        Err(_) => {
            finish(app, &label, None, false);
            Ok(None)
        }
    }
}

async fn selected_display(parent: &WebviewWindow) -> Result<Display, &'static str> {
    if !launcher::owns_foreground(parent) {
        return Err(STALE);
    }
    let parent = parent.clone();
    let (reply, result) = oneshot::channel();
    parent
        .clone()
        .run_on_main_thread(move || {
            #[cfg(windows)]
            let display = (|| {
                let window = parent.hwnd().ok()?;
                let id = crate::platform_input::screenshot::monitor_for_window(window.0 as isize)?;
                let monitor = parent.current_monitor().ok().flatten()?;
                Some(Display { id, monitor })
            })();
            #[cfg(target_os = "macos")]
            let display = parent.ns_window().ok().and_then(|window| unsafe {
                crate::platform_input::screenshot::display_for_window(window)
                    .map(|id| Display { id })
            });
            let _ = reply.send(display);
        })
        .map_err(|_| FAILED)?;
    result.await.map_err(|_| FAILED)?.ok_or(FAILED)
}

async fn open_window(app: &AppHandle, label: &str) -> Result<(), &'static str> {
    // Resolve the initial permission state before the renderer asks for it.
    #[cfg(target_os = "macos")]
    if !crate::platform_input::screenshot::permission() {
        let host = app.state::<Host>();
        let mut active = host.screenshots.0.lock().unwrap();
        let session = active.as_mut().filter(|s| s.label == label).ok_or(STALE)?;
        session.phase = Phase::Failed(DENIED);
    }
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::App("screenshot.html".into()))
        .title("Synumi")
        .theme(app.state::<Settings>().window_theme())
        .visible(false)
        .focused(false)
        .resizable(false)
        .maximizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .on_navigation(|url| app_page(url) && url.path() == "/screenshot.html")
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()
        .map_err(|_| FAILED)?;
    window.on_window_event({
        let app = app.clone();
        let label = label.to_owned();
        move |event| {
            if matches!(event, WindowEvent::Destroyed) {
                release(&app, &label, None, false);
            }
        }
    });
    let (reply, result) = oneshot::channel();
    window
        .clone()
        .run_on_main_thread(move || {
            let result = select_region(&window);
            let _ = reply.send(result);
        })
        .map_err(|_| FAILED)?;
    result.await.map_err(|_| FAILED)?
}

fn select_region(window: &WebviewWindow) -> Result<(), &'static str> {
    let host = window.state::<Host>();
    let (parent, display) = {
        let mut active = host.screenshots.0.lock().unwrap();
        let session = session_for(&mut active, window)?;
        (session.parent.clone(), session.display.clone())
    };
    place_selector(window, &display)?;
    parent.hide().map_err(|_| FAILED)?;
    #[cfg(windows)]
    let _ = window.set_content_protected(true);
    let _ = window.set_zoom(1.0);
    show_focused(window)
}

#[cfg(windows)]
fn place_selector(window: &WebviewWindow, display: &Display) -> Result<(), &'static str> {
    window
        .set_position(*display.monitor.position())
        .map_err(|_| FAILED)?;
    window.set_size(*display.monitor.size()).map_err(|_| FAILED)
}

#[cfg(target_os = "macos")]
fn place_selector(window: &WebviewWindow, display: &Display) -> Result<(), &'static str> {
    let native = window.ns_window().map_err(|_| FAILED)?;
    unsafe { crate::platform_input::screenshot::place_on_display(native, display.id, None) }
        .ok_or(FAILED)?;
    Ok(())
}

fn show_focused(window: &WebviewWindow) -> Result<(), &'static str> {
    window
        .show()
        .and_then(|_| window.set_focus())
        .map_err(|_| FAILED)?;
    #[cfg(windows)]
    if !launcher::owns_foreground(window) {
        if let Some(target) = desktop_window(window) {
            super::desktop::activate_source(target);
        }
    }
    Ok(())
}

#[cfg(windows)]
fn desktop_window(window: &WebviewWindow) -> Option<isize> {
    super::desktop::review_focus(window)
}

// Keep the full-screen selector visible and focused while Windows captures
// the underlying display. Fall back to hiding it if exclusion isn't supported.
#[cfg(windows)]
fn selector_excluded(window: &WebviewWindow) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };
    let Ok(hwnd) = window.hwnd() else {
        return false;
    };
    let mut affinity = 0;
    unsafe {
        GetWindowDisplayAffinity(hwnd.0, &mut affinity) != 0 && affinity == WDA_EXCLUDEFROMCAPTURE
    }
}

fn release(app: &AppHandle, label: &str, result: Option<Vec<u8>>, focus_parent: bool) {
    let host = app.state::<Host>();
    let session = {
        let mut active = host.screenshots.0.lock().unwrap();
        if !active
            .as_ref()
            .is_some_and(|session| session.label == label)
        {
            return;
        }
        active.take()
    };
    if let Some(session) = session {
        let _ = session.parent.show();
        if focus_parent {
            let _ = session.parent.set_focus();
        }
        let _ = session.complete.send(result);
    }
}

fn finish(app: &AppHandle, label: &str, result: Option<Vec<u8>>, focus_parent: bool) {
    let window = app.get_webview_window(label);
    release(app, label, result, focus_parent);
    if let Some(window) = window {
        let _ = window.destroy();
    }
}

#[tauri::command]
pub(super) fn screenshot_state(window: WebviewWindow) -> Result<Value, &'static str> {
    let host = window.state::<Host>();
    let mut active = host.screenshots.0.lock().unwrap();
    let session = session_for(&mut active, &window)?;
    let denied = matches!(session.phase, Phase::Failed(DENIED));
    Ok(json!({
        "language": window.state::<Settings>().ui_language(),
        "use_in_form": session.use_in_form,
        "error": match session.phase { Phase::Failed(key) => Some(key), _ => None },
        "permissions": cfg!(target_os = "macos") && denied,
    }))
}

#[tauri::command]
pub(super) async fn screenshot_action(
    window: WebviewWindow,
    action: Action,
) -> Result<Value, &'static str> {
    if !window.label().starts_with(PREFIX) {
        return Err(STALE);
    }
    if matches!(action, Action::Cancel) {
        finish(
            window.app_handle(),
            window.label(),
            None,
            launcher::owns_foreground(&window),
        );
        return Ok(Value::Null);
    }
    if !launcher::owns_foreground(&window) {
        return Err(STALE);
    }
    match action {
        Action::Capture { region } => capture(&window, region).await,
        Action::Reselect => {
            let host = window.state::<Host>();
            let mut active = host.screenshots.0.lock().unwrap();
            let session = session_for(&mut active, &window)?;
            if !matches!(session.phase, Phase::Editing { .. } | Phase::Failed(_)) {
                return Err("workflowScreenshotBusy");
            }
            #[cfg(target_os = "macos")]
            if matches!(session.phase, Phase::Failed(DENIED)) {
                // Permission checks dispatch to AppKit. Never hold the session lock there.
                drop(active);
                if !crate::platform_input::screenshot::permission() {
                    return Err(DENIED);
                }
                let mut active = host.screenshots.0.lock().unwrap();
                let session = session_for(&mut active, &window)?;
                if !matches!(session.phase, Phase::Failed(DENIED)) {
                    return Err(STALE);
                }
                session.phase = Phase::Selecting;
                return Ok(Value::Null);
            }
            session.phase = Phase::Selecting;
            Ok(Value::Null)
        }
        Action::Copy { image } => deliver(&window, Delivery::Copy, image).await,
        Action::Save { image } => deliver(&window, Delivery::Save, image).await,
        Action::UseImage { image } => deliver(&window, Delivery::Form, image).await,
        Action::OpenPermissions => {
            let host = window.state::<Host>();
            if !matches!(
                session_for(&mut host.screenshots.0.lock().unwrap(), &window)?.phase,
                Phase::Failed(DENIED)
            ) {
                return Err(STALE);
            }
            #[cfg(target_os = "macos")]
            if crate::platform_input::screenshot::open_permissions() {
                return Ok(Value::Null);
            }
            Err(DENIED)
        }
        Action::Cancel => unreachable!("cancelled before dispatch"),
    }
}

fn valid_region(region: [f64; 4]) -> bool {
    let [left, top, right, bottom] = region;
    region
        .iter()
        .all(|coordinate| (0.0..=1.0).contains(coordinate))
        && left < right
        && top < bottom
}

async fn capture(window: &WebviewWindow, region: [f64; 4]) -> Result<Value, &'static str> {
    if !valid_region(region) {
        return Err("workflowScreenshotRegion");
    }
    let host = window.state::<Host>();
    let display = {
        let mut active = host.screenshots.0.lock().unwrap();
        let session = session_for(&mut active, window)?;
        if !matches!(session.phase, Phase::Selecting) {
            return Err("workflowScreenshotBusy");
        }
        session.phase = Phase::Capturing;
        session.display.clone()
    };
    let display_id = display.id;
    #[cfg(windows)]
    let hide_selector = !selector_excluded(window);
    let result = async {
        #[cfg(windows)]
        {
            if hide_selector {
                window.hide().map_err(|_| FAILED)?;
            }
            // Let DWM composite the desktop without the parent or selector,
            // including when the pointer is released just after opening.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // ScreenCaptureKit excludes Synumi, so the selector can keep focus on macOS.
        session_for(&mut host.screenshots.0.lock().unwrap(), window)?;
        tauri::async_runtime::spawn_blocking(move || capture_native(display_id, region))
            .await
            .map_err(|_| FAILED)?
    }
    .await;
    let out = match result {
        Ok((png, width, height)) => {
            session_for(&mut host.screenshots.0.lock().unwrap(), window)?.phase =
                Phase::Editing { width, height };
            json!({ "image": STANDARD.encode(png) })
        }
        Err(error) => {
            session_for(&mut host.screenshots.0.lock().unwrap(), window)?.phase =
                Phase::Failed(error);
            json!({ "error": error, "permissions": cfg!(target_os = "macos") && error == DENIED })
        }
    };
    #[cfg(windows)]
    if hide_selector {
        show_focused(window)?;
    }
    Ok(out)
}

#[cfg(windows)]
fn capture_native(display: isize, region: [f64; 4]) -> Result<(Vec<u8>, u32, u32), &'static str> {
    use crate::platform_input::screenshot::{capture, CaptureError};
    use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
    let frame = capture(display, region).map_err(|error| match error {
        CaptureError::Unsupported => "workflowScreenshotUnsupported",
        CaptureError::PermissionDenied => "workflowScreenshotAccess",
        CaptureError::Unavailable => FAILED,
    })?;
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(
            &frame.rgba,
            frame.width,
            frame.height,
            ExtendedColorType::Rgba8,
        )
        .map_err(|_| FAILED)?;
    if png.len() > MAX_SAMPLE_MEDIA {
        return Err("workflowScreenshotTooLarge");
    }
    Ok((png, frame.width, frame.height))
}

#[cfg(target_os = "macos")]
fn capture_native(display: isize, region: [f64; 4]) -> Result<(Vec<u8>, u32, u32), &'static str> {
    let png = crate::platform_input::screenshot::capture(display, region, MAX_SAMPLE_MEDIA)
        .map_err(|error| if error == 5 { DENIED } else { FAILED })?;
    let (width, height) = ImageReader::with_format(Cursor::new(&png), ImageFormat::Png)
        .into_dimensions()
        .map_err(|_| FAILED)?;
    Ok((png, width, height))
}

#[derive(Clone, Copy)]
enum Delivery {
    Copy,
    Save,
    Form,
}

struct Delivering {
    window: WebviewWindow,
}

impl Drop for Delivering {
    fn drop(&mut self) {
        let host = self.window.state::<Host>();
        let mut active = host.screenshots.0.lock().unwrap();
        if let Ok(session) = session_for(&mut active, &self.window) {
            if let Phase::Delivering { width, height } = session.phase {
                session.phase = Phase::Editing { width, height };
            }
        }
    }
}

async fn deliver(
    window: &WebviewWindow,
    kind: Delivery,
    image: String,
) -> Result<Value, &'static str> {
    let host = window.state::<Host>();
    let (width, height) = {
        let mut active = host.screenshots.0.lock().unwrap();
        let session = session_for(&mut active, window)?;
        if matches!(kind, Delivery::Form) && !session.use_in_form {
            return Err(STALE);
        }
        let Phase::Editing { width, height } = session.phase else {
            return Err("workflowScreenshotBusy");
        };
        session.phase = Phase::Delivering { width, height };
        (width, height)
    };
    let _delivery = Delivering {
        window: window.clone(),
    };
    let (png, dib) = tauri::async_runtime::spawn_blocking(move || {
        let (png, decoded) = validate_png(&image, width, height)?;
        #[cfg(windows)]
        let dib = if matches!(kind, Delivery::Copy) {
            bitmap_for_windows(&decoded)?
        } else {
            Vec::new()
        };
        #[cfg(target_os = "macos")]
        let dib: Vec<u8> = {
            drop(decoded);
            Vec::new()
        };
        Ok::<_, &'static str>((png, dib))
    })
    .await
    .map_err(|_| FAILED)??;
    session_for(&mut host.screenshots.0.lock().unwrap(), window)?;
    if !launcher::owns_foreground(window) {
        return Err(STALE);
    }
    match kind {
        Delivery::Copy => {
            copy_image(window, png, dib).await?;
            finish(window.app_handle(), window.label(), None, true);
            Ok(Value::Null)
        }
        Delivery::Form => {
            finish(window.app_handle(), window.label(), Some(png), true);
            Ok(Value::Null)
        }
        Delivery::Save => {
            let Some(path) = choose_save_path(window, Some("Screenshot.png".into())).await? else {
                return Ok(Value::Null);
            };
            session_for(&mut host.screenshots.0.lock().unwrap(), window)?;
            tauri::async_runtime::spawn_blocking(move || std::fs::write(path, png))
                .await
                .map_err(|_| "workflowScreenshotSaveFailed")?
                .map_err(|_| "workflowScreenshotSaveFailed")?;
            Ok(json!("workflowScreenshotSaved"))
        }
    }
}

fn validate_png(
    image: &str,
    width: u32,
    height: u32,
) -> Result<(Vec<u8>, DynamicImage), &'static str> {
    if image.len() > MAX_SAMPLE_MEDIA.div_ceil(3) * 4 {
        return Err("workflowScreenshotTooLarge");
    }
    let bytes = STANDARD.decode(image).map_err(|_| FAILED)?;
    if bytes.len() > MAX_SAMPLE_MEDIA {
        return Err("workflowScreenshotTooLarge");
    }
    let (actual_width, actual_height) =
        ImageReader::with_format(Cursor::new(&bytes), ImageFormat::Png)
            .into_dimensions()
            .map_err(|_| FAILED)?;
    if actual_width > width
        || actual_height > height
        || u64::from(actual_width) * u64::from(actual_height) > PIXEL_LIMIT
    {
        return Err("workflowScreenshotTooLarge");
    }
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(PIXEL_LIMIT * 8);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|_| FAILED)?;
    Ok((bytes, decoded))
}

pub(super) fn thumbnail(png: &[u8]) -> Result<String, &'static str> {
    let image = image::load_from_memory_with_format(png, ImageFormat::Png).map_err(|_| FAILED)?;
    let mut output = Cursor::new(Vec::new());
    image
        .thumbnail(360, 240)
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|_| FAILED)?;
    Ok(STANDARD.encode(output.into_inner()))
}

#[cfg(windows)]
fn bitmap_for_windows(decoded: &DynamicImage) -> Result<Vec<u8>, &'static str> {
    use image::{codecs::bmp::BmpEncoder, ExtendedColorType};
    let rgb = decoded.to_rgb8();
    let mut bmp = Vec::new();
    BmpEncoder::new(&mut bmp)
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ExtendedColorType::Rgb8,
        )
        .map_err(|_| FAILED)?;
    Ok(bmp.split_off(14))
}

async fn copy_image(
    window: &WebviewWindow,
    png: Vec<u8>,
    dib: Vec<u8>,
) -> Result<(), &'static str> {
    let (reply, result) = oneshot::channel();
    let window = window.clone();
    window
        .clone()
        .run_on_main_thread(move || {
            let copied = launcher::owns_foreground(&window) && {
                #[cfg(windows)]
                {
                    super::output::copy_image(
                        &png,
                        &dib,
                        window.state::<Host>().clipboard_listener.as_ref(),
                    )
                }
                #[cfg(target_os = "macos")]
                {
                    drop(dib);
                    crate::platform_input::screenshot::copy_png(&png).is_some_and(|version| {
                        super::clipboard::observe_user_copy(version);
                        true
                    })
                }
            };
            let _ = reply.send(copied);
        })
        .map_err(|_| "workflowScreenshotCopyFailed")?;
    if result.await.unwrap_or(false) {
        Ok(())
    } else {
        Err("workflowScreenshotCopyFailed")
    }
}

#[cfg(target_os = "macos")]
pub(super) async fn choose_save_path(window: &WebviewWindow, name: Option<String>) -> Result<Option<PathBuf>, &'static str> {
    let (reply, result) = oneshot::channel();
    let window = window.clone();
    window
        .clone()
        .run_on_main_thread(move || {
            let chosen = if launcher::owns_foreground(&window) {
                crate::platform_input::screenshot::save_path(name.as_deref())
                    .map(|path| path.map(PathBuf::from))
            } else {
                Err(())
            };
            let _ = reply.send(chosen);
        })
        .map_err(|_| "workflowScreenshotSaveFailed")?;
    let chosen = result
        .await
        .map_err(|_| "workflowScreenshotSaveFailed")?
        .map_err(|_| "workflowScreenshotSaveFailed")?;
    if chosen.as_ref().is_some_and(|path| !path.is_absolute()) {
        return Err("workflowScreenshotSaveFailed");
    }
    Ok(chosen)
}

#[cfg(windows)]
pub(super) async fn choose_save_path(window: &WebviewWindow, name: Option<String>) -> Result<Option<PathBuf>, &'static str> {
    const ERROR: &str = "workflowScreenshotSaveFailed";
    if !launcher::owns_foreground(window) {
        return Err(STALE);
    }
    let owner = desktop_window(window).ok_or(ERROR)?;
    let (reply, result) = oneshot::channel();
    // Keep the WebView event loop responsive while the shell runs its modal message loop.
    std::thread::Builder::new()
        .name("synumi-png-save".into())
        .spawn(move || {
            let _ = reply.send(native_save_path(owner, name));
        })
        .map_err(|_| ERROR)?;
    let chosen = result.await.map_err(|_| ERROR)?.map_err(|_| ERROR)?;
    if chosen.as_ref().is_some_and(|path| !path.is_absolute()) {
        return Err(ERROR);
    }
    Ok(chosen)
}

#[cfg(windows)]
fn native_save_path(owner: isize, name: Option<String>) -> Result<Option<PathBuf>, ()> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        UI::Controls::Dialogs::{
            CommDlgExtendedError, GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
            OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }
    if unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } < 0 {
        return Err(());
    }
    let _apartment = Apartment;
    let Some(name) = name else {
        return crate::platform_input::screenshot::choose_output_folder(owner).map_err(|_| ());
    };
    let name: Vec<_> = name.encode_utf16().chain([0]).collect();
    let filter: Vec<_> = "PNG\0*.png\0\0".encode_utf16().collect();
    let extension: Vec<_> = "png\0".encode_utf16().collect();
    let mut file = vec![0u16; 4096];
    file[..name.len()].copy_from_slice(&name);
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner as _,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        lpstrDefExt: extension.as_ptr(),
        Flags: OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(None)
        } else {
            Err(())
        };
    }
    let end = file.iter().position(|unit| *unit == 0).ok_or(())?;
    Ok(Some(PathBuf::from(OsString::from_wide(&file[..end]))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_region_is_a_nonempty_rectangle_within_one_display() {
        assert!(valid_region([0.0, 0.1, 0.7, 1.0]));
        assert!(!valid_region([0.5, 0.1, 0.5, 0.8]));
        assert!(!valid_region([-0.01, 0.1, 0.7, 0.8]));
        assert!(!valid_region([0.0, f64::NAN, 0.7, 0.8]));
    }

    #[test]
    fn screenshot_delivery_accepts_a_cropped_png_and_rejects_larger_or_corrupt_images() {
        let mut png = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(12, 8)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let encoded = STANDARD.encode(png.into_inner());
        let (_, image) = validate_png(&encoded, 20, 10).unwrap();
        assert_eq!((image.width(), image.height()), (12, 8));
        assert_eq!(
            validate_png(&encoded, 10, 10).unwrap_err(),
            "workflowScreenshotTooLarge"
        );
        assert_eq!(
            validate_png(&STANDARD.encode(b"invalid"), 20, 10).unwrap_err(),
            FAILED
        );
    }
}
