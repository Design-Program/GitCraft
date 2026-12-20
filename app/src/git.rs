//! Talking to GitHub: runs the standard `git` program (and `curl` for the
//! GitHub web API) on a background thread and reports progress back to the UI.
//!
//! The access token is only passed to each command for that one run (as an
//! HTTP header); it is never written into the project's folder.

use base64::Engine;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LogKind {
    Info,
    Cmd,
    Out,
    Good,
    Bad,
}

#[derive(Clone, Debug)]
pub struct Check {
    pub label: String,
    /// Some(true) = fine, Some(false) = problem, None = note / warning.
    pub state: Option<bool>,
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct BranchInfo {
    pub current: String,
    /// Branches that exist in the folder on this PC.
    pub local: Vec<String>,
    /// Branches that exist on GitHub.
    pub remote: Vec<String>,
    /// A merge is waiting for conflicts to be fixed.
    pub merging: bool,
}

impl BranchInfo {
    /// Every branch name once, current first.
    pub fn all(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        if !self.current.is_empty() {
            v.push(self.current.clone());
        }
        for b in self.local.iter().chain(self.remote.iter()) {
            if !v.contains(b) {
                v.push(b.clone());
            }
        }
        v
    }
}

pub enum Msg {
    Log(LogKind, String),
    Check(Check),
    Branches {
        project_id: String,
        info: BranchInfo,
    },
    BranchChanged {
        project_id: String,
        branch: String,
    },
    Done {
        project_id: String,
        ok: bool,
        summary: String,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub enum Op {
    Test,
    Pull,
    Push,
    Branches,
    Switch(String),
    CreateBranch(String),
    Merge(String),
    AbortMerge,
}

impl Op {
    pub fn label(&self) -> String {
        match self {
            Op::Test => "Testing connection".into(),
            Op::Pull => "Pulling from GitHub".into(),
            Op::Push => "Pushing to GitHub".into(),
            Op::Branches => "Looking up branches".into(),
            Op::Switch(b) => format!("Switching to '{b}'"),
            Op::CreateBranch(b) => format!("Creating branch '{b}'"),
            Op::Merge(b) => format!("Merging '{b}'"),
            Op::AbortMerge => "Undoing the merge".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepoInfo {
    pub host: String,
    pub owner: String,
    pub name: String,
    /// Normalised https address used for git commands.
    pub url: String,
}

impl RepoInfo {
    pub fn web_url(&self) -> String {
        format!("https://{}/{}/{}", self.host, self.owner, self.name)
    }
}

/// Understands the common ways people write a GitHub address:
/// `owner/name`, `github.com/owner/name`, `https://github.com/owner/name(.git)`,
/// `https://github.com/owner/name/tree/main`, `git@github.com:owner/name.git`.
pub fn parse_repo(input: &str) -> Result<RepoInfo, String> {
    let s = input.trim().trim_end_matches('/');
    if s.is_empty() {
        return Err("Enter the project's GitHub address".into());
    }
    let (host, path): (String, String) = if let Some(rest) = s.strip_prefix("git@") {
        match rest.split_once(':') {
            Some((h, p)) => (h.to_string(), p.to_string()),
            None => return Err("This SSH address looks incomplete".into()),
        }
    } else if let Some((_, rest)) = s.split_once("://") {
        let (h, p) = rest.split_once('/').unwrap_or((rest, ""));
        let h = h.rsplit('@').next().unwrap_or(h);
        (h.to_string(), p.to_string())
    } else if s.to_lowercase().starts_with("github.com/") || s.to_lowercase().starts_with("www.github.com/") {
        let (_, p) = s.split_once('/').unwrap_or((s, ""));
        ("github.com".to_string(), p.to_string())
    } else {
        ("github.com".to_string(), s.to_string())
    };
    let host = host.trim_start_matches("www.").to_lowercase();
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return Err("Address should look like https://github.com/owner/project".into());
    }
    let owner = parts[0].to_string();
    let name = parts[1].trim_end_matches(".git").to_string();
    let ok_owner = owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let ok_name = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    if !ok_owner || !ok_name {
        return Err("The owner or project name has characters GitHub doesn't allow".into());
    }
    let url = format!("https://{host}/{owner}/{name}.git");
    Ok(RepoInfo {
        host,
        owner,
        name,
        url,
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FolderState {
    Unset,
    Missing,
    Empty,
    GitRepo,
    HasFiles,
    NotAFolder,
}

pub fn folder_state(path: &Path) -> FolderState {
    if path.as_os_str().is_empty() {
        return FolderState::Unset;
    }
    if !path.exists() {
        return FolderState::Missing;
    }
    if !path.is_dir() {
        return FolderState::NotAFolder;
    }
    if path.join(".git").exists() {
        return FolderState::GitRepo;
    }
    match std::fs::read_dir(path) {
        Ok(mut it) => {
            if it.next().is_none() {
                FolderState::Empty
            } else {
                FolderState::HasFiles
            }
        }
        Err(_) => FolderState::NotAFolder,
    }
}

#[derive(Clone, Debug)]
pub struct Job {
    pub op: Op,
    pub project_id: String,
    pub repo: RepoInfo,
    pub branch: String,
    pub folder: PathBuf,
    pub username: String,
    pub token: String,
    pub author_name: String,
    pub author_email: String,
    pub message: String,
}

pub fn spawn(job: Job, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let runner = Runner { tx: tx.clone(), job };
        let (ok, summary) = runner.run();
        let kind = if ok { LogKind::Good } else { LogKind::Bad };
        let _ = tx.send(Msg::Log(kind, summary.clone()));
        let _ = tx.send(Msg::Done {
            project_id: runner.job.project_id.clone(),
            ok,
            summary,
        });
    });
}

fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

struct Out {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl Out {
    fn text(&self) -> String {
        format!("{}\n{}", self.stdout, self.stderr)
    }
}

/// Turns git's messages into plain advice.
pub fn explain(text: &str) -> String {
    let t = text.to_lowercase();
    if t.contains("could not resolve host") || t.contains("unable to access") && t.contains("timed out") {
        return "Can't reach GitHub. Check your internet connection.".into();
    }
    if t.contains("repository not found") || t.contains("not found") && t.contains("repository") {
        return "GitHub couldn't find this project. Check the address; for a private project add a token that can see it.".into();
    }
    if t.contains("authentication failed")
        || t.contains("could not read username")
        || t.contains("terminal prompts disabled")
        || t.contains("invalid username or password")
    {
        return "GitHub needs you to sign in. Add your username and a personal access token.".into();
    }
    if t.contains("permission to") && t.contains("denied") || t.contains("403") {
        return "Your token can read this project but isn't allowed to push. Give it 'Contents: Read and write' access.".into();
    }
    if t.contains("would be overwritten") {
        return "Some files on this PC would be overwritten. Push your changes first (or move those files), then pull again.".into();
    }
    if t.contains("conflict") {
        return "Some files changed both on this PC and on GitHub. Open the folder, fix the marked files, then push.".into();
    }
    if t.contains("please tell me who you are") || t.contains("unable to auto-detect email") {
        return "Git needs your name and email. Fill in 'Your name' and 'Your email' under Commit details.".into();
    }
    if t.contains("not a git repository") {
        return "This folder isn't linked to git yet.".into();
    }
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .last()
        .unwrap_or("Something went wrong")
        .to_string()
}

struct Runner {
    tx: Sender<Msg>,
    job: Job,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_addresses() {
        for s in [
            "octocat/Hello-World",
            "github.com/octocat/Hello-World",
            "https://github.com/octocat/Hello-World",
            "https://github.com/octocat/Hello-World.git",
            "https://github.com/octocat/Hello-World/tree/master/",
            "git@github.com:octocat/Hello-World.git",
            "https://user@github.com/octocat/Hello-World.git",
        ] {
            let r = parse_repo(s).unwrap_or_else(|e| panic!("{s}: {e}"));
            assert_eq!(r.owner, "octocat");
            assert_eq!(r.name, "Hello-World");
            assert_eq!(r.url, "https://github.com/octocat/Hello-World.git");
        }
        assert!(parse_repo("").is_err());
        assert!(parse_repo("just-a-name").is_err());
    }

    fn run(op: Op, folder: &Path, branch: &str) -> (bool, String, Vec<Check>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let runner = Runner {
            tx,
            job: Job {
                op,
                project_id: "t".into(),
                repo: parse_repo("octocat/Hello-World").unwrap(),
                branch: branch.into(),
                folder: folder.to_path_buf(),
                username: String::new(),
                token: String::new(),
                author_name: "Test".into(),
                author_email: "test@example.com".into(),
                message: "test".into(),
            },
        };
        let (ok, s) = runner.run();
        drop(runner);
        let checks = rx
            .try_iter()
            .filter_map(|m| match m {
                Msg::Check(c) => Some(c),
                _ => None,
            })
            .collect();
        (ok, s, checks)
    }

    /// Push/pull against a local stand-in for GitHub (a bare repository).
    #[test]
    fn push_and_pull_with_local_remote() {
        let base = std::env::temp_dir().join(format!("gitcraft-push-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let remote = base.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(Command::new("git").args(["init", "--bare", "-b", "main"]).current_dir(&remote).output().unwrap().status.success());
        let mkb = |op: Op, folder: &Path, branch: &str| {
            let (tx, rx) = std::sync::mpsc::channel();
            let r = Runner {
                tx,
                job: Job {
                    op,
                    project_id: "t".into(),
                    repo: RepoInfo {
                        host: "local".into(),
                        owner: "me".into(),
                        name: "remote".into(),
                        url: remote.to_string_lossy().to_string(),
                    },
                    branch: branch.into(),
                    folder: folder.to_path_buf(),
                    username: String::new(),
                    token: String::new(),
                    author_name: "Test".into(),
                    author_email: "test@example.com".into(),
                    message: "from test".into(),
                },
            };
            let res = r.run();
            drop(r);
            for m in rx.try_iter() {
                if let Msg::Log(_, l) = m {
                    println!("   {l}");
                }
            }
            res
        };
        let mk = |op: Op, folder: &Path| mkb(op, folder, "main");
        // A folder with files, never linked: push uploads them.
        let a = base.join("pc-a");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::write(a.join("hello.txt"), "one").unwrap();
        let (ok, s) = mk(Op::Push, &a);
        println!("push a: {ok} {s}");
        assert!(ok, "{s}");
        // A second PC folder (missing): pull downloads it.
        let b = base.join("pc-b");
        let (ok, s) = mk(Op::Pull, &b);
        println!("pull b: {ok} {s}");
        assert!(ok && b.join("hello.txt").exists(), "{s}");
        // Change on b, push; then a is behind and its own push is refused politely.
        std::fs::write(b.join("hello.txt"), "two").unwrap();
        assert!(mk(Op::Push, &b).0);
        std::fs::write(a.join("other.txt"), "x").unwrap();
        let (ok, s) = mk(Op::Push, &a);
        println!("push a behind: {ok} {s}");
        assert!(!ok && s.contains("Pull first"), "{s}");
        // Pull on a merges, then push works.
        let (ok, s) = mk(Op::Pull, &a);
        println!("pull a: {ok} {s}");
        assert!(ok, "{s}");
        assert_eq!(std::fs::read_to_string(a.join("hello.txt")).unwrap(), "two");
        let (ok, s) = mk(Op::Push, &a);
        println!("push a again: {ok} {s}");
        assert!(ok, "{s}");
        let (ok, s) = mk(Op::Push, &a);
        println!("push a nothing new: {ok} {s}");
        assert!(ok, "{s}");

        // Branches: create 'feature' on a, change it, push it.
        let (ok, s) = mk(Op::CreateBranch("feature".into()), &a);
        println!("create: {ok} {s}");
        assert!(ok, "{s}");
        let (ok, _) = mk(Op::CreateBranch("bad name".into()), &a);
        assert!(!ok);
        std::fs::write(a.join("feature.txt"), "new").unwrap();
        let (ok, s) = mkb(Op::Push, &a, "feature");
        println!("push feature: {ok} {s}");
        assert!(ok, "{s}");
        // b sees the new branch on GitHub and switches to it.
        let (ok, s) = mk(Op::Branches, &b);
        println!("branches b: {ok} {s}");
        assert!(ok, "{s}");
        let (ok, s) = mk(Op::Switch("feature".into()), &b);
        println!("switch b: {ok} {s}");
        assert!(ok && b.join("feature.txt").exists(), "{s}");
        // Back to main on b, merge feature in, push.
        assert!(mk(Op::Switch("main".into()), &b).0);
        assert!(!b.join("feature.txt").exists());
        let (ok, s) = mk(Op::Merge("feature".into()), &b);
        println!("merge: {ok} {s}");
        assert!(ok && b.join("feature.txt").exists(), "{s}");
        assert!(mk(Op::Push, &b).0);
        // A conflicting merge can be undone.
        assert!(mk(Op::Switch("feature".into()), &b).0);
        std::fs::write(b.join("hello.txt"), "feature side").unwrap();
        assert!(mkb(Op::Push, &b, "feature").0);
        assert!(mk(Op::Switch("main".into()), &b).0);
        std::fs::write(b.join("hello.txt"), "main side").unwrap();
        assert!(mk(Op::Push, &b).0);
        let (ok, s) = mk(Op::Merge("feature".into()), &b);
        println!("conflict merge: {ok} {s}");
        assert!(!ok && s.contains("hello.txt"), "{s}");
        let (ok, s) = mk(Op::Push, &b);
        println!("push with marks: {ok} {s}");
        assert!(!ok, "{s}");
        let (ok, s) = mk(Op::AbortMerge, &b);
        println!("abort: {ok} {s}");
        assert!(ok, "{s}");
        assert_eq!(std::fs::read_to_string(b.join("hello.txt")).unwrap(), "main side");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Needs internet: downloads a tiny public project, then pulls again.
    #[test]
    #[ignore]
    fn real_github_round_trip() {
        let dir = std::env::temp_dir().join(format!("gitcraft-selftest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (ok, s, checks) = run(Op::Test, &dir, "master");
        for c in &checks {
            println!("{:?} {} — {}", c.state, c.label, c.detail);
        }
        println!("test: {ok} {s}");
        assert!(ok, "{s}");
        let (ok, s, _) = run(Op::Pull, &dir, "master");
        println!("pull 1: {ok} {s}");
        assert!(ok, "{s}");
        assert!(dir.join("README").exists());
        let (ok, s, _) = run(Op::Pull, &dir, "master");
        println!("pull 2: {ok} {s}");
        assert!(ok && s.contains("up to date"), "{s}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

impl Runner {
    fn log(&self, kind: LogKind, s: impl Into<String>) {
        let _ = self.tx.send(Msg::Log(kind, s.into()));
    }

    fn check(&self, label: &str, state: Option<bool>, detail: impl Into<String>) {
        let _ = self.tx.send(Msg::Check(Check {
            label: label.into(),
            state,
            detail: detail.into(),
        }));
    }

    fn run(&self) -> (bool, String) {
        match self.job.op.clone() {
            Op::Test => self.test(),
            Op::Pull => self.pull(),
            Op::Push => self.push(),
            Op::Branches => self.branches(),
            Op::Switch(b) => self.switch(&b),
            Op::CreateBranch(b) => self.create_branch(&b),
            Op::Merge(b) => self.merge(&b),
            Op::AbortMerge => self.abort_merge(),
        }
    }

    fn git(&self, dir: Option<&Path>, args: &[&str]) -> Out {
        self.git_inner(dir, args, true)
    }

    /// Same as `git`, without writing to the activity panel.
    fn git_q(&self, dir: Option<&Path>, args: &[&str]) -> Out {
        self.git_inner(dir, args, false)
    }

    fn git_inner(&self, dir: Option<&Path>, args: &[&str], verbose: bool) -> Out {
        if verbose {
            self.log(LogKind::Cmd, format!("git {}", args.join(" ")));
        }
        let mut cmd = Command::new("git");
        if !self.job.token.is_empty() {
            let user = if self.job.username.trim().is_empty() {
                "x-access-token"
            } else {
                self.job.username.trim()
            };
            let b64 = base64::engine::general_purpose::STANDARD
                .encode(format!("{}:{}", user, self.job.token.trim()));
            cmd.arg("-c").arg("credential.helper=");
            cmd.arg("-c")
                .arg(format!("http.extraHeader=Authorization: Basic {b64}"));
        }
        cmd.args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(d) = dir {
            cmd.current_dir(d);
        }
        hide_console(&mut cmd);
        match cmd.output() {
            Ok(o) => {
                let stdout = String::from_utf8_lossy(&o.stdout).to_string();
                let stderr = String::from_utf8_lossy(&o.stderr).to_string();
                if verbose {
                    for line in stdout.lines().chain(stderr.lines()) {
                        let line = line.trim_end();
                        if !line.is_empty() {
                            self.log(LogKind::Out, line);
                        }
                    }
                }
                Out {
                    ok: o.status.success(),
                    stdout,
                    stderr,
                }
            }
            Err(e) => {
                let msg = if e.kind() == std::io::ErrorKind::NotFound {
                    "Git isn't installed on this PC. Get it free from git-scm.com, then try again.".to_string()
                } else {
                    format!("Could not run git: {e}")
                };
                Out {
                    ok: false,
                    stdout: String::new(),
                    stderr: msg,
                }
            }
        }
    }

    fn git_version(&self) -> Result<String, String> {
        let mut cmd = Command::new("git");
        cmd.arg("--version").stdin(Stdio::null());
        hide_console(&mut cmd);
        match cmd.output() {
            Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
            _ => Err("Git isn't installed on this PC. Get it free from git-scm.com, then try again.".into()),
        }
    }

    /// Calls the GitHub web API with curl (built into Windows 10 and later).
    fn api(&self, path: &str) -> Result<(u16, serde_json::Value), String> {
        let exe = if cfg!(windows) { "curl.exe" } else { "curl" };
        let mut cmd = Command::new(exe);
        cmd.args([
            "-s",
            "-S",
            "--max-time",
            "15",
            "-w",
            "\\n%{http_code}",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: GitCraft",
        ]);
        let token = self.job.token.trim().to_string();
        if !token.is_empty() {
            // Read the Authorization header from stdin so the token never
            // appears on a command line.
            cmd.args(["-H", "@-"]);
        }
        cmd.arg(format!("https://api.{}{}", self.job.repo.host, path))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_console(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| format!("curl unavailable: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            if !token.is_empty() {
                let _ = writeln!(stdin, "Authorization: Bearer {token}");
            }
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let (body, code) = text.rsplit_once('\n').unwrap_or(("", text.as_str()));
        let code: u16 = code.trim().parse().map_err(|_| {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if err.is_empty() { "no answer from GitHub".to_string() } else { err }
        })?;
        if code == 0 {
            return Err("no answer from GitHub".into());
        }
        Ok((code, serde_json::from_str(body).unwrap_or(serde_json::Value::Null)))
    }

    fn ensure_remote(&self, dir: &Path) -> Result<(), String> {
        let o = self.git(Some(dir), &["remote", "get-url", "origin"]);
        let r = if !o.ok {
            self.git(Some(dir), &["remote", "add", "origin", &self.job.repo.url])
        } else {
            let current = o.stdout.trim().to_string();
            let same = parse_repo(&current)
                .map(|c| {
                    c.owner.eq_ignore_ascii_case(&self.job.repo.owner)
                        && c.name.eq_ignore_ascii_case(&self.job.repo.name)
                        && c.host == self.job.repo.host
                })
                .unwrap_or(false);
            if same {
                return Ok(());
            }
            self.log(LogKind::Info, format!("Pointing this folder at {}", self.job.repo.url));
            self.git(Some(dir), &["remote", "set-url", "origin", &self.job.repo.url])
        };
        if r.ok {
            Ok(())
        } else {
            Err(explain(&r.text()))
        }
    }

    /// `-c user.name=… -c user.email=…` from the form, for commands that may
    /// create a commit (push, and pulls that combine changes).
    fn identity_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if !self.job.author_name.trim().is_empty() {
            args.push("-c".into());
            args.push(format!("user.name={}", self.job.author_name.trim()));
        }
        if !self.job.author_email.trim().is_empty() {
            args.push("-c".into());
            args.push(format!("user.email={}", self.job.author_email.trim()));
        }
        args
    }

    fn pull_cmd(&self, dir: &Path) -> Out {
        let mut args = self.identity_args();
        args.extend(
            ["pull", "--no-rebase", "--no-edit", "origin", self.job.branch.as_str()]
                .map(String::from),
        );
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.git(Some(dir), &refs)
    }

    fn init_repo(&self, dir: &Path) -> Result<(), String> {
        let b = self.job.branch.as_str();
        let o = self.git(Some(dir), &["init", "-b", b]);
        if !o.ok {
            // Older git without -b.
            let o2 = self.git(Some(dir), &["init"]);
            if !o2.ok {
                return Err(explain(&o2.text()));
            }
            let head = format!("refs/heads/{b}");
            self.git(Some(dir), &["symbolic-ref", "HEAD", &head]);
        }
        Ok(())
    }

    fn test(&self) -> (bool, String) {
        let job = &self.job;
        let mut problems = 0;
        self.log(LogKind::Info, format!("Testing connection to {}", job.repo.web_url()));

        match self.git_version() {
            Ok(v) => self.check("Git on this PC", Some(true), v),
            Err(e) => {
                self.check("Git on this PC", Some(false), e);
                return (false, "Git is needed before pulling or pushing".into());
            }
        }

        self.check(
            "Repository address",
            Some(true),
            format!("{} / {} on {}", job.repo.owner, job.repo.name, job.repo.host),
        );

        let on_github = job.repo.host == "github.com";
        if job.token.trim().is_empty() {
            self.check(
                "Sign-in",
                None,
                "No token added. Public projects can be pulled; pushing and private projects need a token (or a Git sign-in on this PC).",
            );
        } else if on_github {
            match self.api("/user") {
                Ok((200, v)) => {
                    let login = v["login"].as_str().unwrap_or("?").to_string();
                    let user = job.username.trim();
                    if !user.is_empty() && !user.eq_ignore_ascii_case(&login) {
                        self.check(
                            "Sign-in",
                            None,
                            format!("The token belongs to '{login}', not '{user}'. It will still work if that account has access."),
                        );
                    } else {
                        self.check("Sign-in", Some(true), format!("Token works — signed in as {login}"));
                    }
                }
                Ok((401, _)) => {
                    problems += 1;
                    self.check("Sign-in", Some(false), "GitHub rejected this token. It may be mistyped, expired or revoked.");
                }
                Ok((code, _)) => self.check("Sign-in", None, format!("GitHub answered with code {code}")),
                Err(e) => self.check("Sign-in", None, format!("Couldn't check the token ({e})")),
            }
        }

        if on_github {
            let path = format!("/repos/{}/{}", job.repo.owner, job.repo.name);
            match self.api(&path) {
                Ok((200, v)) => {
                    let private = v["private"].as_bool().unwrap_or(false);
                    let default_branch = v["default_branch"].as_str().unwrap_or("main");
                    let can_push = v["permissions"]["push"].as_bool();
                    let mut detail = format!(
                        "{} project · main branch '{}'",
                        if private { "Private" } else { "Public" },
                        default_branch
                    );
                    let state = match can_push {
                        Some(true) => {
                            detail.push_str(" · you can push");
                            Some(true)
                        }
                        Some(false) => {
                            detail.push_str(" · read-only: you can pull but not push");
                            None
                        }
                        None => Some(true),
                    };
                    self.check("Project on GitHub", state, detail);
                }
                Ok((404, _)) => {
                    problems += 1;
                    self.check(
                        "Project on GitHub",
                        Some(false),
                        "Not found. Check the address. If it's private, add a token that can see it.",
                    );
                }
                Ok((401, _)) => {
                    problems += 1;
                    self.check("Project on GitHub", Some(false), "GitHub rejected the token");
                }
                Ok((code, _)) => self.check("Project on GitHub", None, format!("GitHub answered with code {code}")),
                Err(e) => self.check("Project on GitHub", None, format!("Couldn't ask GitHub ({e})")),
            }
        }

        let o = self.git(None, &["ls-remote", "--symref", &job.repo.url]);
        if o.ok {
            self.check("Git access", Some(true), "Git can reach the project");
            let out = o.stdout.trim();
            if out.is_empty() {
                self.check(
                    "Branch",
                    None,
                    "The project on GitHub is empty. Push to upload your first files.",
                );
            } else {
                let want = format!("refs/heads/{}", job.branch);
                let has = out.lines().any(|l| l.trim_end().ends_with(&want));
                if has {
                    self.check("Branch", Some(true), format!("'{}' found on GitHub", job.branch));
                } else {
                    let head = out
                        .lines()
                        .find(|l| l.starts_with("ref: ") && l.trim_end().ends_with("HEAD"))
                        .and_then(|l| l.split_whitespace().nth(1))
                        .map(|r| r.trim_start_matches("refs/heads/").to_string())
                        .unwrap_or_else(|| "main".into());
                    self.check(
                        "Branch",
                        None,
                        format!(
                            "'{}' isn't on GitHub yet (the main branch there is '{}'). Pushing will create it.",
                            job.branch, head
                        ),
                    );
                }
            }
        } else {
            problems += 1;
            self.check("Git access", Some(false), explain(&o.text()));
        }

        let folder = &job.folder;
        let shown = folder.display().to_string();
        match folder_state(folder) {
            FolderState::Unset => {
                problems += 1;
                self.check("Folder on this PC", Some(false), "Choose a folder for this project");
            }
            FolderState::Missing => self.check(
                "Folder on this PC",
                Some(true),
                format!("{shown} will be created when you pull"),
            ),
            FolderState::Empty => self.check(
                "Folder on this PC",
                Some(true),
                "Empty folder — pull will download the project here",
            ),
            FolderState::HasFiles => self.check(
                "Folder on this PC",
                None,
                "Has files but isn't linked yet — push uploads them, pull links the folder",
            ),
            FolderState::NotAFolder => {
                problems += 1;
                self.check("Folder on this PC", Some(false), "This path is a file or can't be opened");
            }
            FolderState::GitRepo => {
                let o = self.git(Some(folder), &["remote", "get-url", "origin"]);
                let linked = o.ok
                    && parse_repo(o.stdout.trim())
                        .map(|r| {
                            r.owner.eq_ignore_ascii_case(&job.repo.owner)
                                && r.name.eq_ignore_ascii_case(&job.repo.name)
                        })
                        .unwrap_or(false);
                if linked {
                    self.check("Folder on this PC", Some(true), "Linked to this GitHub project — ready");
                } else if o.ok {
                    self.check(
                        "Folder on this PC",
                        None,
                        format!(
                            "This folder is linked to a different address ({}). Pull or push will re-link it.",
                            o.stdout.trim()
                        ),
                    );
                } else {
                    self.check("Folder on this PC", None, "Git folder without a GitHub link — it will be linked");
                }
            }
        }

        if problems == 0 {
            (true, "Connection OK — ready to pull and push".into())
        } else if problems == 1 {
            (false, "1 problem found — see the connection check".into())
        } else {
            (false, format!("{problems} problems found — see the connection check"))
        }
    }

    fn pull(&self) -> (bool, String) {
        let job = &self.job;
        let folder = job.folder.clone();
        let fs = folder.to_string_lossy().to_string();
        let b = job.branch.as_str();
        match folder_state(&folder) {
            FolderState::Unset => (false, "Choose a folder on this PC first".into()),
            FolderState::NotAFolder => (false, "The chosen path isn't a folder".into()),
            st @ (FolderState::Missing | FolderState::Empty) => {
                if st == FolderState::Missing {
                    if let Err(e) = std::fs::create_dir_all(&folder) {
                        return (false, format!("Couldn't create the folder: {e}"));
                    }
                }
                self.log(LogKind::Info, format!("Downloading {} into {}", job.repo.web_url(), fs));
                let mut o = self.git(None, &["clone", "--branch", b, &job.repo.url, &fs]);
                let mut fell_back = false;
                if !o.ok {
                    let t = o.text().to_lowercase();
                    if t.contains("remote branch") && t.contains("not found") {
                        self.log(LogKind::Info, format!("Branch '{b}' isn't on GitHub — downloading the project's main branch"));
                        o = self.git(None, &["clone", &job.repo.url, &fs]);
                        fell_back = true;
                    }
                }
                if !o.ok {
                    return (false, explain(&o.text()));
                }
                if o.text().contains("empty repository") {
                    let head = format!("refs/heads/{b}");
                    self.git(Some(&folder), &["symbolic-ref", "HEAD", &head]);
                    return (true, "Linked the folder — the GitHub project is empty, so push to add files".into());
                }
                if fell_back {
                    let cur = self.current_branch(&folder);
                    if !cur.is_empty() && cur != b {
                        self.log(LogKind::Info, format!("This project's main branch is '{cur}' — using that"));
                        let _ = self.tx.send(Msg::BranchChanged {
                            project_id: job.project_id.clone(),
                            branch: cur,
                        });
                    }
                }
                (true, format!("Downloaded the project into {fs}"))
            }
            FolderState::GitRepo => {
                if let Err(e) = self.ensure_remote(&folder) {
                    return (false, e);
                }
                let o = self.pull_cmd(&folder);
                if !o.ok {
                    let t = o.text();
                    if t.contains("couldn't find remote ref") {
                        return (false, format!("Branch '{b}' isn't on GitHub yet — push first to create it"));
                    }
                    return (false, explain(&t));
                }
                if o.text().to_lowercase().contains("already up to date") {
                    (true, "Already up to date".into())
                } else {
                    (true, "Pulled the latest changes from GitHub".into())
                }
            }
            FolderState::HasFiles => {
                self.log(
                    LogKind::Info,
                    "This folder has files but isn't linked to GitHub yet — linking it now",
                );
                if let Err(e) = self.init_repo(&folder) {
                    return (false, e);
                }
                if let Err(e) = self.ensure_remote(&folder) {
                    return (false, e);
                }
                let o = self.pull_cmd(&folder);
                if !o.ok {
                    return (false, explain(&o.text()));
                }
                (true, "Linked the folder and pulled the project".into())
            }
        }
    }

    // ───────────── branches & merging ─────────────

    fn require_repo(&self) -> Result<PathBuf, String> {
        match folder_state(&self.job.folder) {
            FolderState::GitRepo => Ok(self.job.folder.clone()),
            FolderState::Unset => Err("Choose a folder on this PC first".into()),
            _ => Err("This folder isn't linked to GitHub yet — Pull or Push once, then you can use branches".into()),
        }
    }

    fn current_branch(&self, dir: &Path) -> String {
        let o = self.git_q(Some(dir), &["symbolic-ref", "--short", "HEAD"]);
        if o.ok {
            return o.stdout.trim().to_string();
        }
        let o = self.git_q(Some(dir), &["rev-parse", "--abbrev-ref", "HEAD"]);
        if o.ok { o.stdout.trim().to_string() } else { String::new() }
    }

    fn fetch(&self, dir: &Path) {
        if self.ensure_remote(dir).is_err() {
            return;
        }
        let o = self.git(Some(dir), &["fetch", "--prune", "origin"]);
        if !o.ok {
            self.log(
                LogKind::Info,
                format!("Couldn't get the latest branches from GitHub ({}) — showing what's on this PC", explain(&o.text())),
            );
        }
    }

    fn list_branches(&self, dir: &Path) -> BranchInfo {
        let refs = |pattern: &str| -> Vec<String> {
            let o = self.git_q(Some(dir), &["for-each-ref", "--format=%(refname:short)", pattern]);
            o.stdout.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
        };
        let local = refs("refs/heads");
        let remote: Vec<String> = refs("refs/remotes/origin")
            .into_iter()
            .filter_map(|r| r.strip_prefix("origin/").map(String::from))
            .filter(|r| r != "HEAD")
            .collect();
        let info = BranchInfo {
            current: self.current_branch(dir),
            local,
            remote,
            merging: dir.join(".git").join("MERGE_HEAD").exists(),
        };
        let _ = self.tx.send(Msg::Branches {
            project_id: self.job.project_id.clone(),
            info: info.clone(),
        });
        info
    }

    fn branches(&self) -> (bool, String) {
        let dir = match self.require_repo() {
            Ok(d) => d,
            Err(e) => return (false, e),
        };
        self.fetch(&dir);
        let info = self.list_branches(&dir);
        (
            true,
            format!("You're on '{}' · {} branches", info.current, info.all().len()),
        )
    }

    fn set_branch(&self, branch: &str) {
        let _ = self.tx.send(Msg::BranchChanged {
            project_id: self.job.project_id.clone(),
            branch: branch.to_string(),
        });
    }

    fn switch(&self, name: &str) -> (bool, String) {
        let dir = match self.require_repo() {
            Ok(d) => d,
            Err(e) => return (false, e),
        };
        self.fetch(&dir);
        let info = self.list_branches(&dir);
        if info.current == name {
            self.set_branch(name);
            return (true, format!("Already on '{name}'"));
        }
        let o = if info.local.iter().any(|b| b == name) {
            self.git(Some(&dir), &["checkout", name])
        } else if info.remote.iter().any(|b| b == name) {
            let tracking = format!("origin/{name}");
            self.git(Some(&dir), &["checkout", "-b", name, "--track", &tracking])
        } else {
            return (false, format!("There's no branch called '{name}'"));
        };
        if !o.ok {
            let t = o.text().to_lowercase();
            self.list_branches(&dir);
            if t.contains("would be overwritten") || t.contains("commit your changes") {
                return (
                    false,
                    "You have changes on this PC that aren't pushed yet. Push them first, then switch branches.".into(),
                );
            }
            return (false, explain(&o.text()));
        }
        self.set_branch(name);
        self.list_branches(&dir);
        (true, format!("Switched to branch '{name}' — your folder now shows its files"))
    }

    fn create_branch(&self, name: &str) -> (bool, String) {
        let name = name.trim();
        let dir = match self.require_repo() {
            Ok(d) => d,
            Err(e) => return (false, e),
        };
        if name.is_empty() {
            return (false, "Type a name for the new branch".into());
        }
        let valid = self.git_q(Some(&dir), &["check-ref-format", "--branch", name]);
        if !valid.ok || name.contains(' ') {
            return (
                false,
                "That isn't a valid branch name. Use letters, numbers, - and / (no spaces).".into(),
            );
        }
        let info = self.list_branches(&dir);
        if info.local.iter().chain(info.remote.iter()).any(|b| b == name) {
            return (false, format!("A branch called '{name}' already exists — switch to it instead"));
        }
        let o = self.git(Some(&dir), &["checkout", "-b", name]);
        if !o.ok {
            return (false, explain(&o.text()));
        }
        self.set_branch(name);
        self.list_branches(&dir);
        (
            true,
            format!("Created branch '{name}' from '{}' and switched to it. Push to put it on GitHub.", info.current),
        )
    }

    fn merge(&self, source: &str) -> (bool, String) {
        let dir = match self.require_repo() {
            Ok(d) => d,
            Err(e) => return (false, e),
        };
        self.fetch(&dir);
        let info = self.list_branches(&dir);
        if info.merging {
            return (false, "A merge is already waiting for you to fix some files. Fix them and Push, or press Undo merge.".into());
        }
        if info.current == source {
            return (false, "Pick a different branch — you can't merge a branch into itself".into());
        }
        let has_local = info.local.iter().any(|b| b == source);
        let has_remote = info.remote.iter().any(|b| b == source);
        // Use GitHub's copy unless this PC has newer, unpushed work on it.
        let target = match (has_local, has_remote) {
            (true, true) => {
                let range = format!("origin/{source}..{source}");
                let ahead = self.git_q(Some(&dir), &["rev-list", "--count", &range]);
                if ahead.stdout.trim().parse::<u32>().unwrap_or(0) > 0 {
                    source.to_string()
                } else {
                    format!("origin/{source}")
                }
            }
            (true, false) => source.to_string(),
            (false, true) => format!("origin/{source}"),
            (false, false) => return (false, format!("There's no branch called '{source}'")),
        };
        let cur = info.current.clone();
        let merge_cmd = |target: &str| {
            let mut args = self.identity_args();
            args.extend(["merge", "--no-edit", target].map(String::from));
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            self.git(Some(&dir), &refs)
        };
        // Catch up with GitHub's copy of the current branch first, so the
        // merged result can be pushed straight away.
        if info.remote.iter().any(|b| *b == cur) {
            self.log(LogKind::Info, format!("First getting the latest '{cur}' from GitHub"));
            let o = merge_cmd(&format!("origin/{cur}"));
            if !o.ok {
                return self.merge_failure(&dir, &o);
            }
        }
        let o = merge_cmd(&target);
        if o.ok {
            self.list_branches(&dir);
            if o.text().to_lowercase().contains("already up to date") {
                return (true, format!("Nothing to merge — '{cur}' already has everything from '{source}'"));
            }
            return (true, format!("Merged '{source}' into '{cur}'. Press Push to send it to GitHub."));
        }
        self.merge_failure(&dir, &o)
    }

    fn merge_failure(&self, dir: &Path, o: &Out) -> (bool, String) {
        let dir = dir.to_path_buf();
        let info = self.list_branches(&dir);
        if info.merging {
            let files = self.git_q(Some(&dir), &["diff", "--name-only", "--diff-filter=U"]);
            let list: Vec<&str> = files.stdout.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            let shown = if list.is_empty() { "some files".to_string() } else { list.join(", ") };
            return (
                false,
                format!(
                    "The merge needs your help: {shown} changed on both branches. Open them, keep the parts you want (look for <<<<<<< marks), then Push — or press Undo merge."
                ),
            );
        }
        let t = o.text().to_lowercase();
        if t.contains("would be overwritten") || t.contains("commit your changes") {
            return (false, "You have changes on this PC that aren't pushed yet. Push them first, then merge.".into());
        }
        (false, explain(&o.text()))
    }

    fn abort_merge(&self) -> (bool, String) {
        let dir = match self.require_repo() {
            Ok(d) => d,
            Err(e) => return (false, e),
        };
        let o = self.git(Some(&dir), &["merge", "--abort"]);
        self.list_branches(&dir);
        if o.ok {
            (true, "Merge undone — your files are back as they were".into())
        } else {
            (false, explain(&o.text()))
        }
    }

    fn push(&self) -> (bool, String) {
        let job = &self.job;
        let folder = job.folder.clone();
        let b = job.branch.as_str();
        match folder_state(&folder) {
            FolderState::Unset => return (false, "Choose a folder on this PC first".into()),
            FolderState::Missing => {
                return (false, "The folder doesn't exist yet — pull first, or choose the folder with your files".into())
            }
            FolderState::Empty => return (false, "The folder is empty — there's nothing to push yet".into()),
            FolderState::NotAFolder => return (false, "The chosen path isn't a folder".into()),
            FolderState::HasFiles => {
                self.log(LogKind::Info, "Linking this folder to GitHub for the first time");
                if let Err(e) = self.init_repo(&folder) {
                    return (false, e);
                }
            }
            FolderState::GitRepo => {}
        }
        if let Err(e) = self.ensure_remote(&folder) {
            return (false, e);
        }

        if folder.join(".git").join("MERGE_HEAD").exists() {
            let check = self.git_q(Some(&folder), &["diff", "--check"]);
            if check.text().contains("conflict marker") {
                return (
                    false,
                    "Some files still have <<<<<<< merge marks. Fix them first, or open Merge and press Undo merge.".into(),
                );
            }
        }

        let o = self.git(Some(&folder), &["add", "-A"]);
        if !o.ok {
            return (false, explain(&o.text()));
        }

        let message = if job.message.trim().is_empty() {
            "Update from GitCraft".to_string()
        } else {
            job.message.trim().to_string()
        };
        let mut args = self.identity_args();
        args.extend(["commit".to_string(), "-m".to_string(), message]);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let o = self.git(Some(&folder), &refs);
        if !o.ok {
            let t = o.text();
            let tl = t.to_lowercase();
            if tl.contains("nothing to commit") || tl.contains("nothing added to commit") {
                self.log(LogKind::Info, "No new changes on this PC — sending anything not yet uploaded");
            } else {
                return (false, explain(&t));
            }
        }

        let target = format!("HEAD:refs/heads/{b}");
        let o = self.git(Some(&folder), &["push", "-u", "origin", &target]);
        if !o.ok {
            let t = o.text().to_lowercase();
            if t.contains("rejected") && (t.contains("fetch first") || t.contains("non-fast-forward")) {
                return (false, "GitHub has changes you don't have yet. Pull first, then push again.".into());
            }
            if t.contains("src refspec") || t.contains("does not match any") {
                return (false, "There are no saved changes to push yet".into());
            }
            return (false, explain(&o.text()));
        }
        if o.text().to_lowercase().contains("everything up-to-date") {
            (true, "GitHub already has everything — nothing new to push".into())
        } else {
            (true, format!("Pushed your changes to GitHub ({b})"))
        }
    }
}
