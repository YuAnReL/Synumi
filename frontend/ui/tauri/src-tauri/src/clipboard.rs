use crate::review::MAX_DRAFT_BYTES;
use std::{mem::size_of, ptr, slice};
use windows_sys::Win32::{
    Foundation::HGLOBAL,
    System::{
        DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        },
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Ole::CF_UNICODETEXT,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    Unavailable,
    NoText,
    TooLarge,
}

struct Open;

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

pub fn read_text() -> Result<String, ReadError> {
    if unsafe { OpenClipboard(ptr::null_mut()) } == 0 {
        return Err(ReadError::Unavailable);
    }
    let _open = Open;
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
