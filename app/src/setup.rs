//! The Setup wizard (Welcome > Location > Options > Ready > Installing →
//! Finished) and the Uninstall window.

use crate::app::{logo, setup_style};
use crate::install::{self, APP_NAME, VERSION};
use crate::shot::Shot;
use eframe::egui::{self, Align, Button, Color32, CornerRadius, Layout, Margin, RichText, Stroke, TextEdit, Vec2};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

const BG: Color32 = Color32::from_rgb(13, 17, 23);
const PANEL: Color32 = Color32::from_rgb(22, 27, 34);
const BORDER: Color32 = Color32::from_rgb(48, 54, 61);
const TEXT: Color32 = Color32::from_rgb(230, 237, 243);
const WEAK: Color32 = Color32::from_rgb(139, 148, 158);
const GREEN: Color32 = Color32::from_rgb(35, 134, 54);
const GREEN_DARK: Color32 = Color32::from_rgb(18, 72, 32);
const GREEN_TXT: Color32 = Color32::from_rgb(63, 185, 80);
const RED: Color32 = Color32::from_rgb(248, 81, 73);
const RED_BG: Color32 = Color32::from_rgb(160, 30, 36);
const YELLOW: Color32 = Color32::from_rgb(210, 153, 34);

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Install,
    Uninstall,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Welcome,
    Location,
    Options,
    Ready,
    Working,
    Done,
    Failed,
    UConfirm,
    UWorking,
    UDone,
}

enum Msg {
    Step(String),
    Finished(Result<Option<PathBuf>, String>),
}

pub struct SetupApp {
    page: Page,
    dir: String,
    start_menu: bool,
    desktop: bool,
    autostart: bool,
    launch_after: bool,
    open_guide_after: bool,
    remove_settings: bool,
    existing: Option<PathBuf>,
    steps: Vec<String>,
    rx: Option<Receiver<Msg>>,
    installed: Option<PathBuf>,
    error: String,
    shot: Option<Shot>,
    preview: bool,
}

const INSTALL_STEPS: f32 = 8.0;

pub fn run(mode: Mode, shot: Option<PathBuf>, preview_page: &str) -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(match mode {
            Mode::Install => format!("{APP_NAME} Setup"),
            Mode::Uninstall => format!("Uninstall {APP_NAME}"),
        })
        .with_inner_size([700.0, 500.0])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_icon(crate::window_icon());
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
    let preview = shot.is_some();
    let page = match (mode, preview_page) {
        (Mode::Uninstall, "uninstall-done") => Page::UDone,
        (Mode::Uninstall, _) => Page::UConfirm,
        (_, "setup-location") => Page::Location,
        (_, "setup-options") => Page::Options,
        (_, "setup-ready") => Page::Ready,
        (_, "setup-working") => Page::Working,
        (_, "setup-done") => Page::Done,
        _ => Page::Welcome,
    };
    let title = format!("{APP_NAME} Setup");
    eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            setup_style(&cc.egui_ctx);
            let existing = if preview { None } else { install::existing_install() };
            // Pictures (previews) show a sample path rather than this PC's user name.
            let dir = if preview {
                r"C:\Users\you\AppData\Local\Programs\GitCraft".to_string()
            } else {
                existing.clone().unwrap_or_else(install::default_dir).display().to_string()
            };
            let mut app = SetupApp {
                page,
                dir,
                start_menu: true,
                desktop: true,
                autostart: false,
                launch_after: true,
                open_guide_after: false,
                remove_settings: false,
                existing,
                steps: Vec::new(),
                rx: None,
                installed: None,
                error: String::new(),
                shot: shot.map(Shot::new),
                preview,
            };
            if preview && page == Page::Working {
                app.steps = vec![
                    "Creating the program folder".into(),
                    "Copying GitCraft".into(),
                    "Adding the how-to guide".into(),
                    "Adding it to the Start menu".into(),
                    "Putting an icon on the desktop".into(),
                ];
            }
            Ok(Box::new(app))
        }),
    )
}

impl SetupApp {
    fn options(&self) -> install::Options {
        install::Options {
            dir: PathBuf::from(self.dir.trim()),
            start_menu: self.start_menu,
            desktop: self.desktop,
            autostart: self.autostart,
        }
    }

    fn start_install(&mut self) {
        self.page = Page::Working;
        self.steps.clear();
        if self.preview {
            return;
        }
        let (tx, rx) = channel();
        let opts = self.options();
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let r = install::install(&opts, &mut |s| {
                let _ = tx2.send(Msg::Step(s.to_string()));
            });
            let _ = tx.send(Msg::Finished(r.map(Some)));
        });
        self.rx = Some(rx);
    }

    fn start_uninstall(&mut self) {
        self.page = Page::UWorking;
        self.steps.clear();
        if self.preview {
            return;
        }
        let (tx, rx) = channel();
        let remove = self.remove_settings;
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let r = install::uninstall(remove, &mut |s| {
                let _ = tx2.send(Msg::Step(s.to_string()));
            });
            let _ = tx.send(Msg::Finished(r.map(|_| None)));
        });
        self.rx = Some(rx);
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Step(s) => self.steps.push(s),
                Msg::Finished(Ok(exe)) => {
                    self.installed = exe;
                    self.page = if self.page == Page::UWorking { Page::UDone } else { Page::Done };
                }
                Msg::Finished(Err(e)) => {
                    self.error = e;
                    self.page = Page::Failed;
                }
            }
        }
    }

    fn has_banner(&self) -> bool {
        matches!(self.page, Page::Welcome | Page::Done | Page::UConfirm | Page::UDone)
    }

    fn header(&self) -> (&'static str, &'static str) {
        match self.page {
            Page::Location => ("Choose where to install", "Where should GitCraft be installed?"),
            Page::Options => ("Choose extra options", "Shortcuts and start-up"),
            Page::Ready => ("Ready to install", "Setup is ready to install GitCraft on your computer."),
            Page::Working => ("Installing", "Please wait while Setup installs GitCraft."),
            Page::Failed => ("Something went wrong", "Setup couldn't finish."),
            Page::UWorking => ("Uninstalling", "Please wait while GitCraft is removed."),
            _ => ("", ""),
        }
    }
}

fn big_button(text: &str, fill: Option<Color32>) -> Button<'_> {
    let rt = RichText::new(text).size(14.5);
    let b = match fill {
        Some(f) => Button::new(rt.strong().color(Color32::WHITE)).fill(f),
        None => Button::new(rt).stroke(Stroke::new(1.0_f32, BORDER)),
    };
    b.min_size(Vec2::new(96.0, 34.0))
}

impl eframe::App for SetupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        let mut next: Option<Page> = None;
        let mut close = false;
        let mut do_install = false;
        let mut do_uninstall = false;

        // Bottom button bar
        egui::TopBottomPanel::bottom("buttons")
            .frame(egui::Frame::new().fill(PANEL).inner_margin(Margin::symmetric(18, 12)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let busy = matches!(self.page, Page::Working | Page::UWorking);
                    match self.page {
                        Page::Done => {
                            if ui.add(big_button("Finish", Some(GREEN))).clicked() {
                                if self.open_guide_after {
                                    let installed = self
                                        .installed
                                        .as_ref()
                                        .map(|exe| exe.with_file_name(crate::guide::PDF_NAME))
                                        .filter(|p| p.exists());
                                    let _ = match installed {
                                        Some(p) => crate::guide::open_file(&p),
                                        None => crate::guide::open().map(|_| ()),
                                    };
                                }
                                if self.launch_after {
                                    if let Some(exe) = &self.installed {
                                        install::launch(exe);
                                    }
                                }
                                close = true;
                            }
                        }
                        Page::UDone => {
                            if ui.add(big_button("Close", Some(GREEN))).clicked() {
                                close = true;
                            }
                        }
                        Page::UConfirm => {
                            if ui.add(big_button("Cancel", None)).clicked() {
                                close = true;
                            }
                            if ui.add(big_button("Uninstall", Some(RED_BG))).clicked() {
                                do_uninstall = true;
                            }
                        }
                        Page::Failed => {
                            if ui.add(big_button("Cancel", None)).clicked() {
                                close = true;
                            }
                            if ui.add(big_button("Retry", Some(GREEN))).clicked() {
                                do_install = true;
                            }
                        }
                        _ => {
                            if ui.add_enabled(!busy, big_button("Cancel", None)).clicked() {
                                close = true;
                            }
                            ui.add_space(10.0);
                            let (label, fill) = if self.page == Page::Ready {
                                ("Install", Some(GREEN))
                            } else {
                                ("Next  >", Some(Color32::from_rgb(31, 111, 235)))
                            };
                            let can_next = match self.page {
                                Page::Location => {
                                    let p = PathBuf::from(self.dir.trim());
                                    !self.dir.trim().is_empty() && p.is_absolute()
                                }
                                Page::Working => false,
                                _ => true,
                            };
                            if ui.add_enabled(can_next, big_button(label, fill)).clicked() {
                                match self.page {
                                    Page::Welcome => next = Some(Page::Location),
                                    Page::Location => next = Some(Page::Options),
                                    Page::Options => next = Some(Page::Ready),
                                    Page::Ready => do_install = true,
                                    _ => {}
                                }
                            }
                            let back = match self.page {
                                Page::Location => Some(Page::Welcome),
                                Page::Options => Some(Page::Location),
                                Page::Ready => Some(Page::Options),
                                _ => None,
                            };
                            if ui.add_enabled(back.is_some() && !busy, big_button("<  Back", None)).clicked() {
                                next = back;
                            }
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new(format!("{APP_NAME} {VERSION}")).size(12.0).color(WEAK));
                    });
                });
            });

        // Left banner (welcome / finish pages) or top header (inner pages)
        if self.has_banner() {
            egui::SidePanel::left("banner")
                .exact_width(200.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(GREEN_DARK))
                .show(ctx, |ui| {
                    let r = ui.max_rect();
                    // soft vertical gradient
                    let steps = 24;
                    for i in 0..steps {
                        let t = i as f32 / steps as f32;
                        let y0 = r.top() + r.height() * t;
                        let y1 = r.top() + r.height() * (t + 1.0 / steps as f32) + 1.0;
                        let c = lerp(GREEN, GREEN_DARK, t);
                        ui.painter().rect_filled(
                            egui::Rect::from_min_max(egui::pos2(r.left(), y0), egui::pos2(r.right(), y1)),
                            CornerRadius::ZERO,
                            c,
                        );
                    }
                    let logo_rect = egui::Rect::from_center_size(egui::pos2(r.center().x, r.top() + 120.0), Vec2::splat(96.0));
                    ui.painter().rect_filled(logo_rect.expand(6.0), CornerRadius::same(28), Color32::from_white_alpha(30));
                    logo(ui.painter(), logo_rect);
                    ui.painter().text(
                        egui::pos2(r.center().x, r.top() + 196.0),
                        egui::Align2::CENTER_CENTER,
                        "GitCraft",
                        egui::FontId::proportional(16.0),
                        Color32::WHITE,
                    );
                    ui.painter().text(
                        egui::pos2(r.center().x, r.top() + 218.0),
                        egui::Align2::CENTER_CENTER,
                        "Push & pull your projects",
                        egui::FontId::proportional(12.0),
                        Color32::from_white_alpha(190),
                    );
                });
        } else {
            let (title, sub) = self.header();
            egui::TopBottomPanel::top("header")
                .frame(egui::Frame::new().fill(PANEL).inner_margin(Margin::symmetric(22, 14)).stroke(Stroke::new(1.0_f32, BORDER)))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(title).size(17.0).strong().color(TEXT));
                            ui.label(RichText::new(sub).color(WEAK));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(44.0), egui::Sense::hover());
                            logo(ui.painter(), r);
                        });
                    });
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(28, 22)))
            .show(ctx, |ui| self.page_body(ui, &mut next));

        if let Some(p) = next {
            self.page = p;
        }
        if do_install {
            self.start_install();
        }
        if do_uninstall {
            self.start_uninstall();
        }
        if close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        if let Some(s) = &mut self.shot {
            s.tick(ctx);
        }
    }
}

impl SetupApp {
    fn page_body(&mut self, ui: &mut egui::Ui, _next: &mut Option<Page>) {
        let p = |ui: &mut egui::Ui, t: &str| {
            ui.label(RichText::new(t).color(TEXT));
            ui.add_space(4.0);
        };
        match self.page {
            Page::Welcome => {
                ui.add_space(6.0);
                ui.label(RichText::new("Welcome to the GitCraft Setup").size(22.0).strong().color(TEXT));
                ui.add_space(12.0);
                p(ui, &format!("This will install GitCraft {VERSION} on your computer."));
                p(ui, "GitCraft keeps folders on your PC in step with your projects on GitHub: clone, pull, push, branch and merge with a few clicks.");
                p(ui, "It's installed just for you, so no administrator password is needed.");
                if let Some(ex) = &self.existing {
                    ui.add_space(6.0);
                    note(
                        ui,
                        YELLOW,
                        &format!(
                            "GitCraft is already installed in {}. Continuing will update it — your projects and settings are kept.",
                            ex.display()
                        ),
                    );
                }
                ui.add_space(10.0);
                ui.label(RichText::new("Click Next to continue, or Cancel to exit Setup.").color(WEAK));
            }
            Page::Location => {
                p(ui, "Setup will install GitCraft into the following folder.");
                p(ui, "To use a different folder, click Browse.");
                ui.add_space(8.0);
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(big_button("Browse…", None)).clicked() {
                        let mut d = rfd::FileDialog::new().set_title("Choose where to install GitCraft");
                        let start = PathBuf::from(self.dir.trim());
                        if let Some(parent) = start.parent() {
                            if parent.is_dir() {
                                d = d.set_directory(parent);
                            }
                        }
                        if let Some(folder) = d.pick_folder() {
                            // Like traditional setups, install into a named subfolder.
                            let named = if folder.ends_with(APP_NAME) { folder } else { folder.join(APP_NAME) };
                            self.dir = named.display().to_string();
                        }
                    }
                    ui.add(TextEdit::singleline(&mut self.dir).desired_width(ui.available_width()).font(egui::TextStyle::Body));
                });
                ui.add_space(10.0);
                let mb = std::env::current_exe()
                    .ok()
                    .and_then(|e| std::fs::metadata(e).ok())
                    .map(|m| (m.len() as f64 / 1_048_576.0).ceil() as u64)
                    .unwrap_or(20);
                ui.label(RichText::new(format!("At least {mb} MB of free disk space is required.")).color(WEAK));
                if !PathBuf::from(self.dir.trim()).is_absolute() {
                    ui.label(RichText::new("Enter a full folder path, like C:\\Users\\you\\Apps\\GitCraft").color(RED));
                }
            }
            Page::Options => {
                p(ui, "Choose the extras you'd like, then click Next.");
                ui.add_space(8.0);
                option(ui, &mut self.start_menu, "Add to the Start menu", "Find GitCraft and its how-to guide under Start > All apps.");
                option(ui, &mut self.desktop, "Create a desktop icon", "A shortcut on your desktop to open it with a double-click.");
                option(
                    ui,
                    &mut self.autostart,
                    "Open GitCraft when Windows starts",
                    "Handy if you push and pull every day.",
                );
            }
            Page::Ready => {
                p(ui, "Click Install to continue, or Back to change anything.");
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        summary(ui, "Install folder", &self.dir);
                        summary(ui, "Start menu", yes_no(self.start_menu));
                        summary(ui, "Desktop icon", yes_no(self.desktop));
                        summary(ui, "Start with Windows", yes_no(self.autostart));
                        summary(ui, "How-to guide", "Included (PDF, also opens from the app's Help button)");
                    });
            }
            Page::Working | Page::UWorking => {
                let total = if self.page == Page::Working { INSTALL_STEPS } else { 5.0 };
                let frac = (self.steps.len() as f32 / total).min(1.0);
                ui.add_space(10.0);
                ui.label(RichText::new(self.steps.last().cloned().unwrap_or_else(|| "Starting…".into())).color(TEXT));
                ui.add_space(6.0);
                ui.add(egui::ProgressBar::new(frac).desired_height(18.0).fill(GREEN));
                ui.add_space(12.0);
                for s in &self.steps {
                    ui.label(RichText::new(format!("✔  {s}")).size(12.5).color(WEAK));
                }
            }
            Page::Done => {
                ui.add_space(6.0);
                ui.label(RichText::new("GitCraft is installed").size(22.0).strong().color(TEXT));
                ui.add_space(12.0);
                p(ui, "Setup has finished installing GitCraft on your computer.");
                let where_ = match (self.start_menu, self.desktop) {
                    (true, true) => "You can open it from the Start menu or the desktop icon.",
                    (true, false) => "You can open it from the Start menu.",
                    (false, true) => "You can open it from the desktop icon.",
                    (false, false) => "You can open it from the install folder.",
                };
                p(ui, where_);
                p(ui, "To remove it later, use Settings > Apps > Installed apps.");
                ui.add_space(10.0);
                ui.checkbox(&mut self.launch_after, RichText::new("Open GitCraft now").color(TEXT));
                ui.checkbox(&mut self.open_guide_after, RichText::new("Open the how-to guide").color(TEXT));
            }
            Page::Failed => {
                note(ui, RED, &self.error);
                ui.add_space(10.0);
                ui.label(RichText::new("Press Retry to try again, or Cancel to exit Setup.").color(WEAK));
            }
            Page::UConfirm => {
                ui.add_space(6.0);
                ui.label(RichText::new("Uninstall GitCraft").size(22.0).strong().color(TEXT));
                ui.add_space(12.0);
                p(ui, "This removes GitCraft, its shortcuts and its entry in Installed apps.");
                note(
                    ui,
                    GREEN_TXT,
                    "Your project folders and files are not touched — they stay exactly where they are, and nothing changes on GitHub.",
                );
                ui.add_space(10.0);
                ui.checkbox(
                    &mut self.remove_settings,
                    RichText::new("Also delete the app's saved project list and sign-in tokens").color(TEXT),
                );
                ui.label(
                    RichText::new("Leave this unticked if you might install it again — your projects will be waiting.")
                        .size(12.0)
                        .color(WEAK),
                );
            }
            Page::UDone => {
                ui.add_space(6.0);
                ui.label(RichText::new("GitCraft was removed").size(22.0).strong().color(TEXT));
                ui.add_space(12.0);
                p(ui, "It has been removed from your computer.");
                p(ui, "Your project folders are still where you left them.");
            }
        }
    }
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

fn yes_no(b: bool) -> &'static str {
    if b { "Yes" } else { "No" }
}

fn summary(ui: &mut egui::Ui, k: &str, v: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{k}:")).color(WEAK));
        ui.label(RichText::new(v).strong().color(TEXT));
    });
}

fn option(ui: &mut egui::Ui, value: &mut bool, title: &str, desc: &str) {
    ui.checkbox(value, RichText::new(title).size(15.0).color(TEXT));
    ui.add_space(-6.0);
    ui.indent(title, |ui| {
        ui.label(RichText::new(desc).size(12.5).color(WEAK));
    });
    ui.add_space(12.0);
}

fn note(ui: &mut egui::Ui, color: Color32, text: &str) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0_f32, color.gamma_multiply(0.6)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).color(color));
        });
}
