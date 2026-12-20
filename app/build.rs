//! Builds the app icon (.ico) from the logo drawing and embeds it, with the
//! product name and version, into the Windows .exe — so Explorer, the Start
//! menu, the desktop shortcut and "Installed apps" all show the logo.

#[path = "src/logo.rs"]
mod logo;

use std::io::Cursor;
use std::path::{Path, PathBuf};

fn png_bytes(size: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_raw(size, size, logo::render(size)).expect("logo size");
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).expect("png");
    buf.into_inner()
}

/// A .ico holding PNG images at the usual Windows sizes.
fn write_ico(path: &Path) {
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 128, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| png_bytes(s)).collect();
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (s, data) in sizes.iter().zip(&images) {
        let dim = if *s >= 256 { 0u8 } else { *s as u8 };
        out.push(dim);
        out.push(dim);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for data in &images {
        out.extend_from_slice(data);
    }
    std::fs::write(path, out).expect("write ico");
}

fn main() {
    println!("cargo:rerun-if-changed=src/logo.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = out_dir.join("app.ico");
    write_ico(&ico);

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico.to_str().unwrap());
        res.set("ProductName", "GitCraft");
        res.set("FileDescription", "GitCraft");
        res.set("CompanyName", "GitCraft");
        res.set("LegalCopyright", "");
        if let Err(e) = res.compile() {
            // The app still works; it just shows the default icon in Explorer.
            println!("cargo:warning=Couldn't embed the app icon into the .exe: {e}");
        }
    }
}
