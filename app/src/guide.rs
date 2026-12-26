//! The how-to guide (PDF) that ships inside the program.
//!
//! The PDF is built into the .exe, so it is always available:
//! - Setup writes it next to the installed program and adds a Start menu
//!   shortcut to it.
//! - The app's "How-to guide" button (and F1) opens that installed copy, or,
//!   if it's missing or out of date (e.g. the program was run without
//!   installing), writes a fresh copy to the app's data folder and opens that.
//!
//! Remake the PDF with `guide/make-pdf.ps1`, then rebuild to embed it.

use std::path::{Path, PathBuf};

pub const PDF_NAME: &str = "GitCraft How-To Guide.pdf";
pub const LINK_NAME: &str = "GitCraft How-To Guide.lnk";
pub static PDF: &[u8] = include_bytes!("../guide/GitCraft-How-To-Guide.pdf");

/// True when `path` already holds this exact guide.
fn is_current(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.len() == PDF.len() as u64).unwrap_or(false)
        && std::fs::read(path).map(|b| b == PDF).unwrap_or(false)
}

/// Writes the guide to `path` unless it's already there and up to date.
pub fn write_to(path: &Path) -> Result<(), String> {
    if is_current(path) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, PDF).map_err(|e| format!("Couldn't save the how-to guide: {e}"))
}

/// A copy of the guide on disk that matches this version of the app.
pub fn ensure() -> Result<PathBuf, String> {
    if let Ok(exe) = std::env::current_exe() {
        let installed = exe.with_file_name(PDF_NAME);
        if is_current(&installed) {
            return Ok(installed);
        }
    }
    let copy = crate::store::data_dir().join(PDF_NAME);
    write_to(&copy)?;
    Ok(copy)
}

/// Opens the guide in the PC's PDF viewer (usually Microsoft Edge).
pub fn open() -> Result<PathBuf, String> {
    let path = ensure()?;
    open_file(&path)?;
    Ok(path)
}

/// Opens a PDF on disk with the PC's default viewer.
pub fn open_file(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // `start` opens the file with its default app; the empty "" is the window title.
        std::process::Command::new("cmd.exe")
            .raw_arg(format!("/c start \"\" \"{}\"", path.display()))
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("Couldn't open the how-to guide: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("open").arg(path).spawn().map_err(|e| e.to_string())?;
    #[cfg(all(unix, not(target_os = "macos")))]
    std::process::Command::new("xdg-open").arg(path).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_guide_is_a_pdf() {
        assert!(PDF.starts_with(b"%PDF"));
    }

    #[test]
    fn writes_once_and_recognises_copy() {
        let dir = std::env::temp_dir().join(format!("gitcraft-guide-{}", std::process::id()));
        let p = dir.join(PDF_NAME);
        write_to(&p).unwrap();
        assert!(is_current(&p));
        write_to(&p).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
