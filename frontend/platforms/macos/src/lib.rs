#![cfg(target_os = "macos")]

pub mod system;
pub mod screenshot;

use std::{
    ffi::c_void,
    ops::Range,
    ptr::{self, NonNull},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use system::{Bounds, Bytes, NativeBounds};

const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Unavailable,
    Stale,
    Unsupported,
    WriteUnknown,
    Protected,
}

impl Error {
    fn check(status: i32) -> Result<(), Self> {
        match status {
            0 => Ok(()),
            2 => Err(Self::Stale),
            3 => Err(Self::Unsupported),
            4 => Err(Self::WriteUnknown),
            5 => Err(Self::Protected),
            _ => Err(Self::Unavailable),
        }
    }
}

extern "C" {
    fn wr_input_capture(
        original: isize,
        capture: *mut *mut c_void,
        text: *mut Bytes,
        location: *mut usize,
        length: *mut usize,
        has_selection: *mut bool,
        copy_only: *mut bool,
        bounds: *mut NativeBounds,
        has_bounds: *mut bool,
    ) -> i32;
    fn wr_input_release(capture: *mut c_void);
    fn wr_input_equal(first: *const c_void, second: *const c_void) -> bool;
    fn wr_input_verify(capture: *const c_void, companion: isize) -> i32;
    fn wr_input_apply(
        capture: *const c_void,
        companion: isize,
        start: usize,
        length: usize,
        text: *const u8,
        text_length: usize,
        cancelled: extern "C" fn(*const AtomicBool) -> bool,
        cancel: *const AtomicBool,
    ) -> i32;
}

struct NativeCapture(NonNull<c_void>);

// The native snapshot is immutable and retains its AX objects until the last Rust owner drops.
unsafe impl Send for NativeCapture {}
unsafe impl Sync for NativeCapture {}

impl Drop for NativeCapture {
    fn drop(&mut self) {
        unsafe { wr_input_release(self.0.as_ptr()) };
    }
}

#[derive(Clone)]
pub struct Identity(Arc<NativeCapture>);

impl PartialEq for Identity {
    fn eq(&self, other: &Self) -> bool {
        unsafe { wr_input_equal(self.raw(), other.raw()) }
    }
}

impl Identity {
    fn raw(&self) -> *const c_void {
        self.0 .0.as_ptr()
    }
}

pub struct Selection {
    pub range: Range<usize>,
}

pub struct Capture {
    pub identity: Identity,
    pub text: String,
    pub selection: Option<Selection>,
    pub bounds: Option<Bounds>,
    pub origin: isize,
    pub copy_only: bool,
}

impl Capture {
    fn read(origin: isize) -> Result<Self, Error> {
        let mut raw = ptr::null_mut();
        let mut bytes = Bytes::default();
        let (mut location, mut length) = (0, 0);
        let (mut has_selection, mut copy_only, mut has_bounds) = (false, false, false);
        let mut bounds = NativeBounds::default();
        Error::check(unsafe {
            wr_input_capture(
                origin,
                &mut raw,
                &mut bytes,
                &mut location,
                &mut length,
                &mut has_selection,
                &mut copy_only,
                &mut bounds,
                &mut has_bounds,
            )
        })?;
        let identity = Identity(Arc::new(NativeCapture(
            NonNull::new(raw).ok_or(Error::Unavailable)?,
        )));
        let text = String::from_utf8(bytes.to_vec()).map_err(|_| Error::Unsupported)?;
        if text.contains('\0') {
            return Err(Error::Unsupported);
        }
        let selection = if has_selection {
            let start = byte_offset(&text, location).ok_or(Error::Unsupported)?;
            let end = byte_offset(
                &text,
                location.checked_add(length).ok_or(Error::Unsupported)?,
            )
            .ok_or(Error::Unsupported)?;
            Some(Selection { range: start..end })
        } else {
            None
        };
        Ok(Self {
            identity,
            text,
            selection,
            bounds: has_bounds.then(|| bounds.tuple()),
            origin,
            copy_only,
        })
    }
}

pub struct Applied {
    pub prefix: Option<String>,
}

pub fn text_boundary(text: &str, offset: usize) -> bool {
    text.is_char_boundary(offset)
        && !(offset > 0 && offset < text.len() && &text.as_bytes()[offset - 1..=offset] == b"\r\n")
}

fn byte_offset(text: &str, utf16: usize) -> Option<usize> {
    let mut count = 0;
    for (offset, character) in text.char_indices() {
        if count == utf16 {
            return text_boundary(text, offset).then_some(offset);
        }
        if count > utf16 {
            return None;
        }
        count += character.len_utf16();
    }
    (count == utf16).then_some(text.len())
}

#[derive(Default)]
pub struct Connector {
    active: Arc<Mutex<()>>,
}

struct Cancel(Arc<AtomicBool>);

impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

extern "C" fn is_cancelled(flag: *const AtomicBool) -> bool {
    unsafe { (*flag).load(Ordering::Acquire) }
}

impl Connector {
    async fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&AtomicBool) -> Result<T, Error> + Send + 'static,
        timeout: Error,
    ) -> Result<T, Error> {
        let active = self.active.clone();
        let cancelled = Cancel(Arc::new(AtomicBool::new(false)));
        let flag = cancelled.0.clone();
        let task = tokio::task::spawn_blocking(move || {
            let _guard = active.try_lock().map_err(|_| Error::Unavailable)?;
            if flag.load(Ordering::Acquire) {
                return Err(Error::Stale);
            }
            operation(&flag)
        });
        tokio::time::timeout(TIMEOUT, task)
            .await
            .map_err(|_| timeout)?
            .map_err(|_| Error::Unavailable)?
    }

    pub async fn capture(&self, origin: isize) -> Result<Capture, Error> {
        self.run(move |_| Capture::read(origin), Error::Unavailable)
            .await
    }

    pub async fn verify(
        &self,
        capture: Arc<Capture>,
        companion: Option<isize>,
    ) -> Result<(), Error> {
        self.run(
            move |_| {
                Error::check(unsafe {
                    wr_input_verify(capture.identity.raw(), companion.unwrap_or(0))
                })
            },
            Error::Unavailable,
        )
        .await
    }

    pub async fn apply(
        &self,
        capture: Arc<Capture>,
        range: Range<usize>,
        replacement: String,
        companion: Option<isize>,
    ) -> Result<Applied, Error> {
        self.run(
            move |cancel| {
                if capture.copy_only
                    || range.is_empty()
                    || !text_boundary(&capture.text, range.start)
                    || !text_boundary(&capture.text, range.end)
                    || range.start > range.end
                    || replacement.contains('\0')
                {
                    return Err(Error::Unsupported);
                }
                let prefix = &capture.text[..range.start];
                let length = capture.text[range.clone()].encode_utf16().count();
                Error::check(unsafe {
                    wr_input_apply(
                        capture.identity.raw(),
                        companion.unwrap_or(0),
                        prefix.encode_utf16().count(),
                        length,
                        replacement.as_ptr(),
                        replacement.len(),
                        is_cancelled,
                        cancel,
                    )
                })?;
                Ok(Applied {
                    prefix: Some([prefix, &replacement].concat()),
                })
            },
            Error::WriteUnknown,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_utf16_characters_and_line_breaks_are_editable() {
        let text = "a😀\r\nb";
        assert_eq!(byte_offset(text, 1), Some(1));
        assert_eq!(byte_offset(text, 2), None);
        assert_eq!(byte_offset(text, 3), Some(5));
        assert_eq!(byte_offset(text, 4), None);
        assert_eq!(byte_offset(text, 5), Some(7));
        assert_eq!(byte_offset(text, 7), None);
    }
}
