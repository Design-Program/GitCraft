#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod git;
mod guide;
mod install;
mod logo;
mod setup;
mod shot;
mod store;

use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

/// The logo as the window / taskbar icon (replaces eframe's default "e").
pub fn window_icon() -> Arc<egui::IconData> {
    let size = 128;
    Arc::new(egui::IconData {
        rgba: logo::render(size),
        width: size,
        height: size,
    })
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let shot: Option<PathBuf> = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    let preview = if shot.is_some() {
        std::env::var("GITCRAFT_PREVIEW").unwrap_or_default()
    } else {
        String::new()
    };

    // Which mode: the app itself, Setup, or Uninstall.
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let named_setup = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .map(|s| s.contains("setup"))
        .unwrap_or(false);
    if has("--uninstall") && has("--quiet") && shot.is_none() {
        let _ = install::uninstall(false, &mut |_| {});
        return Ok(());
    }
    if has("--uninstall") || preview.starts_with("uninstall") {
        return setup::run(setup::Mode::Uninstall, shot, &preview);
    }
    if has("--install") || (named_setup && shot.is_none()) || preview.starts_with("setup") {
        return setup::run(setup::Mode::Install, shot, &preview);
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("GitCraft")
        .with_inner_size([1200.0, 780.0])
        .with_min_inner_size([860.0, 540.0])
        .with_icon(window_icon());
    if shot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    #[cfg(target_os = "macos")]
    if shot.is_some() {
        options.event_loop_builder = Some(Box::new(|builder| {
            use eframe::winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_activate_ignoring_other_apps(false);
        }));
    }

    eframe::run_native(
        "GitCraft",
        options,
        Box::new(move |cc| Ok(Box::new(app::GitCraftApp::new(cc, shot)))),
    )
}
