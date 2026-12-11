use crate::{Error, Result, MAX_TEXT};
use std::{ops::Range, process};
use windows::{
    core::PWSTR,
    Win32::{
        Foundation::{CloseHandle, FILETIME, HWND, LPARAM, WPARAM},
        System::Threading::{
            GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::{
            GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowLongW,
            GetWindowThreadProcessId, IsWindow, IsWindowUnicode, SendMessageTimeoutW, GA_ROOT,
            GWL_STYLE, SMTO_ABORTIFHUNG, WM_GETTEXT, WM_GETTEXTLENGTH,
        },
    },
};

const GET_SELECTION: u32 = 0x00b0;
const SET_SELECTION: u32 = 0x00b1;
const REPLACE_SELECTION: u32 = 0x00c2;
const MULTILINE: i32 = 0x0004;
const PASSWORD: i32 = 0x0020;
const READ_ONLY: i32 = 0x0800;

pub(crate) fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

pub(crate) fn process_id(window: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    id
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) handle: isize,
    pub(crate) pid: u32,
    born: u64,
}

impl Window {
    pub(crate) fn identify(window: HWND) -> Result<Self> {
        let pid = process_id(window);
        if pid == 0 || pid == process::id() || !unsafe { IsWindow(Some(window)) }.as_bool() {
            return Err(Error::Stale);
        }
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }?;
        let [mut born, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
        let result =
            unsafe { GetProcessTimes(handle, &mut born, &mut exit, &mut kernel, &mut user) };
        let _ = unsafe { CloseHandle(handle) };
        result?;
        Ok(Self {
            handle: window.0 as isize,
            pid,
            born: (u64::from(born.dwHighDateTime) << 32) | u64::from(born.dwLowDateTime),
        })
    }

    pub(crate) fn hwnd(&self) -> HWND {
        HWND(self.handle as *mut _)
    }

    pub(crate) fn is_windows_terminal(&self) -> bool {
        if class_name(self.hwnd()).as_deref() != Some("CASCADIA_HOSTING_WINDOW_CLASS") {
            return false;
        }
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, self.pid) })
        else {
            return false;
        };
        let mut path = [0; 1024];
        let mut len = path.len() as u32;
        let result = unsafe {
            QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len)
        };
        let _ = unsafe { CloseHandle(handle) };
        result.is_ok()
            && String::from_utf16_lossy(&path[..len as usize])
                .rsplit('\\')
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case("WindowsTerminal.exe"))
    }

    pub(crate) fn foreground(&self, companion: Option<isize>) -> Result<HWND> {
        let current = foreground();
        if current == self.hwnd()
            || (companion == Some(current.0 as isize) && process_id(current) == process::id())
        {
            Ok(current)
        } else {
            Err(Error::Stale)
        }
    }
}

fn class_name(window: HWND) -> Option<String> {
    let mut buffer = [0; 256];
    let count = unsafe { GetClassNameW(window, &mut buffer) };
    (count > 0).then(|| String::from_utf16_lossy(&buffer[..count as usize]))
}

pub(crate) struct Edit {
    window: HWND,
    root: HWND,
    class: String,
    pid: u32,
}

impl Edit {
    pub(crate) fn new(window: HWND) -> Option<Self> {
        if !unsafe { IsWindowUnicode(window) }.as_bool() {
            return None;
        }
        let class = class_name(window)?;
        let name = class.to_ascii_lowercase();
        if name != "edit" && !name.starts_with("windowsforms10.edit.") {
            return None;
        }
        Some(Self {
            window,
            root: unsafe { GetAncestor(window, GA_ROOT) },
            class,
            pid: process_id(window),
        })
    }

    pub(crate) fn handle_in(&self, window: &Window) -> Option<HWND> {
        (self.root == window.hwnd() && self.pid == window.pid).then_some(self.window)
    }

    fn check(&self) -> Result<()> {
        if process_id(self.window) != self.pid
            || unsafe { GetAncestor(self.window, GA_ROOT) } != self.root
            || class_name(self.window).as_ref() != Some(&self.class)
        {
            return Err(Error::Stale);
        }
        Ok(())
    }

    fn style(&self) -> i32 {
        unsafe { GetWindowLongW(self.window, GWL_STYLE) }
    }

    pub(crate) fn password(&self) -> bool {
        self.style() & PASSWORD != 0
    }

    pub(crate) fn read_only(&self) -> bool {
        self.style() & READ_ONLY != 0
    }

    pub(crate) fn multiline(&self) -> bool {
        self.style() & MULTILINE != 0
    }

    fn send(&self, message: u32, first: usize, second: isize) -> Result<usize> {
        let mut result = 0;
        let received = unsafe {
            SendMessageTimeoutW(
                self.window,
                message,
                WPARAM(first),
                LPARAM(second),
                SMTO_ABORTIFHUNG,
                1000,
                Some(&mut result),
            )
        };
        if received.0 == 0 {
            return Err(Error::Unavailable);
        }
        Ok(result)
    }

    pub(crate) fn text(&self) -> Result<String> {
        self.check()?;
        if self.password() {
            return Err(Error::Protected);
        }
        let count = self.send(WM_GETTEXTLENGTH, 0, 0)?;
        if count > MAX_TEXT {
            return Err(Error::Unsupported);
        }
        let mut text: Vec<u16> = vec![0; count + 1];
        let actual = self.send(WM_GETTEXT, text.len(), text.as_mut_ptr() as isize)?;
        if actual != count {
            return Err(Error::Stale);
        }
        String::from_utf16(&text[..count]).map_err(|_| Error::Unsupported)
    }

    pub(crate) fn selection(&self) -> Result<Range<usize>> {
        self.check()?;
        if self.password() {
            return Err(Error::Protected);
        }
        let (mut start, mut end) = (0u32, 0u32);
        self.send(
            GET_SELECTION,
            &mut start as *mut u32 as usize,
            &mut end as *mut u32 as isize,
        )?;
        Ok(start as usize..end as usize)
    }

    pub(crate) fn replace(
        &self,
        range: Range<usize>,
        original: &str,
        replacement: &str,
        before: HWND,
        can_write: impl Fn() -> Result<()>,
    ) -> Result<()> {
        can_write()?;
        if self.read_only() || self.text()? != original || foreground() != before {
            return Err(Error::Stale);
        }
        can_write()?;
        self.send(SET_SELECTION, range.start, range.end as isize)?;
        if self.selection()? != range || self.text()? != original || foreground() != before {
            return Err(Error::Stale);
        }
        self.check()?;
        if self.read_only() || self.password() {
            return Err(Error::Protected);
        }
        let text: Vec<u16> = replacement.encode_utf16().chain([0]).collect();
        can_write()?;
        self.send(REPLACE_SELECTION, 1, text.as_ptr() as isize)
            .map(|_| ())
            .map_err(|_| Error::WriteUnknown)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows::{
        core::w,
        Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, ES_AUTOVSCROLL, WINDOW_EX_STYLE, WINDOW_STYLE, WM_UNDO,
            WS_CHILD, WS_POPUP,
        },
    };

    #[test]
    fn native_range_write_checks_original_text_and_preserves_undo() {
        struct Fixture(HWND);
        impl Drop for Fixture {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) }.unwrap();
            }
        }
        let parent = Fixture(
            unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("Static"),
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    320,
                    120,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .unwrap(),
        );
        // Match the multiline auto-scroll style of the previous WinForms fixture.
        let fixture = Fixture(
            unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("Edit"),
                    w!("Intro.\r\nBad grammar.\r\nKeep."),
                    WS_CHILD | WINDOW_STYLE((MULTILINE | ES_AUTOVSCROLL) as u32),
                    0,
                    0,
                    320,
                    120,
                    Some(parent.0),
                    None,
                    None,
                    None,
                )
            }
            .unwrap(),
        );
        let edit = Edit::new(fixture.0).unwrap();
        let parent_identity = Window {
            handle: parent.0.0 as isize,
            pid: process::id(),
            born: 0,
        };
        assert_eq!(edit.handle_in(&parent_identity), Some(fixture.0));
        assert_eq!(
            edit.handle_in(&Window {
                handle: fixture.0.0 as isize,
                ..parent_identity
            }),
            None
        );
        let original = "Intro.\r\nBad grammar.\r\nKeep.";
        let range = 8..20;
        assert_eq!(edit.text().unwrap(), original);
        edit.send(SET_SELECTION, range.start, range.end as isize)
            .unwrap();
        assert_eq!(edit.selection().unwrap(), range);
        assert_eq!(
            edit.replace(
                range.clone(),
                "Stale draft.",
                "Improved.",
                foreground(),
                || Ok(())
            ),
            Err(Error::Stale)
        );
        assert_eq!(
            edit.replace(range.clone(), original, "Improved.", foreground(), || Err(
                Error::Stale
            )),
            Err(Error::Stale)
        );
        assert_eq!(edit.text().unwrap(), original);
        edit.replace(range, original, "Improved.", foreground(), || Ok(()))
            .unwrap();
        assert_eq!(edit.text().unwrap(), "Intro.\r\nImproved.\r\nKeep.");
        assert_ne!(edit.send(WM_UNDO, 0, 0).unwrap(), 0);
        assert_eq!(edit.text().unwrap(), original);
    }

    pub(crate) fn assert_copy_only_capture_is_rejected(
        session: &crate::Session,
        method: crate::control::Method,
    ) {
        use crate::{Capture, Identity};
        use std::sync::atomic::AtomicBool;

        let capture = Capture {
            identity: Identity {
                window: Window {
                    handle: 0,
                    pid: 0,
                    born: 0,
                },
                path: Vec::new(),
                native_edit: None,
                context: [0; 32],
                method,
            },
            text: "Synthetic draft.".into(),
            selection: None,
            bounds: (0.0, 0.0, 0.0),
        };
        assert!(matches!(
            session.apply(
                &capture,
                0..capture.text.len(),
                "Suggested draft.",
                None,
                &AtomicBool::new(false)
            ),
            Err(Error::Unsupported)
        ));
    }
}
