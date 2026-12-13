#![cfg(windows)]
#![allow(non_upper_case_globals)] // Preserve the Windows SDK constant names in patterns.

mod context;
mod control;
mod native;
pub mod screenshot;
mod terminal;

use control::{Method, State};
use native::{foreground, Window};
use sha2::{Digest, Sha256};
use std::{
    ops::Range,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use windows::{
    core::{IUnknown, Interface},
    Win32::{
        Foundation::HWND,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        UI::{Accessibility::*, WindowsAndMessaging::SetForegroundWindow},
    },
};

const MAX_TEXT: usize = 128 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Unavailable,
    Stale,
    Protected,
    Unsupported,
    WriteUnknown,
}

impl From<windows::core::Error> for Error {
    fn from(_: windows::core::Error) -> Self {
        Self::Unavailable
    }
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Native,
    Uia,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub range: Range<usize>,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    window: Window,
    path: Vec<Vec<i32>>,
    native_edit: Option<isize>,
    context: [u8; 32],
    method: Method,
}

pub struct Capture {
    pub identity: Identity,
    pub text: String,
    pub selection: Option<Selection>,
    pub bounds: (f64, f64, f64),
}

impl Capture {
    pub fn hwnd(&self) -> isize {
        self.identity.window.handle
    }

    pub fn copy_only(&self) -> bool {
        matches!(self.identity.method, Method::Preview | Method::TerminalSelection)
    }
}

pub fn text_boundary(text: &str, offset: usize) -> bool {
    text.is_char_boundary(offset)
        && !(offset > 0 && offset < text.len() && &text.as_bytes()[offset - 1..=offset] == b"\r\n")
}

fn utf16_boundary(text: &str, offset: usize) -> Option<usize> {
    let mut length = 0;
    for (position, character) in text.char_indices() {
        if length == offset {
            return text_boundary(text, position).then_some(position);
        }
        if length > offset {
            return None;
        }
        length += character.len_utf16();
    }
    (length == offset).then_some(text.len())
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct Session {
    uia: IUIAutomation,
    walker: IUIAutomationTreeWalker,
    _apartment: Apartment,
}

impl Session {
    fn open() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }?;
        let apartment = Apartment;
        let uia: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }?;
        let settings = uia.cast::<IUIAutomation2>()?;
        unsafe {
            settings.SetConnectionTimeout(2000)?;
            settings.SetTransactionTimeout(2500)?;
        }
        let walker = unsafe { uia.ControlViewWalker() }?;
        Ok(Self {
            uia,
            walker,
            _apartment: apartment,
        })
    }

    fn capture(&self, original: isize, cancelled: &AtomicBool) -> Result<Capture> {
        let focused = foreground();
        if focused.0 as isize != original {
            return Err(Error::Stale);
        }
        let window = Window::identify(focused)?;
        let handle = window.hwnd();
        let windows_terminal = window.is_windows_terminal();
        let mut accessible = std::ptr::null_mut();
        // Opening the MSAA client object also asks Chromium to publish accessibility.
        let warm = unsafe {
            AccessibleObjectFromWindow(handle, (-4i32) as u32, &IAccessible::IID, &mut accessible)
        };
        let _accessible = if warm.is_ok() && !accessible.is_null() {
            Some(unsafe { IUnknown::from_raw(accessible) })
        } else {
            None
        };
        let root = unsafe { self.uia.ElementFromHandle(handle) }?;
        let deadline = Instant::now() + Duration::from_millis(750);
        let (element, terminal_selection, native_edit) = loop {
            available(cancelled)?;
            if foreground() != handle {
                return Err(Error::Stale);
            }
            if let Ok(element) = unsafe { self.uia.GetFocusedElement() } {
                let kind = unsafe { element.CurrentControlType() }?;
                let native = native::Edit::new(unsafe { element.CurrentNativeWindowHandle() }?);
                let terminal_selection = windows_terminal && kind == UIA_TextControlTypeId;
                if unsafe { element.CurrentHasKeyboardFocus() }?.as_bool()
                    && (terminal_selection || control::text_input_kind(kind) || native.is_some())
                {
                    let native_edit = native
                        .and_then(|edit| edit.handle_in(&window))
                        .map(|handle| handle.0 as isize);
                    break (element, terminal_selection, native_edit);
                }
            }
            if Instant::now() >= deadline {
                return Err(Error::Unsupported);
            }
            thread::sleep(Duration::from_millis(25));
        };
        let path = context::path(&self.uia, &self.walker, &root, &element)?;
        let ids = path.iter().map(context::id).collect::<Result<Vec<_>>>()?;
        let (text, selection, method, hash) = if terminal_selection {
            let raw = terminal::read_selection(&element, window.pid)?;
            let hash = Sha256::digest(raw.as_bytes()).into();
            let text = terminal::remove_padding(raw);
            let selection = Selection {
                range: 0..text.len(),
                source: Source::Uia,
            };
            (text, Some(selection), Method::TerminalSelection, hash)
        } else {
            let state = control::read(&self.uia, &self.walker, &element, true)?;
            let selection = state.selection()?;
            let hash = context::hash(&self.uia, &path, &ids, native_edit.is_some())?;
            (state.text, selection, state.writer.method(), hash)
        };
        let rect = unsafe { element.CurrentBoundingRectangle() }?;
        if rect.right <= rect.left || rect.bottom <= rect.top {
            return Err(Error::Unsupported);
        }
        if terminal_selection {
            self.check_focus(handle, &element)?;
        } else if foreground() != handle || !unsafe { element.CurrentHasKeyboardFocus() }?.as_bool() {
            return Err(Error::Stale);
        }
        available(cancelled)?;
        Ok(Capture {
            identity: Identity {
                window,
                path: ids,
                native_edit,
                context: hash,
                method,
            },
            selection,
            text,
            bounds: (
                f64::from(rect.left),
                f64::from(rect.top),
                f64::from(rect.right) - f64::from(rect.left),
            ),
        })
    }

    fn resolve_capture(
        &self,
        snapshot: &Capture,
        companion: Option<isize>,
    ) -> Result<(HWND, Vec<IUIAutomationElement>)> {
        let identity = &snapshot.identity;
        let window = &identity.window;
        if Window::identify(window.hwnd())? != *window {
            return Err(Error::Stale);
        }
        let before = window.foreground(companion)?;
        let root = unsafe { self.uia.ElementFromHandle(window.hwnd()) }?;
        let path = if let Some(handle) = identity.native_edit {
            // Some native EDIT controls are visible to UIA as the focused control
            // but omitted from their parent's control-view child enumeration.
            let handle = native::Edit::new(HWND(handle as _))
                .and_then(|edit| edit.handle_in(window))
                .ok_or(Error::Stale)?;
            let element = unsafe { self.uia.ElementFromHandle(handle) }?;
            let path = context::path(&self.uia, &self.walker, &root, &element)?;
            let ids = path.iter().map(context::id).collect::<Result<Vec<_>>>()?;
            if ids != identity.path {
                return Err(Error::Stale);
            }
            path
        } else {
            context::resolve(&self.walker, root, &identity.path)?
        };
        Ok((before, path))
    }

    fn verify(&self, snapshot: &Capture, companion: Option<isize>) -> Result<()> {
        if snapshot.identity.method != Method::TerminalSelection {
            self.checked_state(snapshot, companion)?;
            return Ok(());
        }
        let (_, path) = self.resolve_capture(snapshot, companion)?;
        let element = path.last().ok_or(Error::Stale)?;
        let window = &snapshot.identity.window;
        let raw = terminal::read_selection(element, window.pid)?;
        let hash: [u8; 32] = Sha256::digest(raw.as_bytes()).into();
        if hash != snapshot.identity.context {
            return Err(Error::Stale);
        }
        if window.foreground(companion)? == window.hwnd() {
            self.check_focus(window.hwnd(), element)?;
        }
        Ok(())
    }

    fn checked_state(
        &self,
        snapshot: &Capture,
        companion: Option<isize>,
    ) -> Result<(IUIAutomationElement, State)> {
        let identity = &snapshot.identity;
        let window = &identity.window;
        let (before, path) = self.resolve_capture(snapshot, companion)?;
        let element = path.last().ok_or(Error::Stale)?;
        let state = control::read(&self.uia, &self.walker, element, snapshot.copy_only())?;
        if state.writer.method() != identity.method
            || state.text != snapshot.text
            || ((before == window.hwnd() || snapshot.copy_only())
                && state.selection()? != snapshot.selection)
            || context::hash(&self.uia, &path, &identity.path, identity.native_edit.is_some())?
                != identity.context
        {
            return Err(Error::Stale);
        }
        if window.foreground(companion)? == window.hwnd() {
            self.check_focus(window.hwnd(), element)?;
        }
        Ok((element.clone(), state))
    }

    fn check_focus(&self, target: HWND, element: &IUIAutomationElement) -> Result<()> {
        let focused = unsafe { self.uia.GetFocusedElement() }?;
        if foreground() != target
            || !unsafe { self.uia.CompareElements(&focused, element) }?.as_bool()
        {
            return Err(Error::Stale);
        }
        Ok(())
    }

    fn apply(
        &self,
        snapshot: &Capture,
        range: Range<usize>,
        replacement: &str,
        companion: Option<isize>,
        cancelled: &AtomicBool,
    ) -> Result<Applied> {
        if snapshot.copy_only()
            || !control::limited(replacement)
            || replacement.trim().is_empty()
            || range.start >= range.end
            || !text_boundary(&snapshot.text, range.start)
            || !text_boundary(&snapshot.text, range.end)
        {
            return Err(Error::Unsupported);
        }
        let window = &snapshot.identity.window;
        let before = window.foreground(companion)?;
        let (element, state) = self.checked_state(snapshot, companion)?;
        let selected = snapshot.selection.as_ref();
        let native_range = selected.is_some_and(|selection| selection.source == Source::Native);
        let native_writer = state
            .native
            .as_ref()
            .filter(|_| native_range || state.writer.method() == Method::Native);
        let replacement = if native_writer.is_some_and(native::Edit::multiline) {
            multiline(replacement)
        } else {
            replacement.to_owned()
        };
        let prefix = &state.text[..range.start];
        let suffix = &state.text[range.end..];
        let updated = [prefix, &replacement, suffix].concat();
        if !control::limited(&updated) {
            return Err(Error::Unsupported);
        }
        let fresh = control::read(&self.uia, &self.walker, &element, false)?;
        if fresh.text != state.text || fresh.writer.method() != state.writer.method() {
            return Err(Error::Stale);
        }
        if before == window.hwnd() {
            self.check_focus(before, &element)?;
            if fresh.selection()? != snapshot.selection {
                return Err(Error::Stale);
            }
        }
        let can_write = || {
            available(cancelled)?;
            if foreground() != before || Window::identify(window.hwnd())? != *window {
                return Err(Error::Stale);
            }
            if before == window.hwnd() {
                self.check_focus(before, &element)?;
            }
            available(cancelled)?;
            Ok(())
        };
        can_write()?;
        let changed = replacement != state.text[range.clone()];
        if changed {
            if let Some(native) = fresh
                .native
                .as_ref()
                .filter(|_| native_range || fresh.writer.method() == Method::Native)
            {
                let start = prefix.encode_utf16().count();
                let end = start + state.text[range.clone()].encode_utf16().count();
                native.replace(start..end, &fresh.text, &replacement, before, can_write)?;
            } else {
                fresh.writer.set(&updated)?;
            }
        }
        let mut confirmed = false;
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            if control::read(&self.uia, &self.walker, &element, false).is_ok_and(|readback| {
                readback.writer.method() == fresh.writer.method() && readback.text == updated
            }) {
                confirmed = true;
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        if !confirmed {
            return Err(if changed {
                Error::WriteUnknown
            } else {
                Error::Stale
            });
        }
        let position = range.start + replacement.len();
        let current = foreground();
        if available(cancelled).is_ok() && (current == before || current == window.hwnd()) {
            unsafe {
                let _ = SetForegroundWindow(window.hwnd());
                let _ = element.SetFocus();
            }
            if changed && selected.is_some_and(|selection| selection.source == Source::Uia) {
                let _ = control::restore_caret(&element, &updated, position);
            }
        }
        Ok(Applied {
            prefix: selected.map(|_| updated[..position].to_owned()),
        })
    }
}

pub struct Applied {
    pub prefix: Option<String>,
}

fn multiline(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut last = '\0';
    for character in text.chars() {
        if character == '\n' && last != '\r' {
            result.push('\r');
        }
        result.push(character);
        last = character;
    }
    result
}

fn available(cancelled: &AtomicBool) -> Result<()> {
    if cancelled.load(Ordering::Acquire) {
        Err(Error::Stale)
    } else {
        Ok(())
    }
}

struct Cancel(Arc<AtomicBool>);

impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

type Job = Box<dyn FnOnce(&Session) + Send>;

pub struct Connector {
    jobs: mpsc::SyncSender<Job>,
}

impl Connector {
    pub fn new() -> Result<Self> {
        let (jobs, requests) = mpsc::sync_channel::<Job>(2);
        thread::Builder::new()
            .name("synumi-windows-input".into())
            .spawn(move || {
                if let Ok(session) = Session::open() {
                    while let Ok(request) = requests.recv() {
                        request(&session);
                    }
                }
            })
            .map_err(|_| Error::Unavailable)?;
        Ok(Self { jobs })
    }

    async fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Session, &AtomicBool) -> Result<T> + Send + 'static,
        timeout: Error,
    ) -> Result<T> {
        let (reply, response) = oneshot::channel();
        let cancel = Cancel(Arc::new(AtomicBool::new(false)));
        let cancelled = Arc::clone(&cancel.0);
        let deadline = Instant::now() + TIMEOUT;
        self.jobs
            .try_send(Box::new(move |session| {
                if Instant::now() >= deadline || available(&cancelled).is_err() {
                    return;
                }
                let _ = reply.send(operation(session, &cancelled));
            }))
            .map_err(|_| Error::Unavailable)?;
        tokio::time::timeout(TIMEOUT, response)
            .await
            .map_err(|_| timeout)?
            .map_err(|_| Error::Unavailable)?
    }

    pub async fn capture(&self, original: isize) -> Result<Capture> {
        self.run(
            move |session, cancel| session.capture(original, cancel),
            Error::Unavailable,
        )
        .await
    }

    pub async fn verify(&self, snapshot: Arc<Capture>, companion: Option<isize>) -> Result<()> {
        self.run(
            move |session, cancel| {
                session.verify(&snapshot, companion)?;
                available(cancel)
            },
            Error::Unavailable,
        )
        .await
    }

    pub async fn apply(
        &self,
        snapshot: Arc<Capture>,
        range: Range<usize>,
        replacement: String,
        companion: Option<isize>,
    ) -> Result<Applied> {
        self.run(
            move |session, cancel| session.apply(&snapshot, range, &replacement, companion, cancel),
            Error::WriteUnknown,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_automation_checks_capture_and_writeback_guards() {
        thread::spawn(|| {
            let session = Session::open().unwrap();
            assert!(unsafe { session.uia.CreateTrueCondition() }.is_ok());
            let cancelled = AtomicBool::new(false);
            assert!(matches!(
                session.capture(isize::MAX, &cancelled),
                Err(Error::Stale)
            ));
            for method in [Method::Preview, Method::TerminalSelection] {
                native::tests::assert_copy_only_capture_is_rejected(&session, method);
            }
        })
        .join()
        .unwrap();
    }

    #[test]
    fn utf16_selection_never_splits_emoji_or_crlf() {
        let text = "a\u{1f642}\r\nb";
        assert_eq!(utf16_boundary(text, 1), Some(1));
        assert_eq!(utf16_boundary(text, 2), None);
        assert_eq!(utf16_boundary(text, 3), Some(5));
        assert_eq!(utf16_boundary(text, 4), None);
        assert_eq!(utf16_boundary(text, 5), Some(7));
        assert_eq!(utf16_boundary(text, 7), None);
    }

    #[test]
    fn normalizes_native_multiline_paste_once() {
        assert_eq!(multiline("a\nb\r\nc"), "a\r\nb\r\nc");
    }
}
