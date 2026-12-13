use crate::review::MAX_DRAFT_BYTES;
use image::{codecs::bmp::BmpDecoder, DynamicImage, ImageDecoder, ImageFormat};
use std::{
    io::Cursor,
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
                GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
                RemoveClipboardFormatListener,
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{CF_DIB, CF_DIBV5, CF_UNICODETEXT},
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
        let posted_at = self.update.filter(|(previous, _)| *previous == sequence)
            .map_or(posted_at, |(_, previous)| previous.max(posted_at));
        self.update = Some((sequence, posted_at));
        if self.ignored != Some(sequence) {
            self.ignored = None;
        }
    }

    fn eligible(&self, sequence: u32, pressed_at: u64) -> bool {
        self.age(sequence, pressed_at).is_some_and(|age| age <= FRESH_MILLIS)
    }

    fn age(&self, sequence: u32, pressed_at: u64) -> Option<u64> {
        let (observed, posted_at) = self.update?;
        (sequence != 0 && sequence == observed && self.ignored != Some(sequence))
            .then(|| pressed_at.checked_sub(posted_at))
            .flatten()
    }
}

static RECENT: Mutex<Recent> = Mutex::new(Recent {
    update: None,
    ignored: None,
});

// The host creates and stops this message-only window on its event-loop thread.
pub struct Listener(isize);

impl Listener {
    pub(crate) fn owner(&self) -> HWND {
        self.0 as HWND
    }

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

pub(crate) fn ignore_copied_suggestion() {
    let sequence = unsafe { GetClipboardSequenceNumber() };
    if let Ok(mut recent) = RECENT.lock() {
        recent.ignored = Some(sequence);
    }
}

pub(crate) fn observe_user_copy() {
    let sequence = unsafe { GetClipboardSequenceNumber() };
    if let Ok(mut recent) = RECENT.lock() {
        recent.ignored = None;
        recent.observe(sequence, unsafe { GetTickCount64() });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    Unavailable,
    NoText,
    TooLarge,
    Changed,
}

#[derive(Clone, Copy)]
pub struct ReadSource {
    pressed_at: u64,
    sequence: u32,
    copy_age: Option<u64>,
}

impl ReadSource {
    pub fn at_shortcut() -> Self {
        let pressed_at = unsafe { GetTickCount64() };
        let sequence = unsafe { GetClipboardSequenceNumber() };
        let copy_age = RECENT.lock().ok().and_then(|recent| recent.age(sequence, pressed_at));
        Self {
            pressed_at,
            sequence,
            copy_age,
        }
    }

    pub fn copy_age(self) -> Option<u64> { self.copy_age }

    fn open_snapshot(self) -> Result<Open, ReadError> {
        let open = Open::acquire()?;
        if self.sequence == 0 || unsafe { GetClipboardSequenceNumber() } != self.sequence {
            return Err(ReadError::Changed);
        }
        Ok(open)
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
    {
        let recent = RECENT.lock().map_err(|_| ReadError::Unavailable)?;
        if !recent.eligible(source.sequence, source.pressed_at) {
            return Err(ReadError::NoText);
        }
    }
    read_current_text(source)
}

pub fn read_current_text(source: ReadSource) -> Result<String, ReadError> {
    let _open = source.open_snapshot()?;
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

pub fn read_image(source: ReadSource, limit: usize) -> Result<Option<Vec<u8>>, ReadError> {
    let (bytes, bitmap) = {
        let _open = source.open_snapshot()?;
        let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
        let Some(format) = [png, u32::from(CF_DIBV5), u32::from(CF_DIB)]
            .into_iter()
            .find(|format| *format != 0 && unsafe { IsClipboardFormatAvailable(*format) } != 0)
        else {
            return Ok(None);
        };
        let handle = unsafe { GetClipboardData(format) };
        if handle.is_null() {
            return Err(ReadError::Unavailable);
        }
        let len = unsafe { GlobalSize(handle) };
        if len == 0 || len > limit {
            return Err(ReadError::TooLarge);
        }
        let data = unsafe { GlobalLock(handle) }.cast::<u8>();
        if data.is_null() {
            return Err(ReadError::Unavailable);
        }
        let _locked = Locked(handle);
        (unsafe { slice::from_raw_parts(data, len).to_vec() }, format != png)
    };
    if bitmap {
        bitmap_as_png(bytes, limit).map(Some)
    } else {
        Ok(Some(bytes))
    }
}

fn bitmap_as_png(bytes: Vec<u8>, limit: usize) -> Result<Vec<u8>, ReadError> {
    let decoder = BmpDecoder::new_without_file_header(Cursor::new(bytes)).map_err(|_| ReadError::Unavailable)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > 16 * 1024 * 1024 {
        return Err(ReadError::TooLarge);
    }
    let image = DynamicImage::from_decoder(decoder).map_err(|_| ReadError::Unavailable)?;
    let mut output = Cursor::new(Vec::new());
    image.write_to(&mut output, ImageFormat::Png).map_err(|_| ReadError::Unavailable)?;
    let png = output.into_inner();
    (png.len() <= limit).then_some(png).ok_or(ReadError::TooLarge)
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

    #[test]
    fn converts_clipboard_dib_bytes_to_png() {
        let mut dib = vec![0u8; 44];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1u32.to_le_bytes());
        dib[8..12].copy_from_slice(&1u32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        dib[40..43].copy_from_slice(&[0x01, 0x02, 0xff]);
        let png = bitmap_as_png(dib, 4096).unwrap();
        let pixel = image::load_from_memory(&png).unwrap().into_rgb8();
        assert_eq!(pixel.get_pixel(0, 0).0, [0xff, 0x02, 0x01]);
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
