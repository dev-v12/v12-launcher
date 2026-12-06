//! Checking, installing, opening, rolling back and removing apps.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, anyhow, bail};
use ed25519_dalek::VerifyingKey;
use semver::Version;

use crate::Result;
use crate::http::Http;
use crate::manifest::{MAX_MANIFEST_BYTES, Manifest, archive_kind};
use crate::store::{InstalledApp, Store};

/// What decides whether an update is genuine.
#[derive(Clone, Debug)]
pub struct Trust {
    /// Your Ed25519 public key; only manifests it verifies are used.
    pub public_key: VerifyingKey,
    /// Allow `http://127.0.0.1` links, for testing against a local server. Never in releases.
    pub allow_loopback_http: bool,
}

impl Trust {
    pub fn new(public_key_base64: &str, allow_loopback_http: bool) -> Result<Self> {
        Ok(Self {
            public_key: crate::signing::parse_public_key(public_key_base64)?,
            allow_loopback_http,
        })
    }
}

/// Where an install is up to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Downloading { done: u64, total: u64 },
    Installing,
}

/// Fetches `manifest_url` and `manifest_url.sig` and returns the manifest once its signature
/// and contents check out.
pub fn fetch_manifest(
    http: &Http,
    trust: &Trust,
    app_id: &str,
    manifest_url: &str,
) -> Result<Manifest> {
    let bytes = http.get_small(manifest_url, MAX_MANIFEST_BYTES)?;
    let sig = http.get_small(&format!("{manifest_url}.sig"), 1024)?;
    let sig = String::from_utf8(sig).map_err(|_| anyhow!("latest.json.sig isn't text"))?;
    Manifest::parse_signed(
        &bytes,
        &sig,
        &trust.public_key,
        app_id,
        trust.allow_loopback_http,
    )
}

/// For an app checking for itself: the newer release, if there is one with a build for this
/// computer.
pub fn newer_release(
    http: &Http,
    trust: &Trust,
    app_id: &str,
    manifest_url: &str,
    running: &Version,
) -> Result<Option<Manifest>> {
    let manifest = fetch_manifest(http, trust, app_id, manifest_url)?;
    Ok(
        (manifest.version > *running && manifest.build_for_this_computer().is_some())
            .then_some(manifest),
    )
}

pub struct Updater {
    pub http: Http,
    pub trust: Trust,
    pub store: Store,
    /// Passed to apps it opens as `LAUNCHER_EXE`, so they can hand their updates back.
    pub launcher_exe: Option<PathBuf>,
}

impl Updater {
    pub fn new(user_agent: &str, trust: Trust, store: Store) -> Self {
        let http = Http::new(user_agent, trust.allow_loopback_http);
        Self {
            http,
            trust,
            store,
            launcher_exe: std::env::current_exe().ok(),
        }
    }

    pub fn fetch_manifest(&self, app_id: &str, manifest_url: &str) -> Result<Manifest> {
        fetch_manifest(&self.http, &self.trust, app_id, manifest_url)
    }

    pub fn installed(&self, app_id: &str) -> Option<InstalledApp> {
        self.store.load().apps.get(app_id).cloned()
    }

    /// Downloads, verifies and installs `manifest`'s build for this computer next to the current
    /// version, then makes it current and keeps the one before it for rollback. A running copy of
    /// the old version keeps running; the next open starts the new one.
    pub fn install(
        &self,
        manifest: &Manifest,
        progress: &mut dyn FnMut(Phase),
        cancel: &AtomicBool,
    ) -> Result<Version> {
        let id = manifest.app.as_str();
        let version = &manifest.version;
        let (key, build) = manifest.build_for_this_computer().ok_or_else(|| {
            anyhow!(
                "{id} {version} has no build for this computer ({}-{})",
                std::env::consts::OS,
                std::env::consts::ARCH
            )
        })?;
        if let Some(installed) = self.installed(id) {
            if installed.current > *version {
                bail!(
                    "{id} {} is installed, which is newer than {version}",
                    installed.current
                );
            }
            if installed.current == *version
                && self
                    .store
                    .exec_path(id, &installed)
                    .is_some_and(|p| p.is_file())
            {
                return Ok(version.clone());
            }
        }
        let ext = archive_kind(&build.url).context("unknown archive type")?;
        let download = self
            .store
            .downloads_dir()
            .join(format!("{id}-{version}-{key}.{ext}"));
        progress(Phase::Downloading {
            done: 0,
            total: build.size,
        });
        self.http.download(
            &build.url,
            &download,
            build.size,
            &build.sha256,
            &mut |done, total| progress(Phase::Downloading { done, total }),
            cancel,
        )?;

        progress(Phase::Installing);
        let app_dir = self.store.app_dir(id);
        let staging = app_dir.join(format!(".staging-{version}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        let unpacked = crate::archive::extract(&download, &staging).and_then(|()| {
            let exec = staging.join(&build.exec);
            if exec.is_file() {
                Ok(())
            } else {
                Err(anyhow!("the {key} build has no {} inside", build.exec))
            }
        });
        if let Err(e) = unpacked {
            let _ = std::fs::remove_dir_all(&staging);
            // A build that doesn't unpack won't the next time either.
            let _ = std::fs::remove_file(&download);
            return Err(e);
        }
        let target = self.store.version_dir(id, version);
        if target.exists() {
            // Left over from an earlier, unfinished try.
            if crate::process::running_from(&target) == Some(true) {
                let _ = std::fs::remove_dir_all(&staging);
                bail!("{id} {version} is running from its folder; quit it and try again");
            }
            std::fs::remove_dir_all(&target)
                .with_context(|| format!("clearing {}", target.display()))?;
        }
        std::fs::rename(&staging, &target)
            .with_context(|| format!("moving {id} {version} into place"))?;

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        self.store.update(|state| {
            let entry = state
                .apps
                .entry(id.to_string())
                .or_insert_with(|| InstalledApp {
                    current: version.clone(),
                    previous: None,
                    exec: Default::default(),
                    installed_at: now,
                });
            if entry.current != *version {
                entry.previous = Some(std::mem::replace(&mut entry.current, version.clone()));
            }
            entry.exec.insert(version.to_string(), build.exec.clone());
            entry.installed_at = now;
        })?;
        let _ = std::fs::remove_file(&download);
        self.cleanup(id);
        Ok(version.clone())
    }

    /// Starts the current version of `app_id` with `args`; returns its process id.
    pub fn launch(&self, app_id: &str, args: &[String]) -> Result<u32> {
        let installed = self
            .installed(app_id)
            .with_context(|| format!("{app_id} isn't installed"))?;
        let exec = self
            .store
            .exec_path(app_id, &installed)
            .filter(|p| p.is_file())
            .with_context(|| format!("{app_id}'s files are missing; install it again"))?;
        let mut cmd = std::process::Command::new(&exec);
        cmd.args(args).env("LAUNCHER_APP_ID", app_id);
        if let Some(dir) = exec.parent() {
            cmd.current_dir(dir);
        }
        if let Some(launcher) = &self.launcher_exe {
            cmd.env("LAUNCHER_EXE", launcher);
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("couldn't start {}", exec.display()))?;
        let pid = child.id();
        // Reap it when it quits, so it doesn't linger as a zombie while the launcher runs.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(pid)
    }

    /// Makes the kept previous version current again; returns it.
    pub fn rollback(&self, app_id: &str) -> Result<Version> {
        let installed = self
            .installed(app_id)
            .with_context(|| format!("{app_id} isn't installed"))?;
        let previous = installed
            .previous
            .clone()
            .with_context(|| format!("{app_id} has no earlier version kept"))?;
        if !self.store.version_dir(app_id, &previous).is_dir() {
            bail!("{app_id} {previous} is no longer on disk");
        }
        self.store.update(|state| {
            if let Some(entry) = state.apps.get_mut(app_id) {
                let current = std::mem::replace(&mut entry.current, previous.clone());
                entry.previous = Some(current);
            }
        })?;
        Ok(previous)
    }

    pub fn uninstall(&self, app_id: &str) -> Result<()> {
        let dir = self.store.app_dir(app_id);
        if crate::process::running_from(&dir) == Some(true) {
            bail!("{app_id} is running; quit it first");
        }
        if dir.exists() {
            std::fs::remove_dir_all(&dir).with_context(|| format!("removing {}", dir.display()))?;
        }
        self.store.update(|state| state.apps.remove(app_id))?;
        Ok(())
    }

    /// Removes versions other than the current and previous one, and unfinished unpacks,
    /// leaving alone any folder a running program was started from.
    pub fn cleanup(&self, app_id: &str) {
        let Some(installed) = self.installed(app_id) else {
            return;
        };
        let keep: Vec<String> = std::iter::once(&installed.current)
            .chain(installed.previous.as_ref())
            .map(Version::to_string)
            .collect();
        let ours = format!("-{}", std::process::id());
        if let Ok(entries) = std::fs::read_dir(self.store.app_dir(app_id)) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let stale_staging = name.starts_with(".staging-") && !name.ends_with(&ours);
                let old_version = !name.starts_with('.') && !keep.contains(&name);
                if (stale_staging || old_version)
                    && crate::process::running_from(&entry.path()) == Some(false)
                {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
        let _ = self.store.update(|state| {
            if let Some(app) = state.apps.get_mut(app_id) {
                app.exec.retain(|v, _| keep.contains(v));
            }
        });
    }
}
