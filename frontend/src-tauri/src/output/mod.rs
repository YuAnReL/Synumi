use crate::{
    failure::Failure,
    input::{Snapshot, TextInput},
    platform_input::Error as InputError,
};
use std::sync::Arc;

pub async fn write_back(
    input: &TextInput,
    snapshot: &Snapshot,
    text: &str,
    companion: Option<isize>,
) -> Result<(), Failure> {
    if snapshot.copy_only {
        return Err(Failure::Verify);
    }
    let applied = input
        .connector
        .apply(
            Arc::clone(&snapshot.capture),
            snapshot.range.clone(),
            text.to_owned(),
            companion,
        )
        .await
        .map_err(|error| match error {
            InputError::WriteUnknown => Failure::ApplyUnknown,
            _ => Failure::Verify,
        })?;
    if let Some(prefix) = applied.prefix {
        input.remember_write(snapshot, &prefix);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn copy_suggestion(text: &str) -> bool {
    let Some(version) = crate::platform_input::system::pasteboard_write(text) else {
        return false;
    };
    crate::input::clipboard::ignore_version(version);
    true
}

#[cfg(target_os = "macos")]
pub fn copy_workflow(text: &str, _: Option<&crate::input::clipboard::Listener>) -> bool {
    copy_suggestion(text)
}

#[cfg(windows)]
pub fn copy_workflow(text: &str, listener: Option<&crate::input::clipboard::Listener>) -> bool {
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

    let bytes: Vec<_> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let copied = write_formats(listener, &[(u32::from(CF_UNICODETEXT), &bytes)]);
    if copied {
        crate::input::clipboard::ignore_copied_suggestion();
    }
    copied
}

#[cfg(windows)]
pub fn copy_image(png: &[u8], dib: &[u8], listener: Option<&crate::input::clipboard::Listener>) -> bool {
    use windows_sys::{w, Win32::System::{DataExchange::RegisterClipboardFormatW, Ole::CF_DIB}};

    let png_format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    let copied = write_formats(listener, &[(png_format, png), (u32::from(CF_DIB), dib)]);
    if copied {
        crate::input::clipboard::observe_user_copy();
    }
    copied
}

#[cfg(windows)]
fn write_formats(listener: Option<&crate::input::clipboard::Listener>, formats: &[(u32, &[u8])]) -> bool {
    use windows_sys::Win32::{
        Foundation::{GlobalFree, HGLOBAL},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        },
    };

    struct Payload(HGLOBAL);
    impl Drop for Payload {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { GlobalFree(self.0) };
            }
        }
    }

    let Some(listener) = listener else { return false; };
    let mut payloads = Vec::new();
    for &(format, bytes) in formats.iter().filter(|(format, _)| *format != 0) {
        let payload = Payload(unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) });
        if payload.0.is_null() { return false; }
        let target = unsafe { GlobalLock(payload.0) }.cast::<u8>();
        if target.is_null() { return false; }
        unsafe {
            target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            GlobalUnlock(payload.0);
        }
        payloads.push((format, payload));
    }
    if payloads.is_empty() || unsafe { OpenClipboard(listener.owner()) } == 0 { return false; }
    let mut copied = false;
    if unsafe { EmptyClipboard() } != 0 {
        for (format, payload) in &mut payloads {
            if !unsafe { SetClipboardData(*format, payload.0) }.is_null() {
                payload.0 = std::ptr::null_mut();
                copied = true;
            }
        }
    }
    unsafe { CloseClipboard() };
    copied
}
