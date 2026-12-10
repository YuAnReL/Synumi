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
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
            Ole::CF_UNICODETEXT,
        },
    };

    let Some(listener) = listener else {
        return false;
    };
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, units.len() * size_of::<u16>());
        if memory.is_null() {
            return false;
        }
        let target = GlobalLock(memory).cast::<u16>();
        if target.is_null() {
            GlobalFree(memory);
            return false;
        }
        target.copy_from_nonoverlapping(units.as_ptr(), units.len());
        GlobalUnlock(memory);
        if OpenClipboard(listener.owner()) == 0 {
            GlobalFree(memory);
            return false;
        }
        let copied =
            EmptyClipboard() != 0 && !SetClipboardData(u32::from(CF_UNICODETEXT), memory).is_null();
        CloseClipboard();
        if copied {
            crate::input::clipboard::ignore_copied_suggestion();
        } else {
            GlobalFree(memory);
        }
        copied
    }
}
