use serde_json::{json, Value};
use std::{
    io,
    path::Path,
    ptr::{null, null_mut},
    sync::atomic::{AtomicIsize, AtomicU64, Ordering},
};
use url::Url;
use windows_sys::{
    core::w,
    Win32::{
        System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
};

pub fn foreground() -> isize {
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as isize }
}

pub fn activate_source(original: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    unsafe { SetForegroundWindow(original as _); }
}

static FOCUS_EPOCH: AtomicU64 = AtomicU64::new(0);
static LAST_EXTERNAL_FOCUS: AtomicIsize = AtomicIsize::new(0);

pub fn focus_epoch() -> u64 {
    FOCUS_EPOCH.load(Ordering::Acquire)
}

pub struct FocusListener(isize);

impl FocusListener {
    pub fn start() -> Option<Self> {
        use windows_sys::Win32::UI::{
            Accessibility::SetWinEventHook,
            WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS},
        };
        LAST_EXTERNAL_FOCUS.store(foreground(), Ordering::Release);
        let hook = unsafe { SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(focus_changed),
            0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        ) };
        (!hook.is_null()).then_some(Self(hook as isize))
    }

    pub fn stop(&self) {
        unsafe { windows_sys::Win32::UI::Accessibility::UnhookWinEvent(self.0 as _); }
    }
}

unsafe extern "system" fn focus_changed(
    _: windows_sys::Win32::UI::Accessibility::HWINEVENTHOOK,
    _: u32,
    window: windows_sys::Win32::Foundation::HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let window = window as isize;
    if window != 0 && LAST_EXTERNAL_FOCUS.swap(window, Ordering::AcqRel) != window {
        FOCUS_EPOCH.fetch_add(1, Ordering::AcqRel);
    }
}

pub fn review_focus(window: &tauri::WebviewWindow) -> Option<isize> {
    window.hwnd().ok().map(|handle| handle.0 as isize)
}

pub fn source_window_anchor(original: isize) -> Option<(f64, f64, f64)> {
    use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::GetWindowRect};
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(original as _, &mut rect) } == 0
        || rect.right <= rect.left || rect.bottom <= rect.top
    { return None; }
    let right = f64::from(rect.right);
    let x = (f64::from(rect.left) + right) / 2.0;
    Some((x, f64::from(rect.top), right - x))
}

pub fn show_unfocused(window: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_SHOWNOACTIVATE};
    if let Some(handle) = review_focus(window) {
        unsafe { ShowWindowAsync(handle as _, SW_SHOWNOACTIVATE); }
    }
}
use winreg::{
    enums::{HKEY_CURRENT_USER, KEY_SET_VALUE, REG_BINARY},
    RegKey, RegValue,
};

pub fn open_browser(url: &Url) -> Result<(), &'static str> {
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !matches!(
            (url.host_str(), url.path()),
            (Some("auth.openai.com"), "/api/accounts/authorize") | (Some("chatgpt.com"), "/")
        )
    {
        return Err("Invalid ChatGPT browser destination.");
    }
    let target: Vec<u16> = url.as_str().encode_utf16().chain([0]).collect();
    let result = unsafe {
        let apartment = CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        let opened = ShellExecuteW(
            null_mut(),
            w!("open"),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
        if apartment >= 0 {
            CoUninitialize();
        }
        opened as isize
    };
    if result <= 32 {
        return Err("Could not open the default browser for ChatGPT sign-in.");
    }
    Ok(())
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const ENTRY: &str = "Word Refiner Tauri";

pub fn startup(executable: &Path, requested: Option<bool>) -> Result<Value, &'static str> {
    fn registered(root: &RegKey, command: &str) -> io::Result<bool> {
        optional(
            root.open_subkey(RUN)
                .and_then(|key| key.get_value::<String, _>(ENTRY)),
        )
        .map(|value| value.is_some_and(|value| value.eq_ignore_ascii_case(command)))
    }

    fn approval(root: &RegKey) -> io::Result<Option<RegValue<'static>>> {
        optional(
            root.open_subkey(APPROVED)
                .and_then(|key| key.get_raw_value(ENTRY)),
        )
    }

    let update = || -> io::Result<Value> {
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let command = format!("\"{}\" --startup", executable.display());
        match requested {
            Some(true) => {
                if approval(&root)?.is_some() {
                    root.open_subkey_with_flags(APPROVED, KEY_SET_VALUE)?
                        .set_raw_value(
                            ENTRY,
                            &RegValue {
                                bytes: (&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]).into(),
                                vtype: REG_BINARY,
                            },
                        )?;
                }
                root.create_subkey(RUN)?.0.set_value(ENTRY, &command)?;
            }
            Some(false) if registered(&root, &command)? => {
                root.open_subkey_with_flags(RUN, KEY_SET_VALUE)?
                    .delete_value(ENTRY)?;
            }
            _ => {}
        }
        let registered = registered(&root, &command)?;
        let disabled = approval(&root)?
            .is_some_and(|value| value.bytes.first().is_some_and(|flag| flag & 1 != 0));
        let enabled = registered && !disabled;
        if requested.is_some_and(|value| value != enabled) {
            return Err(io::Error::other("Startup change not verified"));
        }
        Ok(json!({"available":true,"enabled":enabled,"disabled_by_windows":registered && disabled}))
    };
    update().map_err(|_| "Could not read or change Windows startup settings.")
}

fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
