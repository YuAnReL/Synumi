use std::{
    ffi::{c_void, CStr},
    ptr, slice,
};

pub type Bounds = (f64, f64, f64);

#[repr(C)]
#[derive(Default)]
pub(crate) struct NativeBounds {
    x: f64,
    y: f64,
    width: f64,
}

impl NativeBounds {
    pub(crate) fn tuple(&self) -> Bounds {
        (self.x, self.y, self.width)
    }
}

#[repr(C)]
pub(crate) struct Bytes {
    bytes: *mut u8,
    length: usize,
}

impl Default for Bytes {
    fn default() -> Self {
        Self {
            bytes: ptr::null_mut(),
            length: 0,
        }
    }
}

impl Bytes {
    pub(crate) fn to_vec(&self) -> Vec<u8> {
        if self.bytes.is_null() {
            return Vec::new();
        }
        unsafe { slice::from_raw_parts(self.bytes, self.length).to_vec() }
    }
}

impl Drop for Bytes {
    fn drop(&mut self) {
        unsafe { free(self.bytes.cast()) };
    }
}

extern "C" {
    fn wr_microphone_permission(request: bool) -> i32;
    fn free(pointer: *mut c_void);
    fn wr_frontmost() -> isize;
    fn wr_activate_source(origin: isize);
    fn wr_track_activations();
    fn wr_activation_epoch() -> u64;
    fn wr_source_bounds(origin: isize, bounds: *mut NativeBounds) -> bool;
    fn wr_show_unfocused(window: *mut c_void);
    fn wr_accessibility_trusted() -> bool;
    fn wr_open_accessibility_settings() -> bool;
    fn wr_menu_language() -> i32;
    fn wr_pasteboard_version() -> isize;
    fn wr_pasteboard_read(version: isize, limit: usize, text: *mut Bytes) -> i32;
    fn wr_pasteboard_read_image(version: isize, limit: usize, image: *mut Bytes) -> i32;
    fn wr_pasteboard_write(bytes: *const u8, length: usize) -> isize;
    fn wr_choose_input_files(multiple: bool, types: *const std::ffi::c_char, paths: *mut Bytes) -> i32;
    fn wr_startup(request: i32) -> i32;
    fn wr_open_login_items();
    fn wr_secret_read(account: *const std::ffi::c_char, limit: usize, value: *mut Bytes) -> i32;
    fn wr_secret_write(
        account: *const std::ffi::c_char,
        bytes: *const u8,
        length: usize,
        existing: bool,
    ) -> bool;
    fn wr_random(bytes: *mut u8, length: usize) -> bool;
    fn wr_verify_rs256(
        key: *const u8,
        key_length: usize,
        message: *const u8,
        message_length: usize,
        signature: *const u8,
        signature_length: usize,
    ) -> bool;
    fn wr_test_sign_rs256(
        message: *const u8,
        length: usize,
        key: *mut Bytes,
        signature: *mut Bytes,
    ) -> bool;
}

/// None while the system is waiting for the user's decision.
pub fn microphone_permission(request: bool) -> Option<bool> {
    match unsafe { wr_microphone_permission(request) } {
        0 => None,
        result => Some(result == 1),
    }
}

pub fn foreground() -> isize {
    unsafe { wr_frontmost() }
}

pub fn activate_source(origin: isize) {
    unsafe { wr_activate_source(origin) }
}

pub fn track_activations() {
    unsafe { wr_track_activations() }
}

pub fn activation_epoch() -> u64 {
    unsafe { wr_activation_epoch() }
}

pub fn source_bounds(origin: isize) -> Option<Bounds> {
    let mut bounds = NativeBounds::default();
    unsafe { wr_source_bounds(origin, &mut bounds) }.then(|| bounds.tuple())
}

/// The caller must pass a live NSWindow and call from the AppKit main thread.
pub unsafe fn show_unfocused(window: *mut c_void) {
    wr_show_unfocused(window)
}

pub fn accessibility_trusted() -> bool {
    unsafe { wr_accessibility_trusted() }
}

pub fn open_accessibility_settings() -> bool {
    unsafe { wr_open_accessibility_settings() }
}

pub fn menu_language() -> &'static str {
    match unsafe { wr_menu_language() } {
        1 => "zh-CN",
        2 => "zh-TW",
        _ => "en",
    }
}

pub fn pasteboard_version() -> isize {
    unsafe { wr_pasteboard_version() }
}

pub fn pasteboard_read(version: isize, limit: usize) -> Result<String, i32> {
    let mut text = Bytes::default();
    let status = unsafe { wr_pasteboard_read(version, limit, &mut text) };
    if status != 0 {
        return Err(status);
    }
    String::from_utf8(text.to_vec()).map_err(|_| 1)
}

pub fn pasteboard_read_image(version: isize, limit: usize) -> Result<Vec<u8>, i32> {
    let mut image = Bytes::default();
    let status = unsafe { wr_pasteboard_read_image(version, limit, &mut image) };
    if status == 0 { Ok(image.to_vec()) } else { Err(status) }
}

pub fn pasteboard_write(text: &str) -> Option<isize> {
    let version = unsafe { wr_pasteboard_write(text.as_ptr(), text.len()) };
    (version >= 0).then_some(version)
}

pub fn choose_input_files(multiple: bool, extensions: &[&str]) -> Result<Vec<std::path::PathBuf>, ()> {
    let types = std::ffi::CString::new(extensions.join(",")).map_err(|_| ())?;
    let mut paths = Bytes::default();
    match unsafe { wr_choose_input_files(multiple, types.as_ptr(), &mut paths) } {
        0 => Ok(String::from_utf8(paths.to_vec())
            .map_err(|_| ())?
            .split_terminator('\0')
            .map(std::path::PathBuf::from)
            .collect()),
        1 => Ok(Vec::new()),
        _ => Err(()),
    }
}

pub fn startup(request: Option<bool>) -> i32 {
    unsafe { wr_startup(request.map_or(-1, i32::from)) }
}

pub fn open_login_items() {
    unsafe { wr_open_login_items() }
}

pub fn secret_read(account: &CStr, limit: usize) -> Result<Option<Vec<u8>>, ()> {
    let mut value = Bytes::default();
    match unsafe { wr_secret_read(account.as_ptr(), limit, &mut value) } {
        0 => Ok(Some(value.to_vec())),
        1 => Ok(None),
        _ => Err(()),
    }
}

pub fn secret_write(account: &CStr, bytes: &[u8], existing: bool) -> bool {
    unsafe { wr_secret_write(account.as_ptr(), bytes.as_ptr(), bytes.len(), existing) }
}

pub fn random(bytes: &mut [u8]) -> bool {
    unsafe { wr_random(bytes.as_mut_ptr(), bytes.len()) }
}

pub fn verify_rs256(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    unsafe {
        wr_verify_rs256(
            key.as_ptr(),
            key.len(),
            message.as_ptr(),
            message.len(),
            signature.as_ptr(),
            signature.len(),
        )
    }
}

#[doc(hidden)]
pub fn test_sign_rs256(message: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let (mut key, mut signature) = (Bytes::default(), Bytes::default());
    unsafe { wr_test_sign_rs256(message.as_ptr(), message.len(), &mut key, &mut signature) }
        .then(|| (key.to_vec(), signature.to_vec()))
}
