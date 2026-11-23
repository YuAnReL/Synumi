use std::{env, fs, io, path::Path};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        for input in ["../renderer", "../tauri-bridge.js", "../renderer/synumi.png"] {
            println!("cargo:rerun-if-changed={input}");
        }
        write_icon().expect("could not prepare the Windows icon");
        tauri_build::build();
    }
}

fn write_icon() -> io::Result<()> {
    let png = fs::read("../renderer/synumi.png")?;
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid app icon PNG dimensions");
    let dimensions = png.get(16..24).ok_or_else(invalid)?;
    let width = u32::from_be_bytes(dimensions[..4].try_into().unwrap());
    let height = u32::from_be_bytes(dimensions[4..].try_into().unwrap());
    if !png.starts_with(b"\x89PNG\r\n\x1a\n")
        || !(1..=256).contains(&width)
        || !(1..=256).contains(&height)
    {
        return Err(invalid());
    }
    // ICO directory with one PNG image. Zero encodes 256 pixels in an ICO entry.
    let mut icon = vec![
        0,
        0,
        1,
        0,
        1,
        0,
        width as u8,
        height as u8,
        0,
        0,
        1,
        0,
        32,
        0,
    ];
    icon.extend(
        u32::try_from(png.len())
            .map_err(|_| invalid())?
            .to_le_bytes(),
    );
    icon.extend(22u32.to_le_bytes());
    icon.extend(png);
    let path = Path::new("icons/icon.ico");
    if fs::read(path).as_deref().ok() != Some(icon.as_slice()) {
        fs::create_dir_all("icons")?;
        fs::write(path, icon)?;
    }
    Ok(())
}
