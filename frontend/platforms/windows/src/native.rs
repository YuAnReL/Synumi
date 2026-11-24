use crate::{Error, Result, MAX_TEXT};
use std::{ops::Range, process};
use windows::Win32::{
    Foundation::{CloseHandle, FILETIME, HWND, LPARAM, WPARAM},
    System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    UI::WindowsAndMessaging::{
        GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowThreadProcessId,
        IsWindow, IsWindowUnicode, SendMessageTimeoutW, GA_ROOT, GWL_STYLE, SMTO_ABORTIFHUNG,
        WM_GETTEXT, WM_GETTEXTLENGTH,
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
