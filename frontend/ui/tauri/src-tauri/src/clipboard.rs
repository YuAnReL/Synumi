use crate::review::MAX_DRAFT_BYTES;
use std::{
    mem::size_of,
    ptr, slice,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    w,
    Win32::{
        Foundation::{HGLOBAL, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            DataExchange::{
                AddClipboardFormatListener, CloseClipboard, GetClipboardData,
                GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
                RemoveClipboardFormatListener,
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::CF_UNICODETEXT,
            SystemInformation::GetTickCount64,
        },
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, GetMessageTime, HWND_MESSAGE, WM_CLIPBOARDUPDATE,
            },
        },
    },
};

const FRESH_MILLIS: u64 = 15_000;
const OPEN_RETRY_BUDGET: Duration = Duration::from_millis(150);
const OPEN_RETRY_INTERVAL: Duration = Duration::from_millis(20);

struct Recent {
    update: Option<(u32, u64)>,
    ignored: Option<u32>,
}

impl Recent {
    fn observe(&mut self, sequence: u32, posted_at: u64) {
        self.update = Some((sequence, posted_at));
        if self.ignored != Some(sequence) {
            self.ignored = None;
        }
    }

    fn eligible(&self, sequence: u32, now: u64) -> bool {
        self.update.is_some_and(|(observed, posted_at)| {
            sequence == observed
                && self.can_preview(sequence)
                && now
                    .checked_sub(posted_at)
                    .is_some_and(|age| age <= FRESH_MILLIS)
        })
    }

    fn can_preview(&self, sequence: u32) -> bool {
        sequence != 0 && self.ignored != Some(sequence)
    }
}

static RECENT: Mutex<Recent> = Mutex::new(Recent {
    update: None,
    ignored: None,
});

// The host creates and stops this message-only window on its event-loop thread.
pub struct Listener(isize);

impl Listener {
    pub fn start() -> Option<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if hwnd.is_null() {
            return None;
        }
        let listener = Self(hwnd as isize);
        if unsafe { SetWindowSubclass(hwnd, Some(clipboard_message), 0, 0) } == 0
            || unsafe { AddClipboardFormatListener(hwnd) } == 0
        {
            listener.stop();
            return None;
        }
        Some(listener)
    }

    pub fn stop(&self) {
        let hwnd = self.0 as HWND;
        unsafe {
            RemoveClipboardFormatListener(hwnd);
            RemoveWindowSubclass(hwnd, Some(clipboard_message), 0);
            DestroyWindow(hwnd);
        }
    }
}

unsafe extern "system" fn clipboard_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_CLIPBOARDUPDATE {
        if let Ok(mut recent) = RECENT.lock() {
            let now = unsafe { GetTickCount64() };
            // Message times use the low 32 bits of the system uptime.
            let age = (now as u32).wrapping_sub(unsafe { GetMessageTime() } as u32);
            recent.observe(
                unsafe { GetClipboardSequenceNumber() },
                now.saturating_sub(u64::from(age)),
            );
        }
        return 0;
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

pub fn recent_sequence() -> Option<u32> {
    let sequence = unsafe { GetClipboardSequenceNumber() };
    let now = unsafe { GetTickCount64() };
    RECENT
        .lock()
        .ok()?
        .eligible(sequence, now)
        .then_some(sequence)
}

pub fn ignore_copied_suggestion() {
    let sequence = unsafe { GetClipboardSequenceNumber() };
    if let Ok(mut recent) = RECENT.lock() {
        recent.ignored = Some(sequence);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    Unavailable,
    NoText,
    TooLarge,
}

pub enum ReadSource {
    Tray,
    Recent(u32),
    CaptureFallback,
}

impl ReadSource {
    fn accepts(&self, recent: &Recent, sequence: u32) -> bool {
        match self {
            Self::Tray => true,
            Self::Recent(expected) => sequence == *expected && recent.can_preview(sequence),
            Self::CaptureFallback => recent.can_preview(sequence),
        }
    }
}

struct Open;

impl Open {
    fn acquire() -> Result<Self, ReadError> {
        let deadline = Instant::now() + OPEN_RETRY_BUDGET;
        loop {
            if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
                return Ok(Self);
            }
            if Instant::now() >= deadline {
                return Err(ReadError::Unavailable);
            }
            thread::sleep(OPEN_RETRY_INTERVAL);
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

struct Locked(HGLOBAL);

impl Drop for Locked {
    fn drop(&mut self) {
        unsafe { GlobalUnlock(self.0) };
    }
}

pub fn read_text(source: ReadSource) -> Result<String, ReadError> {
    let _open = Open::acquire()?;
    if !matches!(source, ReadSource::Tray) {
        let sequence = unsafe { GetClipboardSequenceNumber() };
        let recent = RECENT.lock().map_err(|_| ReadError::Unavailable)?;
        if !source.accepts(&recent, sequence) {
            return Err(ReadError::Unavailable);
        }
    }
    let format = u32::from(CF_UNICODETEXT);
    if unsafe { IsClipboardFormatAvailable(format) } == 0 {
        return Err(ReadError::NoText);
    }
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return Err(ReadError::Unavailable);
    }
    let units = unsafe { GlobalSize(handle) } / size_of::<u16>();
    let data = unsafe { GlobalLock(handle) }.cast::<u16>();
    if data.is_null() {
        return Err(ReadError::Unavailable);
    }
    let _locked = Locked(handle);
    // UTF-8 uses at least as many bytes as valid UTF-16 uses code units.
    let bounded = unsafe { slice::from_raw_parts(data, units.min(MAX_DRAFT_BYTES + 1)) };
    decode(bounded)
}

fn decode(units: &[u16]) -> Result<String, ReadError> {
    let end = units.iter().position(|unit| *unit == 0).ok_or({
        if units.len() > MAX_DRAFT_BYTES {
            ReadError::TooLarge
        } else {
            ReadError::Unavailable
        }
    })?;
    let text = String::from_utf16(&units[..end]).map_err(|_| ReadError::Unavailable)?;
    if text.len() > MAX_DRAFT_BYTES {
        Err(ReadError::TooLarge)
    } else if text.trim().is_empty() {
        Err(ReadError::NoText)
    } else {
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_bounded_terminated_plain_text() {
        let original = "I has a question.\r\n你好 😀";
        let mut units: Vec<_> = original.encode_utf16().collect();
        units.extend([0, 0xd800]);
        assert_eq!(decode(&units), Ok(original.into()));
        assert_eq!(decode(&[32, 0]), Err(ReadError::NoText));
        assert_eq!(decode(&[65]), Err(ReadError::Unavailable));
        assert_eq!(decode(&[0xd800, 0]), Err(ReadError::Unavailable));
        assert_eq!(
            decode(&vec![65; MAX_DRAFT_BYTES + 1]),
            Err(ReadError::TooLarge)
        );
        let mut multibyte = vec![0x4e00; MAX_DRAFT_BYTES / 3 + 1];
        multibyte.push(0);
        assert_eq!(decode(&multibyte), Err(ReadError::TooLarge));
    }
}
#[test]
fn shortcut_requires_a_current_recent_notification() {
    let mut recent = Recent {
        update: None,
        ignored: None,
    };
    assert!(!recent.eligible(4, 20_000));
    recent.observe(4, 20_000);
    assert!(recent.eligible(4, 20_000));
    assert!(recent.eligible(4, 35_000));
    assert!(!recent.eligible(4, 35_001));
    assert!(!recent.eligible(4, 19_999));
    assert!(!recent.eligible(5, 20_100));
    recent.observe(0, 20_100);
    assert!(!recent.eligible(0, 20_101));
}

#[test]
fn copying_a_suggestion_does_not_reopen_it_as_a_draft() {
    let mut recent = Recent {
        update: None,
        ignored: Some(5),
    };
    recent.observe(5, 20_000);
    assert!(!recent.eligible(5, 20_001));
    recent.observe(6, 20_001);
    assert!(recent.eligible(6, 20_002));
}

#[test]
fn fallback_accepts_unknown_and_old_text_versions_but_skips_the_last_suggestion() {
    let mut recent = Recent {
        update: None,
        ignored: Some(8),
    };
    assert!(!recent.eligible(7, 20_000));
    assert!(ReadSource::CaptureFallback.accepts(&recent, 7));
    assert!(!ReadSource::Recent(6).accepts(&recent, 7));
    assert!(!ReadSource::CaptureFallback.accepts(&recent, 8));
    assert!(ReadSource::Tray.accepts(&recent, 8));
    assert!(!ReadSource::CaptureFallback.accepts(&recent, 0));
    recent.observe(9, 20_000);
    assert!(!recent.eligible(9, 35_001));
    assert!(ReadSource::CaptureFallback.accepts(&recent, 9));
}
