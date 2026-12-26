use crate::git::{self, Check, FolderState, LogKind, Msg, Op};
use crate::store::{self, Project, Store};
use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, CursorIcon, FontId, Layout, Margin,
    RichText, Sense, Stroke, TextEdit, Vec2,
};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const BG: Color32 = Color32::from_rgb(13, 17, 23);
const PANEL: Color32 = Color32::from_rgb(22, 27, 34);
const CARD: Color32 = Color32::from_rgb(22, 27, 34);
const BORDER: Color32 = Color32::from_rgb(48, 54, 61);
const INPUT: Color32 = Color32::from_rgb(13, 17, 23);
const TEXT: Color32 = Color32::from_rgb(230, 237, 243);
const WEAK: Color32 = Color32::from_rgb(139, 148, 158);
const GREEN: Color32 = Color32::from_rgb(35, 134, 54);
const GREEN_TXT: Color32 = Color32::from_rgb(63, 185, 80);
const RED: Color32 = Color32::from_rgb(248, 81, 73);
const RED_BG: Color32 = Color32::from_rgb(103, 6, 12);
const BLUE: Color32 = Color32::from_rgb(31, 111, 235);
const LINK: Color32 = Color32::from_rgb(88, 166, 255);
const YELLOW: Color32 = Color32::from_rgb(210, 153, 34);
const SELECTED: Color32 = Color32::from_rgb(28, 47, 74);
const HOVER: Color32 = Color32::from_rgb(33, 38, 45);
const LOG_BG: Color32 = Color32::from_rgb(1, 4, 9);

const TOKEN_HELP_URL: &str =
    "https://github.com/settings/personal-access-tokens/new";
const NEW_REPO_URL: &str = "https://github.com/new";

enum Action {
    /// The + button: ask "new project or clone?"
    Add,
    AddNew,
    AddClone,
    CloneBrowse,
    CloneNow,
    OpenBranches(DialogKind),
    Select(usize),
    Run(Op),
    AskRemove,
    Remove(usize),
    Browse,
    OpenFolder(String),
    OpenUrl(String),
    /// Open the how-to guide PDF (Help button, F1).
    OpenGuide,
}

enum AddDialog {
    Choose,
    Clone {
        url: String,
        parent: String,
        token: String,
        show_token: bool,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum DialogKind {
    Branch,
    Merge,
}

struct BranchDialog {
    kind: DialogKind,
    project_id: String,
    new_name: String,
    merge_from: String,
}

use crate::shot::Shot;

pub struct GitCraftApp {
    store: Store,
    selected: Option<usize>,
    token_input: String,
    token_for: Option<String>,
    token_dirty: bool,
    show_token: bool,
    log: Vec<(LogKind, String)>,
    checks: Vec<Check>,
    checks_for: Option<String>,
    busy: Option<(String, Op)>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    confirm_remove: Option<usize>,
    banner: Option<(bool, String)>,
    dirty: bool,
    focus_name: bool,
    folder_cache: Option<(String, Instant, FolderState)>,
    shot: Option<Shot>,
    demo: bool,
    add_dialog: Option<AddDialog>,
    branch_dialog: Option<BranchDialog>,
    branches: Option<(String, git::BranchInfo)>,
    branch_error: Option<String>,
    /// Picture-only: scroll the settings down this far (for the how-to guide).
    preview_scroll: Option<f32>,
}

impl GitCraftApp {
    pub fn new(cc: &eframe::CreationContext<'_>, shot: Option<PathBuf>) -> Self {
        setup_style(&cc.egui_ctx);
        let (tx, rx) = channel();
        let demo = shot.is_some();
        let mut app = GitCraftApp {
            store: if demo { demo_store() } else { store::load() },
            selected: None,
            token_input: String::new(),
            token_for: None,
            token_dirty: false,
            show_token: false,
            log: Vec::new(),
            checks: Vec::new(),
            checks_for: None,
            busy: None,
            tx,
            rx,
            confirm_remove: None,
            banner: None,
            dirty: false,
            focus_name: false,
            folder_cache: None,
            shot: shot.map(Shot::new),
            demo,
            add_dialog: None,
            branch_dialog: None,
            branches: None,
            branch_error: None,
            preview_scroll: None,
        };
        let preview = if demo { std::env::var("GITCRAFT_PREVIEW").unwrap_or_default() } else { String::new() };
        if preview == "empty" {
            app.store.projects.clear();
            app.store.selected = None;
        }
        if preview == "unset" || preview == "problem" {
            let i = if preview == "unset" { 3 } else { 2 };
            app.store.selected = app.store.projects.get(i).map(|p| p.id.clone());
        }
        app.selected = app
            .store
            .selected
            .as_ref()
            .and_then(|id| app.store.projects.iter().position(|p| &p.id == id))
            .or(if app.store.projects.is_empty() { None } else { Some(0) });
        app.load_token();
        if demo && preview == "empty" {
            app.log(LogKind::Info, "Welcome! Pick a project on the left, or press + to add one.");
        } else if demo && (preview == "unset" || preview == "problem") {
            app.fill_demo_activity();
            app.checks.clear();
            app.checks_for = app.current_id();
            if preview == "unset" {
                app.banner = None;
                app.log.clear();
                app.log(LogKind::Info, "Fill in the fields marked * and press Test connection.");
            } else {
                let c = |l: &str, s: Option<bool>, d: &str| Check { label: l.into(), state: s, detail: d.into() };
                app.checks = vec![
                    c("Git on this PC", Some(true), "git version 2.47.1.windows.1"),
                    c("Repository address", Some(true), "sample-user / game-jam on github.com"),
                    c("Sign-in", Some(true), "Token works — signed in as sample-user"),
                    c("Project on GitHub", Some(true), "Public project · main branch 'main' · you can push"),
                    c("Folder on this PC", Some(true), "Linked to this GitHub project — ready"),
                ];
                app.log.clear();
                app.log(LogKind::Info, "── Pushing to GitHub · Game Jam 2026 ──");
                app.log(LogKind::Cmd, "git push origin main");
                app.log(LogKind::Out, "! [rejected]        main -> main (fetch first)");
                app.log(LogKind::Bad, "GitHub has changes you don't have yet. Pull first, then push again.");
                app.banner = Some((false, "GitHub has changes you don't have yet. Pull first, then push again.".into()));
            }
        } else if demo {
            if let Some(rest) = preview.strip_prefix("scroll") {
                app.preview_scroll = Some(rest.trim_start_matches(':').parse().unwrap_or(560.0));
            }
            app.fill_demo_activity();
            // Picture-only: the best-practice workflow in the how-to guide.
            if preview == "onbranch" || preview == "merged" {
                let on_branch = preview == "onbranch";
                let branch = if on_branch { "new-menu" } else { "main" };
                if let Some(i) = app.selected {
                    app.store.projects[i].branch = branch.into();
                    app.store.projects[i].last_message = if on_branch {
                        "Pushed your changes to GitHub (new-menu)".into()
                    } else {
                        "Merged 'new-menu' into 'main'. Press Push to send it to GitHub.".into()
                    };
                }
                if let Some((_, info)) = app.branches.as_mut() {
                    info.current = branch.into();
                }
                for c in app.checks.iter_mut().filter(|c| c.label == "Branch") {
                    c.detail = format!("'{branch}' found on GitHub");
                }
                app.log.clear();
                let lines: Vec<(LogKind, &str)> = if on_branch {
                    vec![
                        (LogKind::Cmd, "git checkout -b new-menu"),
                        (LogKind::Good, "Created branch 'new-menu' from 'main' and switched to it. Push to put it on GitHub."),
                        (LogKind::Info, "── Pushing to GitHub · Portfolio Website ──"),
                        (LogKind::Cmd, "git commit -m \"Added the new menu\""),
                        (LogKind::Cmd, "git push -u origin HEAD:refs/heads/new-menu"),
                        (LogKind::Good, "Pushed your changes to GitHub (new-menu)"),
                    ]
                } else {
                    vec![
                        (LogKind::Good, "Switched to branch 'main' — your folder now shows its files"),
                        (LogKind::Info, "First getting the latest 'main' from GitHub"),
                        (LogKind::Cmd, "git merge --no-edit origin/new-menu"),
                        (LogKind::Good, "Merged 'new-menu' into 'main'. Press Push to send it to GitHub."),
                    ]
                };
                for (k, l) in lines {
                    app.log(k, l);
                }
                app.banner = Some((
                    true,
                    if on_branch {
                        "Pushed your changes to GitHub (new-menu)".into()
                    } else {
                        "Merged 'new-menu' into 'main'. Press Push to send it to GitHub.".into()
                    },
                ));
            }
            // Picture-only preview of a dialog (used to check how they look).
            let id = app.current_id().unwrap_or_default();
            app.branches = Some((
                id.clone(),
                git::BranchInfo {
                    current: "main".into(),
                    local: vec!["main".into(), "new-menu".into()],
                    remote: vec!["main".into(), "new-menu".into(), "dark-mode".into()],
                    merging: false,
                },
            ));
            let bd = |kind| BranchDialog {
                kind,
                project_id: id.clone(),
                new_name: String::new(),
                merge_from: "new-menu".into(),
            };
            match std::env::var("GITCRAFT_PREVIEW").unwrap_or_default().as_str() {
                "add" => app.add_dialog = Some(AddDialog::Choose),
                "clone" => {
                    app.add_dialog = Some(AddDialog::Clone {
                        url: "https://github.com/sample-user/weather-app".into(),
                        parent: "C:\\Users\\you\\Documents\\GitHub".into(),
                        token: String::new(),
                        show_token: false,
                    })
                }
                "branch" => {
                    app.banner = None;
                    app.branch_dialog = Some(bd(DialogKind::Branch))
                }
                "merge" => {
                    app.banner = None;
                    app.branch_dialog = Some(bd(DialogKind::Merge))
                }
                _ => {}
            }
        } else {
            app.log(LogKind::Info, "Welcome! Pick a project on the left, or press + to add one.");
        }
        app
    }

    fn log(&mut self, kind: LogKind, s: impl Into<String>) {
        self.log.push((kind, s.into()));
        if self.log.len() > 3000 {
            self.log.drain(0..500);
        }
    }

    fn current_id(&self) -> Option<String> {
        self.selected
            .and_then(|i| self.store.projects.get(i))
            .map(|p| p.id.clone())
    }

    fn load_token(&mut self) {
        let id = self.current_id();
        if id == self.token_for {
            return;
        }
        self.token_input = match (&id, self.demo) {
            (Some(_), true) => "github_pat_demo_token_value".into(),
            (Some(id), false) => store::token_get(id).unwrap_or_default(),
            _ => String::new(),
        };
        self.token_for = id;
        self.token_dirty = false;
        self.show_token = false;
    }

    fn flush_token(&mut self) {
        if !self.token_dirty || self.demo {
            self.token_dirty = false;
            return;
        }
        if let Some(id) = &self.token_for {
            if let Err(e) = store::token_set(id, self.token_input.trim()) {
                let msg = format!("Couldn't save the token securely: {e}");
                self.log(LogKind::Bad, msg.clone());
                self.banner = Some((false, msg));
            }
        }
        self.token_dirty = false;
    }

    fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Log(k, s) => self.log(k, s),
                Msg::Check(c) => self.checks.push(c),
                Msg::Branches { project_id, info } => {
                    if let Some(d) = &mut self.branch_dialog {
                        if d.project_id == project_id && d.merge_from.is_empty() {
                            d.merge_from = info
                                .all()
                                .into_iter()
                                .find(|b| *b != info.current)
                                .unwrap_or_default();
                        }
                    }
                    self.branch_error = None;
                    self.branches = Some((project_id, info));
                }
                Msg::BranchChanged { project_id, branch } => {
                    if let Some(p) = self.store.projects.iter_mut().find(|p| p.id == project_id) {
                        if p.branch != branch {
                            p.branch = branch;
                            self.dirty = true;
                        }
                    }
                }
                Msg::Done {
                    project_id,
                    ok,
                    summary,
                } => {
                    let was_branch_op = matches!(
                        self.busy.as_ref().map(|b| &b.1),
                        Some(Op::Branches | Op::Switch(_) | Op::CreateBranch(_) | Op::Merge(_) | Op::AbortMerge)
                    );
                    if was_branch_op {
                        if ok {
                            if let Some(d) = &mut self.branch_dialog {
                                d.new_name.clear();
                            }
                        } else {
                            self.branch_error = Some(summary.clone());
                        }
                    }
                    if let Some(p) = self.store.projects.iter_mut().find(|p| p.id == project_id) {
                        p.last_ok = Some(ok);
                        p.last_message = summary.clone();
                        p.last_time = store::now();
                        self.dirty = true;
                    }
                    if self.current_id().as_deref() == Some(project_id.as_str()) {
                        self.banner = Some((ok, summary));
                    }
                    self.busy = None;
                    self.folder_cache = None;
                }
            }
        }
    }

    fn folder_state(&mut self, path: &str) -> FolderState {
        let fresh = matches!(&self.folder_cache, Some((p, t, _)) if p == path && t.elapsed() < Duration::from_millis(1500));
        if !fresh {
            let st = if self.demo {
                if path.is_empty() { FolderState::Unset } else { FolderState::GitRepo }
            } else {
                git::folder_state(&PathBuf::from(path))
            };
            self.folder_cache = Some((path.to_string(), Instant::now(), st));
        }
        self.folder_cache.as_ref().map(|c| c.2).unwrap_or(FolderState::Unset)
    }

    fn start(&mut self, op: Op) {
        if self.busy.is_some() {
            return;
        }
        self.flush_token();
        let Some(i) = self.selected else { return };
        let p = self.store.projects[i].clone();
        let mut missing = Vec::new();
        let repo = match git::parse_repo(&p.repo_url) {
            Ok(r) => Some(r),
            Err(e) => {
                missing.push(e);
                None
            }
        };
        if p.branch.trim().is_empty() {
            missing.push("Enter a branch (usually 'main')".into());
        }
        if op != Op::Test && p.local_folder.trim().is_empty() {
            missing.push("Choose a folder on this PC".into());
        }
        if !missing.is_empty() || repo.is_none() {
            let msg = missing.join(" · ");
            self.banner = Some((false, msg.clone()));
            self.log(LogKind::Bad, msg);
            return;
        }
        if op == Op::Test {
            self.checks.clear();
            self.checks_for = Some(p.id.clone());
        }
        self.banner = None;
        self.branch_error = None;
        self.log(LogKind::Info, format!("── {} · {} ──", op.label(), p.name));
        self.busy = Some((p.id.clone(), op.clone()));
        if self.demo {
            return;
        }
        let job = git::Job {
            op,
            project_id: p.id.clone(),
            repo: repo.unwrap(),
            branch: p.branch.trim().to_string(),
            folder: PathBuf::from(p.local_folder.trim()),
            username: p.username.trim().to_string(),
            token: self.token_input.trim().to_string(),
            author_name: p.author_name.clone(),
            author_email: p.author_email.clone(),
            message: p.commit_message.clone(),
        };
        git::spawn(job, self.tx.clone());
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Add => self.add_dialog = Some(AddDialog::Choose),
            Action::AddClone => {
                self.add_dialog = Some(AddDialog::Clone {
                    url: String::new(),
                    parent: store::default_projects_dir().display().to_string(),
                    token: String::new(),
                    show_token: false,
                })
            }
            Action::CloneBrowse => {
                if let Some(AddDialog::Clone { parent, .. }) = &mut self.add_dialog {
                    let mut dialog = rfd::FileDialog::new().set_title("Choose where to save the cloned project");
                    let start = PathBuf::from(parent.as_str());
                    if start.is_dir() {
                        dialog = dialog.set_directory(&start);
                    }
                    if let Some(folder) = dialog.pick_folder() {
                        *parent = folder.display().to_string();
                    }
                }
            }
            Action::CloneNow => {
                let Some(AddDialog::Clone { url, parent, token, .. }) = self.add_dialog.take() else { return };
                let Ok(info) = git::parse_repo(&url) else { return };
                self.flush_token();
                let mut p = Project::new(self.store.projects.len() + 1);
                p.name = info.name.clone();
                p.repo_url = url.trim().to_string();
                p.local_folder = PathBuf::from(parent.trim()).join(&info.name).display().to_string();
                self.store.projects.push(p);
                self.selected = Some(self.store.projects.len() - 1);
                self.banner = None;
                self.dirty = true;
                self.load_token();
                if !token.trim().is_empty() {
                    self.token_input = token.trim().to_string();
                    self.token_dirty = true;
                    self.flush_token();
                }
                self.start(Op::Pull);
            }
            Action::OpenBranches(kind) => {
                let Some(id) = self.current_id() else { return };
                self.branch_error = None;
                self.banner = None;
                if self.branches.as_ref().map(|b| b.0 != id).unwrap_or(false) {
                    self.branches = None;
                }
                self.branch_dialog = Some(BranchDialog {
                    kind,
                    project_id: id,
                    new_name: String::new(),
                    merge_from: String::new(),
                });
                if self.busy.is_none() {
                    self.start(Op::Branches);
                }
            }
            Action::AddNew => {
                self.add_dialog = None;
                self.flush_token();
                let p = Project::new(self.store.projects.len() + 1);
                self.store.projects.push(p);
                self.selected = Some(self.store.projects.len() - 1);
                self.focus_name = true;
                self.banner = None;
                self.dirty = true;
                self.load_token();
            }
            Action::Select(i) => {
                if self.selected != Some(i) {
                    self.flush_token();
                    self.selected = Some(i);
                    self.banner = None;
                    self.dirty = true;
                    self.load_token();
                }
            }
            Action::Run(op) => self.start(op),
            Action::AskRemove => self.confirm_remove = self.selected,
            Action::Remove(i) => {
                if i < self.store.projects.len() {
                    let p = self.store.projects.remove(i);
                    if !self.demo {
                        let _ = store::token_set(&p.id, "");
                    }
                    let folder = if p.local_folder.is_empty() {
                        String::new()
                    } else {
                        format!(" Files in {} were left untouched.", p.local_folder)
                    };
                    self.log(LogKind::Info, format!("Removed '{}' from the app.{}", p.name, folder));
                    self.selected = if self.store.projects.is_empty() {
                        None
                    } else {
                        Some(i.min(self.store.projects.len() - 1))
                    };
                    self.token_for = Some(String::new());
                    self.token_dirty = false;
                    self.load_token();
                    self.banner = None;
                    self.dirty = true;
                }
                self.confirm_remove = None;
            }
            Action::Browse => {
                let Some(i) = self.selected else { return };
                let current = self.store.projects[i].local_folder.clone();
                let mut start = PathBuf::from(&current);
                while !start.as_os_str().is_empty() && !start.is_dir() {
                    if !start.pop() {
                        break;
                    }
                }
                if !start.is_dir() {
                    start = store::default_projects_dir();
                    if !start.is_dir() {
                        start = start.parent().map(PathBuf::from).unwrap_or_default();
                    }
                }
                let mut dialog = rfd::FileDialog::new()
                    .set_title("Choose where this project's files live on your PC");
                if start.is_dir() {
                    dialog = dialog.set_directory(&start);
                }
                if let Some(folder) = dialog.pick_folder() {
                    self.store.projects[i].local_folder = folder.display().to_string();
                    self.folder_cache = None;
                    self.dirty = true;
                }
            }
            Action::OpenFolder(path) => {
                if !path.is_empty() && PathBuf::from(&path).is_dir() {
                    open_in_file_manager(&path);
                } else {
                    self.banner = Some((false, "That folder doesn't exist yet — pull first to create it".into()));
                }
            }
            Action::OpenUrl(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            Action::OpenGuide => {
                if self.demo {
                    return;
                }
                match crate::guide::open() {
                    Ok(path) => self.log(LogKind::Info, format!("Opened the how-to guide: {}", path.display())),
                    Err(e) => {
                        self.log(LogKind::Bad, e.clone());
                        self.banner = Some((false, e));
                    }
                }
            }
        }
    }

    // ───────────────────────────── left: project list ─────────────────────────────

    fn sidebar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
            logo(ui.painter(), r);
            ui.vertical(|ui| {
                ui.label(RichText::new("GitCraft").strong().size(16.0).color(TEXT));
                ui.label(RichText::new("Push & pull your projects").size(11.5).color(WEAK));
            });
        });
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("PROJECTS").size(11.5).strong().color(WEAK));
            ui.label(RichText::new(format!("{}", self.store.projects.len())).size(11.5).color(WEAK));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let add = ui
                    .add(
                        Button::new(RichText::new("+").size(19.0).strong().color(Color32::WHITE))
                            .fill(GREEN)
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(32.0, 28.0)),
                    )
                    .on_hover_text("Add a project");
                if add.clicked() {
                    actions.push(Action::Add);
                }
            });
        });
        ui.add_space(6.0);

        let list_height = (ui.available_height() - 92.0).max(60.0);
        egui::ScrollArea::vertical()
            .max_height(list_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.store.projects.is_empty() {
                    ui.add_space(12.0);
                    ui.label(RichText::new("No projects yet.").color(TEXT));
                    ui.label(RichText::new("Press + to add your first one.").color(WEAK));
                }
                for (i, p) in self.store.projects.iter().enumerate() {
                    let selected = self.selected == Some(i);
                    let width = ui.available_width();
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 50.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let painter = ui.painter();
                    let fill = if selected {
                        SELECTED
                    } else if resp.hovered() {
                        HOVER
                    } else {
                        Color32::TRANSPARENT
                    };
                    painter.rect_filled(rect, CornerRadius::same(6), fill);
                    if selected {
                        let bar = egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 8.0), Vec2::new(3.0, rect.height() - 16.0));
                        painter.rect_filled(bar, CornerRadius::same(2), BLUE);
                    }
                    let dot = match p.last_ok {
                        Some(true) => GREEN_TXT,
                        Some(false) => RED,
                        None => Color32::from_rgb(72, 79, 88),
                    };
                    let busy_here = self.busy.as_ref().map(|b| b.0 == p.id).unwrap_or(false);
                    painter.circle_filled(egui::pos2(rect.left() + 17.0, rect.center().y), 4.5, if busy_here { YELLOW } else { dot });
                    let name = if p.name.trim().is_empty() { "Untitled project" } else { p.name.trim() };
                    painter.text(
                        egui::pos2(rect.left() + 32.0, rect.center().y - 9.0),
                        Align2::LEFT_CENTER,
                        truncate(name, 26),
                        FontId::proportional(14.5),
                        TEXT,
                    );
                    let sub = match git::parse_repo(&p.repo_url) {
                        Ok(r) => format!("{}/{}", r.owner, r.name),
                        Err(_) => "Not set up yet".into(),
                    };
                    painter.text(
                        egui::pos2(rect.left() + 32.0, rect.center().y + 10.0),
                        Align2::LEFT_CENTER,
                        truncate(&sub, 32),
                        FontId::proportional(12.0),
                        WEAK,
                    );
                    if resp.clicked() {
                        actions.push(Action::Select(i));
                    }
                    ui.add_space(2.0);
                }
            });

        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            ui.add_space(2.0);
            if ui
                .add(egui::Label::new(RichText::new("Open the app's data folder").size(11.5).color(LINK)).sense(Sense::click()))
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                let dir = store::data_dir();
                let _ = std::fs::create_dir_all(&dir);
                actions.push(Action::OpenFolder(dir.display().to_string()));
            }
            ui.label(RichText::new("Projects are saved on this PC automatically").size(11.5).color(WEAK));
            ui.add_space(8.0);
            let help = ui
                .add(
                    Button::new(RichText::new("?   How-to guide").size(14.0).color(TEXT))
                        .fill(Color32::from_rgb(33, 38, 45))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(55, 62, 71)))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(Vec2::new(ui.available_width(), 34.0)),
                )
                .on_hover_text("Open the GitCraft how-to guide (PDF) · F1");
            if help.clicked() {
                actions.push(Action::OpenGuide);
            }
        });
    }

    // ───────────────────────────── right: setup form ─────────────────────────────

    fn welcome(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.22);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
            logo(ui.painter(), r);
            ui.add_space(12.0);
            ui.label(RichText::new("Welcome to GitCraft").size(26.0).strong().color(TEXT));
            ui.add_space(6.0);
            ui.label(RichText::new("Keep folders on your PC in step with your projects on GitHub.").color(WEAK));
            ui.add_space(18.0);
            for (n, s) in [
                "Press + and give your project a name",
                "Paste its GitHub address and choose a folder on this PC",
                "Test the connection, then Pull to download or Push to upload",
            ]
            .iter()
            .enumerate()
            {
                ui.label(RichText::new(format!("{}.  {}", n + 1, s)).color(TEXT));
            }
            ui.add_space(20.0);
            if ui
                .add(
                    Button::new(RichText::new("+  Add a project").size(16.0).strong().color(Color32::WHITE))
                        .fill(GREEN)
                        .min_size(Vec2::new(180.0, 40.0)),
                )
                .clicked()
            {
                actions.push(Action::Add);
            }
            ui.add_space(14.0);
            if ui
                .add(egui::Label::new(RichText::new("New to GitCraft? Read the how-to guide").color(LINK)).sense(Sense::click()))
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(Action::OpenGuide);
            }
        });
    }

    fn editor(&mut self, ui: &mut egui::Ui, idx: usize, actions: &mut Vec<Action>) {
        let original = self.store.projects[idx].clone();
        let mut p = original.clone();
        let repo = git::parse_repo(&p.repo_url);
        let busy = self.busy.clone();
        let busy_here = busy.as_ref().map(|b| b.0 == p.id).unwrap_or(false);

        // Title row
        ui.horizontal(|ui| {
            let title = if p.name.trim().is_empty() { "Untitled project" } else { p.name.trim() };
            ui.label(RichText::new(title).size(24.0).strong().color(TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let rm = ui.add(
                    Button::new(RichText::new("🗑  Remove from app").color(RED))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0_f32, BORDER)),
                );
                if rm.on_hover_text("Removes it from this list only. Your files stay on your PC and on GitHub.").clicked() {
                    actions.push(Action::AskRemove);
                }
                if let Ok(r) = &repo {
                    if ui.add(Button::new("🌐  Open on GitHub").stroke(Stroke::new(1.0_f32, BORDER))).clicked() {
                        actions.push(Action::OpenUrl(r.web_url()));
                    }
                }
                if ui
                    .add_enabled(!p.local_folder.is_empty(), Button::new("📁  Open folder").stroke(Stroke::new(1.0_f32, BORDER)))
                    .clicked()
                {
                    actions.push(Action::OpenFolder(p.local_folder.clone()));
                }
            });
        });
        let sub = match &repo {
            Ok(r) => format!(
                "{}/{}   ·   branch {}   ·   {}",
                r.owner,
                r.name,
                if p.branch.trim().is_empty() { "?" } else { p.branch.trim() },
                if p.local_folder.is_empty() { "no folder chosen yet" } else { p.local_folder.as_str() }
            ),
            Err(_) => "Fill in the fields below to connect this project".into(),
        };
        ui.label(RichText::new(sub).color(WEAK));
        ui.add_space(8.0);

        // Action bar
        ui.horizontal(|ui| {
            let enabled = busy.is_none();
            let b = |text: &str, fill: Color32| {
                Button::new(RichText::new(text).strong().color(Color32::WHITE).size(14.5))
                    .fill(fill)
                    .min_size(Vec2::new(0.0, 36.0))
            };
            if ui
                .add_enabled(enabled, b("🔌  Test connection", Color32::from_rgb(48, 54, 61)))
                .on_hover_text("Checks Git, your sign-in, the GitHub address and the folder")
                .clicked()
            {
                actions.push(Action::Run(Op::Test));
            }
            if ui
                .add_enabled(enabled, b("⬇  Pull from GitHub", BLUE))
                .on_hover_text("Download the latest version from GitHub into the folder on this PC")
                .clicked()
            {
                actions.push(Action::Run(Op::Pull));
            }
            if ui
                .add_enabled(enabled, b("⬆  Push to GitHub", GREEN))
                .on_hover_text("Upload the changes in the folder on this PC to GitHub")
                .clicked()
            {
                actions.push(Action::Run(Op::Push));
            }
            ui.add_space(6.0);
            if ui
                .add_enabled(enabled, b("🔀  Branch", Color32::from_rgb(110, 64, 201)))
                .on_hover_text("See, switch to or create branches (separate lines of work)")
                .clicked()
            {
                actions.push(Action::OpenBranches(DialogKind::Branch));
            }
            if ui
                .add_enabled(enabled, b("⤵  Merge", Color32::from_rgb(154, 103, 0)))
                .on_hover_text("Bring the changes from another branch into the one you're on")
                .clicked()
            {
                actions.push(Action::OpenBranches(DialogKind::Merge));
            }
            if let Some((id, op)) = &busy {
                ui.add_space(8.0);
                ui.spinner();
                let who = if *id == p.id { String::new() } else { " (another project)".into() };
                ui.label(RichText::new(format!("{}…{}", op.label(), who)).color(YELLOW));
            }
        });
        if let Some((ok, msg)) = &self.banner {
            ui.add_space(6.0);
            let (fill, fg, icon) = if *ok {
                (Color32::from_rgb(18, 38, 28), GREEN_TXT, "✔")
            } else {
                (Color32::from_rgb(45, 18, 20), RED, "✖")
            };
            egui::Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.0_f32, fg.gamma_multiply(0.5)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("{icon}  {msg}")).color(fg));
                });
        }
        ui.add_space(8.0);

        let folder_state = self.folder_state(&p.local_folder.clone());
        let mut token_changed = false;
        let mut token_lost_focus = false;
        let mut focus_name = std::mem::take(&mut self.focus_name);
        let mut show_token = self.show_token;
        let mut token = std::mem::take(&mut self.token_input);

        let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(y) = self.preview_scroll {
            scroll = scroll.vertical_scroll_offset(y);
        }
        scroll.show(ui, |ui| {
            let total = ui.available_width();
            let wide = total > 860.0;
            let left_w = if wide { (total * 0.6).floor() - 8.0 } else { total };
            let right_w = total - left_w - 30.0;

            let mut form = |ui: &mut egui::Ui, actions: &mut Vec<Action>| {
                ui.set_width(left_w);
                card(ui, "Project", |ui| {
                    field_label(ui, "Project name", true, !p.name.trim().is_empty());
                    let r = ui.add(TextEdit::singleline(&mut p.name).hint_text("e.g. My Website").desired_width(f32::INFINITY));
                    if focus_name {
                        r.request_focus();
                        focus_name = false;
                    }
                    help(ui, "How the project is shown in the list on the left. Only used in this app.");
                });
                ui.add_space(10.0);
                card(ui, "GitHub", |ui| {
                    field_label(ui, "Repository address", true, !p.repo_url.trim().is_empty());
                    let r = ui.add(
                        TextEdit::singleline(&mut p.repo_url)
                            .hint_text("https://github.com/owner/project")
                            .desired_width(f32::INFINITY),
                    );
                    match &repo {
                        Ok(info) => {
                            ui.label(
                                RichText::new(format!("✔  Owner: {}   ·   Project: {}   ·   {}", info.owner, info.name, info.host))
                                    .size(12.0)
                                    .color(GREEN_TXT),
                            );
                        }
                        Err(e) if !p.repo_url.trim().is_empty() => {
                            ui.label(RichText::new(format!("✖  {e}")).size(12.0).color(RED));
                        }
                        _ => help(ui, "Copy it from the project's page on GitHub (the green Code button). 'owner/project' works too."),
                    }
                    if r.lost_focus() {
                        if let Ok(info) = git::parse_repo(&p.repo_url) {
                            if p.local_folder.trim().is_empty() {
                                p.local_folder = store::default_projects_dir().join(&info.name).display().to_string();
                            }
                            if p.name.starts_with("New project") || p.name.trim().is_empty() {
                                p.name = info.name.clone();
                            }
                        }
                    }
                    ui.add_space(6.0);
                    field_label(ui, "Branch", true, !p.branch.trim().is_empty());
                    ui.add(TextEdit::singleline(&mut p.branch).hint_text("main").desired_width(200.0));
                    help(ui, "Which line of work to pull and push. Almost always 'main' (older projects: 'master').");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Don't have a project on GitHub yet?").size(12.0).color(WEAK));
                        if link(ui, "Create one on GitHub").clicked() {
                            actions.push(Action::OpenUrl(NEW_REPO_URL.into()));
                        }
                    });
                });
                ui.add_space(10.0);
                card(ui, "On this PC", |ui| {
                    field_label(ui, "Local folder", true, !p.local_folder.trim().is_empty());
                    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 30.0), Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(Button::new("📁  Browse…")).clicked() {
                            actions.push(Action::Browse);
                        }
                        ui.add(
                            TextEdit::singleline(&mut p.local_folder)
                                .hint_text("C:\\Users\\you\\Documents\\GitHub\\project")
                                .desired_width(ui.available_width()),
                        );
                    });
                    let (txt, col) = match folder_state {
                        FolderState::Unset => ("Choose where the project's files should live on this PC.", WEAK),
                        FolderState::Missing => ("This folder doesn't exist yet — Pull will create it and download the project.", WEAK),
                        FolderState::Empty => ("Empty folder — Pull will download the project here.", GREEN_TXT),
                        FolderState::GitRepo => ("✔  Linked with git — ready to pull and push.", GREEN_TXT),
                        FolderState::HasFiles => ("This folder has files but isn't linked yet. Push uploads them; Pull links the folder.", YELLOW),
                        FolderState::NotAFolder => ("✖  This is a file, not a folder.", RED),
                    };
                    ui.label(RichText::new(txt).size(12.0).color(col));
                    if folder_state == FolderState::HasFiles {
                        if let Ok(info) = &repo {
                            let inner = PathBuf::from(&p.local_folder).join(&info.name);
                            let label = format!("Use a new folder inside it instead: …\\{}", info.name);
                            if link(ui, &label).clicked() {
                                p.local_folder = inner.display().to_string();
                            }
                        }
                    }
                    help(ui, "Your files always stay in this folder — even if you remove the project from this app.");
                });
                ui.add_space(10.0);
                card(ui, "Sign in", |ui| {
                    field_label(ui, "GitHub username", false, true);
                    ui.add(TextEdit::singleline(&mut p.username).hint_text("your-github-name").desired_width(f32::INFINITY));
                    ui.add_space(6.0);
                    field_label(ui, "Personal access token", false, true);
                    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 30.0), Layout::right_to_left(Align::Center), |ui| {
                        let label = if show_token { "Hide" } else { "Show" };
                        if ui.add(Button::new(label).min_size(Vec2::new(70.0, 0.0))).clicked() {
                            show_token = !show_token;
                        }
                        let r = ui.add(
                            TextEdit::singleline(&mut token)
                                .password(!show_token)
                                .hint_text("github_pat_…")
                                .desired_width(ui.available_width()),
                        );
                        token_changed |= r.changed();
                        token_lost_focus |= r.lost_focus();
                    });
                    help(ui, "Needed to push, and to pull private projects. Kept safely in Windows Credential Manager, never in a plain file.");
                    ui.horizontal(|ui| {
                        if link(ui, "Create a token on GitHub").clicked() {
                            actions.push(Action::OpenUrl(TOKEN_HELP_URL.into()));
                        }
                    });
                    egui::CollapsingHeader::new(RichText::new("How do I make a token?").size(12.5).color(TEXT))
                        .id_salt("token_help")
                        .show(ui, |ui| {
                            for s in [
                                "1.  Open 'Create a token on GitHub' (sign in if asked).",
                                "2.  Give it a name like 'GitCraft' and pick an expiry date.",
                                "3.  Under Repository access, choose this project (or All repositories).",
                                "4.  Under Permissions > Contents, choose 'Read and write'.",
                                "5.  Press Generate, copy the token and paste it above.",
                            ] {
                                ui.label(RichText::new(s).size(12.5).color(WEAK));
                            }
                        });
                });
                ui.add_space(10.0);
                card(ui, "Commit details (used when pushing)", |ui| {
                    ui.horizontal(|ui| {
                        let half = (ui.available_width() - 20.0) / 2.0;
                        ui.vertical(|ui| {
                            ui.set_width(half);
                            field_label(ui, "Your name", false, true);
                            ui.add(TextEdit::singleline(&mut p.author_name).hint_text("Jane Doe").desired_width(f32::INFINITY));
                        });
                        ui.vertical(|ui| {
                            ui.set_width(half);
                            field_label(ui, "Your email", false, true);
                            let hint = if p.username.trim().is_empty() {
                                "you@example.com".to_string()
                            } else {
                                format!("{}@users.noreply.github.com", p.username.trim())
                            };
                            ui.add(TextEdit::singleline(&mut p.author_email).hint_text(hint).desired_width(f32::INFINITY));
                        });
                    });
                    help(ui, "Shown on GitHub next to each change. Leave blank to use Git's settings on this PC.");
                    ui.add_space(6.0);
                    field_label(ui, "Change note", false, true);
                    ui.add(
                        TextEdit::singleline(&mut p.commit_message)
                            .hint_text("Update from GitCraft")
                            .desired_width(f32::INFINITY),
                    );
                    help(ui, "A short note saved with each push, e.g. 'Fixed the menu'.");
                });
                ui.add_space(16.0);
            };

            let checks = &self.checks;
            let checks_here = self.checks_for.as_deref() == Some(p.id.as_str());
            let side = |ui: &mut egui::Ui, actions: &mut Vec<Action>| {
                ui.set_width(right_w.max(200.0));
                card(ui, "Connection check", |ui| {
                    if checks_here && !checks.is_empty() {
                        for c in checks {
                            check_row(ui, c);
                        }
                        if busy_here && matches!(busy, Some((_, Op::Test))) {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new("Checking…").color(YELLOW));
                            });
                        }
                    } else if busy_here && matches!(busy, Some((_, Op::Test))) {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Checking…").color(YELLOW));
                        });
                    } else {
                        ui.label(RichText::new("Make sure everything is set up before you pull or push.").color(WEAK));
                        ui.add_space(4.0);
                        for s in ["Git is installed", "The address points to a real project", "Your token signs you in", "The branch and folder are ready"] {
                            ui.label(RichText::new(format!("○  {s}")).size(12.5).color(WEAK));
                        }
                        ui.add_space(6.0);
                        if ui.add_enabled(busy.is_none(), Button::new("🔌  Test connection")).clicked() {
                            actions.push(Action::Run(Op::Test));
                        }
                    }
                });
                ui.add_space(10.0);
                card(ui, "Last activity", |ui| {
                    if p.last_time == 0 {
                        ui.label(RichText::new("Nothing yet — try Test connection.").color(WEAK));
                    } else {
                        let (icon, col) = match p.last_ok {
                            Some(true) => ("✔", GREEN_TXT),
                            Some(false) => ("✖", RED),
                            None => ("•", WEAK),
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(icon).color(col).strong());
                            ui.label(RichText::new(&p.last_message).color(TEXT));
                        });
                        ui.label(RichText::new(ago(p.last_time)).size(12.0).color(WEAK));
                    }
                });
                ui.add_space(10.0);
                card(ui, "Your files are safe", |ui| {
                    ui.label(
                        RichText::new(
                            "Projects you pull stay in their folder on your PC. Removing a project from this list never deletes your files or anything on GitHub.",
                        )
                        .size(12.5)
                        .color(WEAK),
                    );
                });
            };

            if wide {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| form(ui, actions));
                    ui.add_space(8.0);
                    ui.vertical(|ui| side(ui, actions));
                });
            } else {
                ui.vertical(|ui| {
                    side(ui, actions);
                    ui.add_space(10.0);
                    form(ui, actions);
                });
            }
        });

        self.focus_name = focus_name;
        self.show_token = show_token;
        self.token_input = token;
        if token_changed {
            self.token_dirty = true;
        }
        if token_lost_focus {
            self.flush_token();
        }
        if p != original {
            self.store.projects[idx] = p;
            self.dirty = true;
        }
    }

    fn log_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Activity").strong().color(TEXT));
            ui.label(RichText::new("what Git is doing, step by step").size(11.5).color(WEAK));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Clear").clicked() {
                    self.log.clear();
                }
            });
        });
        ui.add_space(2.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for (kind, line) in &self.log {
                    let (text, col) = match kind {
                        LogKind::Cmd => (format!("$ {line}"), LINK),
                        LogKind::Out => (format!("  {line}"), WEAK),
                        LogKind::Good => (format!("✔ {line}"), GREEN_TXT),
                        LogKind::Bad => (format!("✖ {line}"), RED),
                        LogKind::Info => (line.clone(), TEXT),
                    };
                    ui.label(RichText::new(text).monospace().size(12.5).color(col));
                }
            });
    }

    /// The + button's window: new project or clone from GitHub.
    fn add_dialog_ui(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let busy = self.busy.is_some();
        let demo = self.demo;
        let Some(dlg) = &mut self.add_dialog else { return };
        let mut close = false;
        let choosing = matches!(dlg, AddDialog::Choose);
        let resp = egui::Modal::new(egui::Id::new("add_modal")).show(ctx, |ui| {
            ui.set_width(500.0);
            match dlg {
                AddDialog::Choose => {
                    ui.label(RichText::new("Add a project").size(20.0).strong().color(TEXT));
                    ui.label(RichText::new("How do you want to start?").color(WEAK));
                    ui.add_space(12.0);
                    if choice_card(
                        ui,
                        "+",
                        "New project",
                        "Set it up yourself: link a folder on your PC (empty, or with your files already in it) to a GitHub address. Push uploads your files.",
                        GREEN,
                    )
                    .clicked()
                    {
                        actions.push(Action::AddNew);
                    }
                    ui.add_space(8.0);
                    if choice_card(
                        ui,
                        "⬇",
                        "Clone from GitHub",
                        "Copy an existing GitHub project into a new folder on your PC, ready to use in one step.",
                        BLUE,
                    )
                    .clicked()
                    {
                        actions.push(Action::AddClone);
                    }
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                }
                AddDialog::Clone {
                    url,
                    parent,
                    token,
                    show_token,
                } => {
                    ui.label(RichText::new("Clone a project from GitHub").size(20.0).strong().color(TEXT));
                    ui.label(RichText::new("Copies the project from GitHub into a new folder on your PC.").color(WEAK));
                    ui.add_space(10.0);
                    field_label(ui, "GitHub address", true, !url.trim().is_empty());
                    ui.add(
                        TextEdit::singleline(url)
                            .hint_text("https://github.com/owner/project")
                            .desired_width(f32::INFINITY),
                    );
                    let info = git::parse_repo(url);
                    match &info {
                        Ok(i) => {
                            ui.label(
                                RichText::new(format!("✔  Owner: {}   ·   Project: {}", i.owner, i.name))
                                    .size(12.0)
                                    .color(GREEN_TXT),
                            );
                        }
                        Err(e) if !url.trim().is_empty() => {
                            ui.label(RichText::new(format!("✖  {e}")).size(12.0).color(RED));
                        }
                        _ => help(ui, "Copy it from the project's page on GitHub (the green Code button)."),
                    }
                    ui.add_space(6.0);
                    field_label(ui, "Save into", true, !parent.trim().is_empty());
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 30.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            if ui.button("📁  Browse…").clicked() {
                                actions.push(Action::CloneBrowse);
                            }
                            ui.add(TextEdit::singleline(parent).desired_width(ui.available_width()));
                        },
                    );
                    let mut dest_ok = false;
                    if let Ok(i) = &info {
                        if !parent.trim().is_empty() {
                            let dest = PathBuf::from(parent.trim()).join(&i.name);
                            let st = if demo { FolderState::Missing } else { git::folder_state(&dest) };
                            match st {
                                FolderState::Missing | FolderState::Empty => {
                                    dest_ok = true;
                                    ui.label(
                                        RichText::new(format!("Will be saved to: {}", dest.display()))
                                            .size(12.0)
                                            .color(GREEN_TXT),
                                    );
                                }
                                _ => {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} already exists and has files — choose another place.",
                                            dest.display()
                                        ))
                                        .size(12.0)
                                        .color(RED),
                                    );
                                }
                            }
                        }
                    }
                    ui.add_space(6.0);
                    field_label(ui, "Personal access token", false, true);
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 30.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            let label = if *show_token { "Hide" } else { "Show" };
                            if ui.add(Button::new(label).min_size(Vec2::new(70.0, 0.0))).clicked() {
                                *show_token = !*show_token;
                            }
                            ui.add(
                                TextEdit::singleline(token)
                                    .password(!*show_token)
                                    .hint_text("github_pat_…")
                                    .desired_width(ui.available_width()),
                            );
                        },
                    );
                    help(ui, "Only needed for private projects (and later for pushing). Kept in Windows Credential Manager.");
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        let go = ui
                            .add_enabled(
                                dest_ok && !busy,
                                Button::new(RichText::new("⬇  Clone project").strong().color(Color32::WHITE))
                                    .fill(GREEN)
                                    .min_size(Vec2::new(0.0, 34.0)),
                            )
                            .on_disabled_hover_text(if busy {
                                "Wait for the current job to finish"
                            } else {
                                "Fill in the address and a place to save it"
                            });
                        if go.clicked() {
                            actions.push(Action::CloneNow);
                        }
                        if ui.button("Back").clicked() {
                            actions.push(Action::Add);
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                }
            }
        });
        if close || (choosing && resp.should_close()) {
            self.add_dialog = None;
        }
    }

    /// Branch / Merge window.
    fn branch_dialog_ui(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let busy = self.busy.clone();
        let banner = self.banner.clone();
        let load_error = self.branch_error.clone();
        let Some(d) = &mut self.branch_dialog else { return };
        let project_name = self
            .store
            .projects
            .iter()
            .find(|p| p.id == d.project_id)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let info = self
            .branches
            .as_ref()
            .filter(|b| b.0 == d.project_id)
            .map(|b| b.1.clone());
        let mut close = false;
        let free = busy.is_none();
        let resp = egui::Modal::new(egui::Id::new("branch_modal")).show(ctx, |ui| {
            ui.set_width(520.0);
            let title = match d.kind {
                DialogKind::Branch => "🔀  Branches",
                DialogKind::Merge => "⤵  Merge branches",
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(20.0).strong().color(TEXT));
                ui.label(RichText::new(format!("·  {project_name}")).color(WEAK));
            });
            ui.add_space(8.0);
            match &info {
                None => {
                    if busy.is_some() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Looking up branches…").color(YELLOW));
                        });
                    } else if let Some(e) = &load_error {
                        ui.label(RichText::new(format!("✖  {e}")).color(RED));
                    } else {
                        ui.label(RichText::new("No branch information yet — press Refresh.").color(WEAK));
                    }
                }
                Some(info) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("You're on").color(WEAK));
                        egui::Frame::new()
                            .fill(Color32::from_rgb(52, 36, 92))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 3))
                            .show(ui, |ui| {
                                ui.label(RichText::new(&info.current).strong().color(Color32::from_rgb(210, 190, 255)));
                            });
                    });
                    if info.merging {
                        ui.add_space(6.0);
                        egui::Frame::new()
                            .fill(Color32::from_rgb(50, 38, 10))
                            .stroke(Stroke::new(1.0_f32, YELLOW))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new("⚠  A merge is waiting for you. Fix the files marked with <<<<<<< and press Push — or undo the merge.")
                                        .color(YELLOW),
                                );
                                if ui.add_enabled(free, Button::new("Undo merge")).clicked() {
                                    actions.push(Action::Run(Op::AbortMerge));
                                }
                            });
                    }
                    ui.add_space(8.0);
                    match d.kind {
                        DialogKind::Branch => {
                            ui.label(RichText::new("All branches").strong().color(TEXT));
                            egui::Frame::new()
                                .fill(BG)
                                .stroke(Stroke::new(1.0_f32, BORDER))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::same(6))
                                .show(ui, |ui| {
                                    egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        for b in info.all() {
                                            let is_current = b == info.current;
                                            let on_pc = info.local.contains(&b);
                                            let on_gh = info.remote.contains(&b);
                                            let where_ = match (on_pc, on_gh) {
                                                (true, true) => "on this PC and GitHub",
                                                (false, true) => "only on GitHub",
                                                (true, false) => "only on this PC — push to share it",
                                                _ => "",
                                            };
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(ui.available_width(), 30.0),
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if is_current {
                                                        ui.label(RichText::new("current").size(12.0).color(GREEN_TXT));
                                                    } else if ui.add_enabled(free, Button::new("Switch")).clicked() {
                                                        actions.push(Action::Run(Op::Switch(b.clone())));
                                                    }
                                                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                                        let (dot, col) = if is_current { ("✔", GREEN_TXT) } else { ("○", WEAK) };
                                                        ui.label(RichText::new(dot).color(col));
                                                        ui.label(RichText::new(&b).strong().color(TEXT));
                                                        ui.label(RichText::new(where_).size(12.0).color(WEAK));
                                                    });
                                                },
                                            );
                                        }
                                    });
                                });
                            help(ui, "Switching shows that branch's files in your folder. Push your changes first so nothing gets in the way.");
                            ui.add_space(10.0);
                            ui.label(RichText::new("Create a new branch").strong().color(TEXT));
                            ui.allocate_ui_with_layout(
                                Vec2::new(ui.available_width(), 32.0),
                                Layout::right_to_left(Align::Center),
                                |ui| {
                                    let ok = free && !d.new_name.trim().is_empty();
                                    if ui
                                        .add_enabled(
                                            ok,
                                            Button::new(RichText::new("+  Create").strong().color(Color32::WHITE)).fill(GREEN),
                                        )
                                        .clicked()
                                    {
                                        actions.push(Action::Run(Op::CreateBranch(d.new_name.trim().to_string())));
                                    }
                                    ui.add(
                                        TextEdit::singleline(&mut d.new_name)
                                            .hint_text("e.g. new-menu")
                                            .desired_width(ui.available_width()),
                                    );
                                },
                            );
                            help(
                                ui,
                                &format!(
                                    "Starts as a copy of '{}' and switches to it. Push to put it on GitHub.",
                                    info.current
                                ),
                            );
                        }
                        DialogKind::Merge => {
                            let others: Vec<String> = info.all().into_iter().filter(|b| *b != info.current).collect();
                            if others.is_empty() {
                                ui.label(
                                    RichText::new("There's only one branch, so there's nothing to merge yet. Create another one under Branch first.")
                                        .color(WEAK),
                                );
                            } else {
                                if !others.contains(&d.merge_from) {
                                    d.merge_from = others[0].clone();
                                }
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Bring the changes from").color(TEXT));
                                    egui::ComboBox::from_id_salt("merge_from")
                                        .selected_text(RichText::new(&d.merge_from).strong())
                                        .width(220.0)
                                        .show_ui(ui, |ui| {
                                            for b in &others {
                                                ui.selectable_value(&mut d.merge_from, b.clone(), b);
                                            }
                                        });
                                });
                                ui.label(
                                    RichText::new(format!("into  '{}'  (the branch you're on)", info.current)).color(TEXT),
                                );
                                ui.add_space(4.0);
                                help(
                                    ui,
                                    "Merging copies the work from one branch into the one you're on. It gets the latest from GitHub first. Afterwards, press Push to send the result to GitHub. To merge into a different branch, switch to it under Branch first.",
                                );
                                ui.add_space(8.0);
                                if ui
                                    .add_enabled(
                                        free && !info.merging,
                                        Button::new(RichText::new("⤵  Merge now").strong().color(Color32::WHITE))
                                            .fill(GREEN)
                                            .min_size(Vec2::new(0.0, 34.0)),
                                    )
                                    .clicked()
                                {
                                    actions.push(Action::Run(Op::Merge(d.merge_from.clone())));
                                }
                            }
                        }
                    }
                }
            }
            if let Some((id, op)) = &busy {
                if *id == d.project_id && *op != Op::Branches {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(format!("{}…", op.label())).color(YELLOW));
                    });
                }
            } else if info.is_some() {
                if let Some((ok, msg)) = &banner {
                    ui.add_space(6.0);
                    let (icon, col) = if *ok { ("✔", GREEN_TXT) } else { ("✖", RED) };
                    ui.label(RichText::new(format!("{icon}  {msg}")).color(col));
                }
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(free, Button::new("⟳  Refresh")).clicked() {
                    actions.push(Action::Run(Op::Branches));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        });
        if close || resp.should_close() {
            self.branch_dialog = None;
        }
    }

    fn remove_dialog(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some(i) = self.confirm_remove else { return };
        let Some(p) = self.store.projects.get(i) else {
            self.confirm_remove = None;
            return;
        };
        let name = p.name.clone();
        let folder = p.local_folder.clone();
        let mut close = false;
        egui::Modal::new(egui::Id::new("remove_modal")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new(format!("Remove “{name}” from the app?")).size(18.0).strong().color(TEXT));
            ui.add_space(8.0);
            ui.label(RichText::new("This only takes it off your list here.").color(TEXT));
            if !folder.is_empty() {
                ui.label(RichText::new(format!("Your files in {folder} stay on your PC.")).color(WEAK));
            }
            ui.label(RichText::new("Nothing changes on GitHub.").color(WEAK));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui
                    .add(Button::new(RichText::new("Remove from app").strong().color(Color32::WHITE)).fill(RED_BG))
                    .clicked()
                {
                    actions.push(Action::Remove(i));
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.confirm_remove = None;
        }
    }

    fn screenshot(&mut self, ctx: &egui::Context) {
        if let Some(shot) = &mut self.shot {
            shot.tick(ctx);
        }
    }

    fn fill_demo_activity(&mut self) {
        self.checks_for = self.current_id();
        let c = |l: &str, s: Option<bool>, d: &str| Check { label: l.into(), state: s, detail: d.into() };
        self.checks = vec![
            c("Git on this PC", Some(true), "git version 2.47.1.windows.1"),
            c("Repository address", Some(true), "sample-user / portfolio-site on github.com"),
            c("Sign-in", Some(true), "Token works — signed in as sample-user"),
            c("Project on GitHub", Some(true), "Private project · main branch 'main' · you can push"),
            c("Git access", Some(true), "Git can reach the project"),
            c("Branch", Some(true), "'main' found on GitHub"),
            c("Folder on this PC", Some(true), "Linked to this GitHub project — ready"),
        ];
        let lines: [(LogKind, &str); 8] = [
            (LogKind::Info, "── Testing connection · Portfolio Website ──"),
            (LogKind::Cmd, "git ls-remote --symref https://github.com/sample-user/portfolio-site.git"),
            (LogKind::Out, "ref: refs/heads/main\tHEAD"),
            (LogKind::Good, "Connection OK — ready to pull and push"),
            (LogKind::Info, "── Pulling from GitHub · Portfolio Website ──"),
            (LogKind::Cmd, "git pull --no-rebase origin main"),
            (LogKind::Out, "Already up to date."),
            (LogKind::Good, "Already up to date"),
        ];
        for (k, l) in lines {
            self.log(k, l);
        }
        self.banner = Some((true, "Connection OK — ready to pull and push".into()));
    }
}

impl eframe::App for GitCraftApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        let mut actions = Vec::new();
        if ctx.input(|i| i.key_pressed(egui::Key::F1)) {
            actions.push(Action::OpenGuide);
        }

        egui::SidePanel::left("projects")
            .resizable(true)
            .default_width(260.0)
            .width_range(200.0..=420.0)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(Margin::same(12)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| self.sidebar(ui, &mut actions));

        egui::TopBottomPanel::bottom("activity")
            .resizable(true)
            .default_height(150.0)
            .height_range(70.0..=420.0)
            .frame(egui::Frame::new().fill(LOG_BG).inner_margin(Margin::symmetric(14, 8)).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| self.log_panel(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin { left: 22, right: 22, top: 16, bottom: 6 }))
            .show(ctx, |ui| match self.selected {
                Some(i) if i < self.store.projects.len() => self.editor(ui, i, &mut actions),
                _ => self.welcome(ui, &mut actions),
            });

        self.add_dialog_ui(ctx, &mut actions);
        self.branch_dialog_ui(ctx, &mut actions);
        self.remove_dialog(ctx, &mut actions);

        for a in actions {
            self.apply(ctx, a);
        }

        if self.dirty {
            self.dirty = false;
            self.store.selected = self.current_id();
            if !self.demo {
                if let Err(e) = store::save(&self.store) {
                    self.log(LogKind::Bad, format!("Couldn't save projects: {e}"));
                }
            }
        }
        if self.busy.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        self.screenshot(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_token();
        if !self.demo {
            self.store.selected = self.current_id();
            let _ = store::save(&self.store);
        }
    }
}

// ───────────────────────────── helpers ─────────────────────────────

pub(crate) fn setup_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.extreme_bg_color = INPUT;
    v.faint_bg_color = PANEL;
    v.hyperlink_color = LINK;
    v.override_text_color = None;
    v.selection.bg_fill = BLUE.gamma_multiply(0.6);
    v.selection.stroke = Stroke::new(1.0_f32, LINK);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(33, 38, 45);
    v.widgets.inactive.bg_fill = Color32::from_rgb(33, 38, 45);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(48, 54, 61);
    v.widgets.hovered.bg_fill = Color32::from_rgb(48, 54, 61);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(139, 148, 158));
    v.widgets.active.weak_bg_fill = Color32::from_rgb(60, 66, 74);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(6);
    }
    v.window_corner_radius = CornerRadius::same(10);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.text_edit_width = 280.0;
        use egui::{FontFamily, TextStyle};
        s.text_styles = [
            (TextStyle::Heading, FontId::new(22.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
    });
}

fn card<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().size(15.5).color(TEXT));
            ui.add_space(6.0);
            add(ui)
        })
        .inner
}

fn choice_card(ui: &mut egui::Ui, icon: &str, title: &str, desc: &str, accent: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 84.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(8),
        if hovered { HOVER } else { BG },
        Stroke::new(1.0_f32, if hovered { accent } else { BORDER }),
        egui::StrokeKind::Inside,
    );
    let c = egui::pos2(rect.left() + 36.0, rect.center().y);
    p.circle_filled(c, 19.0, accent);
    p.text(c, Align2::CENTER_CENTER, icon, FontId::proportional(18.0), Color32::WHITE);
    p.text(
        egui::pos2(rect.left() + 70.0, rect.top() + 22.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(16.5),
        TEXT,
    );
    let galley = p.layout(desc.to_string(), FontId::proportional(12.5), WEAK, rect.width() - 86.0);
    p.galley(egui::pos2(rect.left() + 70.0, rect.top() + 36.0), galley, WEAK);
    resp
}

fn field_label(ui: &mut egui::Ui, label: &str, required: bool, filled: bool) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.label(RichText::new(label).strong().size(13.5).color(TEXT));
        if required {
            ui.label(RichText::new("*").strong().color(RED));
            if !filled {
                ui.add_space(6.0);
                ui.label(RichText::new("required").size(11.5).color(RED));
            }
        } else {
            ui.add_space(4.0);
            ui.label(RichText::new("optional").size(11.5).color(WEAK));
        }
    });
}

fn help(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(WEAK));
}

fn link(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(LINK).underline()).sense(Sense::click()))
        .on_hover_cursor(CursorIcon::PointingHand)
}

fn check_row(ui: &mut egui::Ui, c: &Check) {
    let (icon, col) = match c.state {
        Some(true) => ("✔", GREEN_TXT),
        Some(false) => ("✖", RED),
        None => ("⚠", YELLOW),
    };
    ui.horizontal_top(|ui| {
        ui.label(RichText::new(icon).color(col).strong().size(14.0));
        ui.vertical(|ui| {
            ui.label(RichText::new(&c.label).strong().color(TEXT));
            ui.label(RichText::new(&c.detail).size(12.0).color(WEAK));
        });
    });
    ui.add_space(2.0);
}

/// A simple two-arrow mark (no GitHub logo).
pub(crate) fn logo(painter: &egui::Painter, r: egui::Rect) {
    painter.rect_filled(r, CornerRadius::same((r.width() * 0.25) as u8), GREEN);
    let s = r.width();
    let c = r.center();
    let stroke = Stroke::new((s * 0.09).max(1.5), Color32::WHITE);
    let dx = s * 0.17;
    let h = s * 0.26;
    let a = s * 0.12;
    // up arrow (left)
    let x = c.x - dx;
    painter.line_segment([egui::pos2(x, c.y + h), egui::pos2(x, c.y - h)], stroke);
    painter.line_segment([egui::pos2(x - a, c.y - h + a), egui::pos2(x, c.y - h)], stroke);
    painter.line_segment([egui::pos2(x + a, c.y - h + a), egui::pos2(x, c.y - h)], stroke);
    // down arrow (right)
    let x = c.x + dx;
    painter.line_segment([egui::pos2(x, c.y - h), egui::pos2(x, c.y + h)], stroke);
    painter.line_segment([egui::pos2(x - a, c.y + h - a), egui::pos2(x, c.y + h)], stroke);
    painter.line_segment([egui::pos2(x + a, c.y + h - a), egui::pos2(x, c.y + h)], stroke);
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}

fn ago(t: u64) -> String {
    let d = store::now().saturating_sub(t);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86399 => format!("{} h ago", d / 3600),
        86400..=172799 => "1 day ago".into(),
        _ => format!("{} days ago", d / 86400),
    }
}

fn open_in_file_manager(path: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

fn demo_store() -> Store {
    let now = store::now();
    let mk = |name: &str, repo: &str, folder: &str, ok: Option<bool>, msg: &str, ago: u64| Project {
        id: store::new_id() + name,
        name: name.into(),
        repo_url: repo.into(),
        branch: "main".into(),
        local_folder: folder.into(),
        username: if repo.is_empty() { String::new() } else { "sample-user".into() },
        author_name: if repo.is_empty() { String::new() } else { "Sample User".into() },
        author_email: if repo.is_empty() { String::new() } else { "sample-user@users.noreply.github.com".into() },
        commit_message: "Update from GitCraft".into(),
        last_ok: ok,
        last_message: msg.into(),
        last_time: if ago == 0 { 0 } else { now - ago },
    };
    let projects = vec![
        mk(
            "Portfolio Website",
            "https://github.com/sample-user/portfolio-site",
            "C:\\Users\\you\\Documents\\GitHub\\portfolio-site",
            Some(true),
            "Already up to date",
            120,
        ),
        mk(
            "Recipe App",
            "https://github.com/sample-user/recipe-app.git",
            "C:\\Users\\you\\Documents\\GitHub\\recipe-app",
            Some(true),
            "Pushed your changes to GitHub (main)",
            7200,
        ),
        mk(
            "Game Jam 2026",
            "sample-user/game-jam",
            "D:\\Projects\\game-jam",
            Some(false),
            "GitHub has changes you don't have yet. Pull first, then push again.",
            90000,
        ),
        mk("Notes Backup", "", "", None, "", 0),
    ];
    Store {
        version: 1,
        selected: projects.first().map(|p| p.id.clone()),
        projects,
    }
}
