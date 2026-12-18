use crate::system::Bytes;
use std::ffi::c_void;

extern "C" {
    fn wr_screenshot_display(window: *mut c_void) -> u32;
    fn wr_screenshot_place(window: *mut c_void, display: u32, width: f64, height: f64) -> f64;
    fn wr_screenshot_permission() -> bool;
    fn wr_screenshot_open_permissions() -> bool;
    fn wr_screenshot_capture(
        display: u32,
        left: f64,
        top: f64,
        right: f64,
        bottom: f64,
        limit: usize,
        output: *mut Bytes,
    ) -> i32;
    fn wr_screenshot_save_path(name: *const std::ffi::c_char, path: *mut Bytes) -> i32;
    fn wr_screenshot_copy_png(bytes: *const u8, length: usize) -> isize;
}

/// The caller passes a live NSWindow from the AppKit main thread.
pub unsafe fn display_for_window(window: *mut c_void) -> Option<isize> {
    let display = wr_screenshot_display(window);
    (display != 0).then_some(display as isize)
}

/// Place a live borderless NSWindow on the AppKit main thread. An editor size is given in points.
/// The returned zoom fits the specified editor into the display's usable area.
pub unsafe fn place_on_display(
    window: *mut c_void,
    display: isize,
    editor_size: Option<(f64, f64)>,
) -> Option<f64> {
    let (width, height) = editor_size.unwrap_or((0.0, 0.0));
    let zoom = wr_screenshot_place(window, display as u32, width, height);
    (zoom > 0.0).then_some(zoom)
}

pub fn permission() -> bool {
    unsafe { wr_screenshot_permission() }
}

pub fn open_permissions() -> bool {
    unsafe { wr_screenshot_open_permissions() }
}

pub fn capture(display: isize, region: [f64; 4], limit: usize) -> Result<Vec<u8>, i32> {
    let [left, top, right, bottom] = region;
    let mut output = Bytes::default();
    let status = unsafe {
        wr_screenshot_capture(display as u32, left, top, right, bottom, limit, &mut output)
    };
    if status == 0 {
        Ok(output.to_vec())
    } else {
        Err(status)
    }
}

pub fn save_path(name: Option<&str>) -> Result<Option<String>, ()> {
    let name = name.map(std::ffi::CString::new).transpose().map_err(|_| ())?;
    let mut output = Bytes::default();
    let ptr = name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr());
    match unsafe { wr_screenshot_save_path(ptr, &mut output) } {
        0 => String::from_utf8(output.to_vec()).map(Some).map_err(|_| ()),
        1 => Ok(None),
        _ => Err(()),
    }
}

pub fn copy_png(bytes: &[u8]) -> Option<isize> {
    let version = unsafe { wr_screenshot_copy_png(bytes.as_ptr(), bytes.len()) };
    (version >= 0).then_some(version)
}
