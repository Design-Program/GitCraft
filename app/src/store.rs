//! Where the app keeps its own information on this PC.
//!
//! Projects (names, addresses, folders) live in a small JSON file in the
//! user's app-data folder. Access tokens are never written there: they go to
//! the operating system's secure credential store (Windows Credential Manager).
//! Removing a project only removes these records, never the project's files.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const KEYRING_SERVICE: &str = "GitCraft";

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// Address of the repository on GitHub (https URL, SSH URL or owner/name).
    pub repo_url: String,
    pub branch: String,
    /// Folder on this PC where the project's files live.
    pub local_folder: String,
    /// GitHub username (used with the access token).
    pub username: String,
    /// Name and email written into each saved change (commit).
    pub author_name: String,
    pub author_email: String,
    /// Note attached to each push.
    pub commit_message: String,
    pub last_ok: Option<bool>,
    pub last_message: String,
    pub last_time: u64,
}

impl Project {
    pub fn new(n: usize) -> Self {
        Project {
            id: new_id(),
            name: format!("New project {n}"),
            branch: "main".into(),
            commit_message: "Update from GitCraft".into(),
            ..Default::default()
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Store {
    pub version: u32,
    pub projects: Vec<Project>,
    pub selected: Option<String>,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("p{nanos:x}")
}

/// The app's earlier name, before it became GitCraft. Saved projects and
/// tokens kept under that name are carried over once, on first start.
const OLD_NAME: &str = "GitHub EZ Connect";
const OLD_KEYRING_SERVICE: &str = OLD_NAME;

pub fn data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("GitCraft");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config").join("gitcraft");
    }
    PathBuf::from(".gitcraft")
}

/// Where the app kept its information under its earlier name.
pub fn old_data_dir() -> Option<PathBuf> {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return Some(PathBuf::from(appdata).join(OLD_NAME));
    }
    if let Ok(home) = std::env::var("HOME") {
        return Some(PathBuf::from(home).join(".config").join("github-ez-connect"));
    }
    None
}

fn store_file() -> PathBuf {
    data_dir().join("projects.json")
}

/// Copies the project list (and its tokens) saved under the earlier name, if
/// GitCraft has none of its own yet. The old copy is left in place.
fn migrate_from_old_name() {
    if store_file().exists() {
        return;
    }
    let Some(old) = old_data_dir() else { return };
    let old_file = old.join("projects.json");
    let Ok(text) = std::fs::read_to_string(&old_file) else { return };
    let Ok(store) = serde_json::from_str::<Store>(&text) else { return };
    if save(&store).is_err() {
        return;
    }
    for p in &store.projects {
        if token_get(&p.id).is_none() {
            if let Some(t) = keyring::Entry::new(OLD_KEYRING_SERVICE, &p.id)
                .ok()
                .and_then(|e| e.get_password().ok())
            {
                let _ = token_set(&p.id, &t);
            }
        }
    }
}

pub fn load() -> Store {
    migrate_from_old_name();
    let path = store_file();
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|_| {
            // Keep a copy of an unreadable file rather than losing it.
            let _ = std::fs::copy(&path, path.with_extension("json.bak"));
            Store::default()
        }),
        Err(_) => Store::default(),
    }
}

pub fn save(store: &Store) -> Result<(), String> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
    let tmp = dir.join("projects.json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, store_file()).map_err(|e| e.to_string())
}

/// Suggested parent folder for new projects: Documents\GitHub.
pub fn default_projects_dir() -> PathBuf {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Documents").join("GitHub")
}

pub fn token_get(project_id: &str) -> Option<String> {
    keyring::Entry::new(KEYRING_SERVICE, project_id)
        .ok()?
        .get_password()
        .ok()
}

pub fn token_set(project_id: &str, token: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, project_id).map_err(|e| e.to_string())?;
    if token.is_empty() {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    } else {
        entry.set_password(token).map_err(|e| e.to_string())
    }
}
