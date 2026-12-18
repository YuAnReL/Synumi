use std::{
    slice, thread,
    time::{Duration, Instant},
};
use windows::{
    core::{factory, Interface, Result},
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{E_ACCESSDENIED, E_FAIL, HMODULE, HWND},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            Dxgi::{Common::DXGI_SAMPLE_DESC, IDXGIDevice},
            Gdi::{MonitorFromWindow, HMONITOR, MONITOR_DEFAULTTONULL},
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED,
        },
    },
};

const PIXEL_LIMIT: u64 = 34_000_000;

/// Run on the save dialog's STA thread. A cancelled dialog has no destination.
pub fn choose_output_folder(owner: isize) -> Result<Option<std::path::PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows::Win32::{
        Foundation::ERROR_CANCELLED,
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
        UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH},
    };
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        if let Err(error) = dialog.Show(Some(HWND(owner as _))) {
            if error.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(error);
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let folder = OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(folder.into()))
    }
}

#[derive(Debug)]
pub enum CaptureError {
    Unsupported,
    PermissionDenied,
    Unavailable,
}

pub struct CaptureFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub fn monitor_for_window(window: isize) -> Option<isize> {
    if window == 0 {
        return None;
    }
    let monitor = unsafe { MonitorFromWindow(HWND(window as _), MONITOR_DEFAULTTONULL) };
    (!monitor.0.is_null()).then_some(monitor.0 as isize)
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

/// Capture one display frame on a worker and read back only the requested region.
/// The rectangle is left, top, right, bottom as fractions of the display.
pub fn capture(
    display: isize,
    region: [f64; 4],
) -> std::result::Result<CaptureFrame, CaptureError> {
    if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
        return Err(CaptureError::Unavailable);
    }
    let _apartment = Apartment;
    if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
        return Err(CaptureError::Unsupported);
    }
    capture_display(display, region).map_err(|error| {
        if error.code() == E_ACCESSDENIED {
            CaptureError::PermissionDenied
        } else {
            CaptureError::Unavailable
        }
    })
}

fn capture_display(display: isize, region: [f64; 4]) -> Result<CaptureFrame> {
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(HMONITOR(display as _)) }?;
    let size = item.Size()?;
    let (device, context) = device()?;
    let dxgi: IDXGIDevice = device.cast()?;
    let direct: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }?.cast()?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &direct,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        1,
        size,
    )?;
    let session = match pool.CreateCaptureSession(&item) {
        Ok(session) => session,
        Err(error) => {
            let _ = pool.Close();
            return Err(error);
        }
    };
    let _ = session.SetIsCursorCaptureEnabled(false);
    let captured = session.StartCapture().and_then(|_| {
        let frame = wait_for_frame(&pool)?;
        let pixels = read_region(&device, &context, &frame, region);
        let _ = frame.Close();
        pixels
    });
    let _ = session.Close();
    let _ = pool.Close();
    captured
}

fn device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let (mut device, mut context) = (None, None);
        if unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .is_ok()
        {
            if let (Some(device), Some(context)) = (device, context) {
                return Ok((device, context));
            }
        }
    }
    Err(E_FAIL.into())
}

fn wait_for_frame(pool: &Direct3D11CaptureFramePool) -> Result<Direct3D11CaptureFrame> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        if let Ok(frame) = pool.TryGetNextFrame() {
            return Ok(frame);
        }
        thread::sleep(Duration::from_millis(12));
    }
    Err(E_FAIL.into())
}

fn read_region(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    frame: &Direct3D11CaptureFrame,
    region: [f64; 4],
) -> Result<CaptureFrame> {
    let surface: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
    let texture: ID3D11Texture2D = unsafe { surface.GetInterface() }?;
    let content = frame.ContentSize()?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    let width = u32::try_from(content.Width)
        .map_err(|_| E_FAIL)?
        .min(desc.Width);
    let height = u32::try_from(content.Height)
        .map_err(|_| E_FAIL)?
        .min(desc.Height);
    let [left, top, right, bottom] = region;
    if !region
        .iter()
        .all(|coordinate| (0.0..=1.0).contains(coordinate))
        || left >= right
        || top >= bottom
    {
        return Err(E_FAIL.into());
    }
    let crop = D3D11_BOX {
        left: (left * f64::from(width)).floor() as u32,
        top: (top * f64::from(height)).floor() as u32,
        right: (right * f64::from(width)).ceil() as u32,
        bottom: (bottom * f64::from(height)).ceil() as u32,
        front: 0,
        back: 1,
    };
    let (width, height) = (crop.right - crop.left, crop.bottom - crop.top);
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > PIXEL_LIMIT {
        return Err(E_FAIL.into());
    }
    let staging = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: desc.Format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..Default::default()
    };
    let mut copied = None;
    unsafe { device.CreateTexture2D(&staging, None, Some(&mut copied)) }?;
    let copied = copied.ok_or(E_FAIL)?;
    unsafe { context.CopySubresourceRegion(&copied, 0, 0, 0, 0, &texture, 0, Some(&crop)) };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(&copied, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }?;
    let stride = mapped.RowPitch as usize;
    let row_len = width as usize * 4;
    let mut rgba = Vec::new();
    if !mapped.pData.is_null() && stride >= row_len {
        rgba.reserve(row_len * height as usize);
        for row in 0..height as usize {
            let bytes = unsafe {
                slice::from_raw_parts(mapped.pData.cast::<u8>().add(row * stride), row_len)
            };
            for pixel in bytes.chunks_exact(4) {
                rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
            }
        }
    }
    unsafe { context.Unmap(&copied, 0) };
    if rgba.is_empty() {
        return Err(E_FAIL.into());
    }
    Ok(CaptureFrame {
        width,
        height,
        rgba,
    })
}
