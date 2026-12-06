//! Where apps live on disk and what the launcher remembers about them.
//!
//! ```text
//! <data>/state.json                     installed versions and settings
//! <data>/launcher.json                  where the launcher is, for apps that hand updates to it
//! <data>/downloads/                     verified downloads waiting to be unpacked
//! <data>/apps/<id>/<version>/…          one folder per installed version
//! ```
//!
//! `<data>` is `~/Library/Application Support/<name>` on macOS, `%LOCALAPPDATA%\<name>` on
//! Windows and `~/.local/share/<name>` on Linux. A new version is unpacked into its own folder
//! next to the current one and only then made current, so an update never leaves a half-written
//! app, and the app can keep running while it downloads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::Result;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub apps: BTreeMap<String, InstalledApp>,
    pub settings: Settings,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledApp {
    pub current: Version,
    /// Kept on disk for rollback.
    #[serde(default)]
    pub previous: Option<Version>,
    /// The program to start for each kept version, relative to its folder.
    pub exec: BTreeMap<String, String>,
    /// Unix seconds.
    pub installed_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Install updates as soon as they are found.
    pub auto_update: bool,
    /// Minutes between automatic checks; 0 checks only when asked.
    pub check_every_minutes: u64,
    /// App ids kept at the top of the list.
    pub pinned: Vec<String>,
    /// `name`, `name-desc` or `recent`.
    pub sort: String,
    /// Rows instead of cards.
    pub list_view: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_update: false,
            check_every_minutes: 60,
            pinned: Vec::new(),
            sort: "name".into(),
            list_view: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    /// The store in the standard data folder, `folder_name` being your launcher's name.
    pub fn standard(folder_name: &str) -> Result<Self> {
        let base = dirs::data_local_dir().context("this system has no data folder")?;
        Ok(Self::at(base.join(folder_name)))
    }

    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn app_dir(&self, id: &str) -> PathBuf {
        self.root.join("apps").join(id)
    }

    pub fn version_dir(&self, id: &str, version: &Version) -> PathBuf {
        self.app_dir(id).join(version.to_string())
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.root.join("downloads")
    }

    fn state_path(&self) -> PathBuf {
        self.root.join("state.json")
    }

    /// The saved state; empty when there is none or it can't be read.
    pub fn load(&self) -> State {
        std::fs::read(self.state_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Reads the state, lets `change` edit it, and saves it. Reading right before writing keeps
    /// changes made meanwhile by another launcher process (an app asking for its own update).
    pub fn update<T>(&self, change: impl FnOnce(&mut State) -> T) -> Result<T> {
        let mut state = self.load();
        let out = change(&mut state);
        write_atomic(&self.state_path(), &serde_json::to_vec_pretty(&state)?)?;
        Ok(out)
    }

    /// The program to start for `app`'s current version.
    pub fn exec_path(&self, id: &str, app: &InstalledApp) -> Option<PathBuf> {
        let rel = app.exec.get(&app.current.to_string())?;
        Some(self.version_dir(id, &app.current).join(rel))
    }

    /// Records where the launcher's executable is, so apps can hand their updates to it.
    pub fn write_launcher_location(&self, exe: &Path, version: &str) -> Result<()> {
        let json = serde_json::json!({ "exe": exe, "version": version });
        write_atomic(
            &self.root.join("launcher.json"),
            &serde_json::to_vec_pretty(&json)?,
        )
    }
}

/// Writes `bytes` to a temporary file beside `path`, then renames it over `path`.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("no parent folder")?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    std::fs::write(&tmp, bytes).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("saving {}", path.display()))
}
