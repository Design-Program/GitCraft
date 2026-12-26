//! Installing and uninstalling on Windows, the traditional way, for the
//! current user (no administrator prompt):
//! - copies the program to %LOCALAPPDATA%\Programs\GitCraft (or a
//!   folder the user picks)
//! - Start menu shortcut, optional desktop shortcut
//! - entry in Settings → Apps → Installed apps (with Uninstall)
//! - optional "start when Windows starts"
//!
//! Uninstalling never touches the user's project folders.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const APP_NAME: &str = "GitCraft";
pub const EXE_NAME: &str = "GitCraft.exe";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\GitCraft";
/// The app's earlier name. Installing GitCraft removes an install left under
/// that name (program, shortcuts, Installed-apps and start-up entries) so the
/// PC doesn't end up with two copies. Saved projects are carried over by
/// `store`, and project folders are never touched.
const OLD_APP_NAME: &str = "GitHub EZ Connect";
const OLD_UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubEZConnect";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[derive(Clone, Debug)]
pub struct Options {
    pub dir: PathBuf,
    pub start_menu: bool,
    pub desktop: bool,
    pub autostart: bool,
}

pub fn default_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("Programs").join(APP_NAME)
}

fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Where a previous install lives, if any.
pub fn existing_install() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        let key = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey(UNINSTALL_KEY).ok()?;
        let loc: String = key.get_value("InstallLocation").ok()?;
        let p = PathBuf::from(loc);
        if p.join(EXE_NAME).exists() {
            return Some(p);
        }
    }
    None
}

fn ps_quote(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', "''"))
}

fn powershell(script: &str) -> Result<String, String> {
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut cmd);
    let out = cmd.output().map_err(|e| format!("Couldn't run PowerShell: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Creates a Windows shortcut (.lnk) to `exe` at `link`.
pub fn make_shortcut(link: &Path, exe: &Path) -> Result<(), String> {
    let dir = exe.parent().unwrap_or(Path::new("."));
    let is_program = exe
        .extension()
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    // Programs get their own icon; documents (the how-to guide) keep their
    // file type's icon from Windows.
    let (icon, description) = if is_program {
        (
            format!("$s.IconLocation = '{},0'; ", exe.display().to_string().replace('\'', "''")),
            "Push and pull your GitHub projects",
        )
    } else {
        (String::new(), "How to use GitCraft (PDF)")
    };
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut({link}); $s.TargetPath = {exe}; \
         $s.WorkingDirectory = {dir}; {icon}$s.Description = '{description}'; $s.Save()",
        link = ps_quote(link),
        exe = ps_quote(exe),
        dir = ps_quote(dir),
    );
    powershell(&script).map(|_| ())
}

/// The user's Start menu Programs folder and Desktop (handles OneDrive desktops).
fn shell_folders() -> (PathBuf, PathBuf) {
    let out = powershell("[Environment]::GetFolderPath('Programs'); [Environment]::GetFolderPath('Desktop')")
        .unwrap_or_default();
    let mut lines = out.lines().map(str::trim).filter(|l| !l.is_empty());
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    let programs = lines
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&appdata).join(r"Microsoft\Windows\Start Menu\Programs"));
    let desktop = lines.next().map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Desktop")
    });
    (programs, desktop)
}

fn link_name() -> String {
    format!("{APP_NAME}.lnk")
}

/// yyyymmdd for today (UTC), as Windows expects for InstallDate.
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let z = secs / 86400 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}{m:02}{d:02}")
}

/// Runs the whole install, reporting each step through `step`.
pub fn install(opts: &Options, step: &mut dyn FnMut(&str)) -> Result<PathBuf, String> {
    let dir = &opts.dir;
    step("Creating the program folder");
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;

    step("Copying GitCraft");
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = dir.join(EXE_NAME);
    let same = std::fs::canonicalize(&me).ok() == std::fs::canonicalize(&target).ok();
    if !same {
        std::fs::copy(&me, &target).map_err(|e| {
            if e.raw_os_error() == Some(32) || e.kind() == std::io::ErrorKind::PermissionDenied {
                "GitCraft is open right now. Close it, then press Retry.".to_string()
            } else {
                format!("Couldn't copy the program: {e}")
            }
        })?;
    }

    step("Adding the how-to guide");
    let guide = dir.join(crate::guide::PDF_NAME);
    // Not fatal: if the old guide is open in a PDF viewer and can't be
    // replaced, the app's Help button writes its own copy instead.
    let _ = crate::guide::write_to(&guide);

    let (programs, desktop) = shell_folders();
    let start_link = programs.join(link_name());
    let guide_link = programs.join(crate::guide::LINK_NAME);
    let desk_link = desktop.join(link_name());
    if opts.start_menu {
        step("Adding it to the Start menu");
        make_shortcut(&start_link, &target).map_err(|e| format!("Couldn't add the Start menu shortcut: {e}"))?;
        // The guide's own shortcut is a nice extra; the app's Help button works without it.
        let _ = make_shortcut(&guide_link, &guide);
    } else {
        let _ = std::fs::remove_file(&start_link);
        let _ = std::fs::remove_file(&guide_link);
    }
    if opts.desktop {
        step("Putting an icon on the desktop");
        make_shortcut(&desk_link, &target).map_err(|e| format!("Couldn't add the desktop icon: {e}"))?;
    } else {
        let _ = std::fs::remove_file(&desk_link);
    }

    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        step("Registering it in Installed apps");
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu.create_subkey(UNINSTALL_KEY).map_err(|e| format!("Couldn't register the app: {e}"))?;
        let exe_s = target.display().to_string();
        let size_kb = std::fs::metadata(&target).map(|m| (m.len() / 1024) as u32).unwrap_or(0);
        let sets: [(&str, String); 7] = [
            ("DisplayName", APP_NAME.to_string()),
            ("DisplayVersion", VERSION.to_string()),
            ("Publisher", APP_NAME.to_string()),
            ("DisplayIcon", format!("{exe_s},0")),
            ("InstallLocation", dir.display().to_string()),
            ("UninstallString", format!("\"{exe_s}\" --uninstall")),
            ("InstallDate", today()),
        ];
        for (name, value) in sets.iter() {
            key.set_value(name, value).map_err(|e| format!("Couldn't register the app: {e}"))?;
        }
        let _ = key.set_value("QuietUninstallString", &format!("\"{exe_s}\" --uninstall --quiet"));
        let _ = key.set_value("NoModify", &1u32);
        let _ = key.set_value("NoRepair", &1u32);
        let _ = key.set_value("EstimatedSize", &size_kb);

        let (run, _) = hkcu.create_subkey(RUN_KEY).map_err(|e| e.to_string())?;
        if opts.autostart {
            step("Setting it to start with Windows");
            run.set_value(APP_NAME, &format!("\"{exe_s}\"")).map_err(|e| e.to_string())?;
        } else {
            let _ = run.delete_value(APP_NAME);
        }
    }
    remove_old_install(&programs, &desktop, &target, step);
    step("Done");
    Ok(target)
}

/// Cleans up an install left under the app's earlier name, if there is one.
fn remove_old_install(programs: &Path, desktop: &Path, new_exe: &Path, step: &mut dyn FnMut(&str)) {
    let old_link = format!("{OLD_APP_NAME}.lnk");
    let mut found = programs.join(&old_link).exists() || desktop.join(&old_link).exists();
    let mut old_dir: Option<PathBuf> = None;
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(key) = hkcu.open_subkey(OLD_UNINSTALL_KEY) {
            found = true;
            old_dir = key.get_value::<String, _>("InstallLocation").ok().map(PathBuf::from);
        }
    }
    let default_old = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into()))
        .join("Programs")
        .join(OLD_APP_NAME);
    let old_dir = old_dir.unwrap_or(default_old);
    let old_exe = old_dir.join(format!("{OLD_APP_NAME}.exe"));
    found |= old_exe.exists();
    if !found {
        return;
    }
    step("Removing the old GitHub EZ Connect install");
    let _ = std::fs::remove_file(programs.join(&old_link));
    let _ = std::fs::remove_file(desktop.join(&old_link));
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(OLD_UNINSTALL_KEY);
        if let Ok(run) = hkcu.open_subkey_with_flags(RUN_KEY, winreg::enums::KEY_ALL_ACCESS) {
            let _ = run.delete_value(OLD_APP_NAME);
        }
    }
    // Only the old program file, never the new one, and the folder only if empty.
    let same = std::fs::canonicalize(&old_exe).ok() == std::fs::canonicalize(new_exe).ok();
    if !same && std::fs::remove_file(&old_exe).is_ok() {
        let _ = std::fs::remove_dir(&old_dir);
    }
}

/// Removes shortcuts, the Installed-apps entry and start-up entry, optionally
/// the app's own saved settings, then deletes the program file once this
/// process has closed. Never touches project folders.
pub fn uninstall(remove_settings: bool, step: &mut dyn FnMut(&str)) -> Result<(), String> {
    step("Removing shortcuts");
    let (programs, desktop) = shell_folders();
    let _ = std::fs::remove_file(programs.join(link_name()));
    let _ = std::fs::remove_file(programs.join(crate::guide::LINK_NAME));
    let _ = std::fs::remove_file(desktop.join(link_name()));

    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        step("Removing it from Installed apps");
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(UNINSTALL_KEY);
        if let Ok(run) = hkcu.open_subkey_with_flags(RUN_KEY, winreg::enums::KEY_ALL_ACCESS) {
            let _ = run.delete_value(APP_NAME);
        }
    }

    if remove_settings {
        step("Removing saved settings and tokens");
        let store = crate::store::load();
        for p in &store.projects {
            let _ = crate::store::token_set(&p.id, "");
        }
        let _ = std::fs::remove_dir_all(crate::store::data_dir());
    }

    step("Removing the program");
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = me.parent().map(Path::to_path_buf).unwrap_or_default();
    // The how-to guide that Setup put next to the program.
    let _ = std::fs::remove_file(dir.join(crate::guide::PDF_NAME));
    // Only delete the program itself, and the folder if it ends up empty.
    let script = format!(
        "ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" & rmdir \"{}\"",
        me.display(),
        dir.display()
    );
    let mut cmd = Command::new("cmd.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Passed exactly as written: cmd.exe has its own quoting rules.
        cmd.raw_arg(format!("/c \"{script}\""));
    }
    #[cfg(not(windows))]
    cmd.arg("-c").arg(script);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hide_console(&mut cmd);
    cmd.spawn().map_err(|e| format!("Couldn't remove the program file: {e}"))?;
    Ok(())
}

pub fn launch(exe: &Path) {
    let mut cmd = Command::new(exe);
    if let Some(d) = exe.parent() {
        cmd.current_dir(d);
    }
    let _ = cmd.spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_format() {
        let d = today();
        assert_eq!(d.len(), 8);
        assert!(d.starts_with("20"));
    }

    /// Makes a shortcut inside a temp folder only (nothing on the desktop).
    #[cfg(windows)]
    #[test]
    fn shortcut_in_temp_folder() {
        let dir = std::env::temp_dir().join(format!("gitcraft-lnk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("Test it's fine.lnk");
        let exe = std::env::current_exe().unwrap();
        make_shortcut(&link, &exe).unwrap();
        assert!(link.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
