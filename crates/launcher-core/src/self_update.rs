//! A program updating itself: the launcher, or a Rust app you ship without the launcher.
//!
//! Apps the launcher installed should not replace themselves; they call [`hand_to_launcher`],
//! which asks the launcher to install the update and reopen them.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::{Context, anyhow, bail};

use crate::Result;
use crate::http::Http;
use crate::manifest::{Manifest, archive_kind};
use crate::updater::Phase;

/// Asks the launcher to update `app_id`, wait for this process to quit, then open the new
/// version. Quit right after this returns `Ok`.
///
/// The launcher is found from `LAUNCHER_EXE` (set when the launcher opened this app) or from
/// `launcher.json` in its data folder, `launcher_folder_name` being the launcher's folder name.
pub fn hand_to_launcher(app_id: &str, launcher_folder_name: &str) -> Result<()> {
    let exe = find_launcher(launcher_folder_name).context("the launcher isn't installed")?;
    std::process::Command::new(&exe)
        .args([
            "--update",
            app_id,
            "--wait-pid",
            &std::process::id().to_string(),
            "--open",
        ])
        .spawn()
        .with_context(|| format!("couldn't start {}", exe.display()))?;
    Ok(())
}

/// Whether this program runs from the launcher's apps folder, that is, the launcher installed
/// it and should be the one to update it.
pub fn managed_by_launcher(launcher_folder_name: &str) -> bool {
    let (Some(base), Ok(exe)) = (dirs::data_local_dir(), std::env::current_exe()) else {
        return false;
    };
    let (Ok(apps), Ok(exe)) = (
        base.join(launcher_folder_name).join("apps").canonicalize(),
        exe.canonicalize(),
    ) else {
        return false;
    };
    exe.starts_with(apps)
}

/// The launcher's executable, if it can be found.
pub fn find_launcher(launcher_folder_name: &str) -> Option<PathBuf> {
    if let Some(exe) = std::env::var_os("LAUNCHER_EXE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Some(exe);
    }
    let file = dirs::data_local_dir()?
        .join(launcher_folder_name)
        .join("launcher.json");
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    json.get("exe")?
        .as_str()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
}

/// Downloads and verifies `manifest`'s build for this computer and puts it in place of the
/// running program: the whole `.app` on macOS, the executable (or AppImage) elsewhere. Returns
/// the program to start; start it with [`restart`] and quit.
pub fn apply(
    http: &Http,
    manifest: &Manifest,
    work_dir: &Path,
    progress: &mut dyn FnMut(Phase),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let (key, build) = manifest
        .build_for_this_computer()
        .context("this release has no build for this computer")?;
    let ext = archive_kind(&build.url).context("unknown archive type")?;
    let download = work_dir.join(format!("self-{}-{key}.{ext}", manifest.version));
    http.download(
        &build.url,
        &download,
        build.size,
        &build.sha256,
        &mut |done, total| progress(Phase::Downloading { done, total }),
        cancel,
    )?;
    progress(Phase::Installing);
    let unpacked = work_dir.join(format!(
        "self-{}-unpacked-{}",
        manifest.version,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&unpacked);
    crate::archive::extract(&download, &unpacked)?;
    let new_exec = unpacked.join(&build.exec);
    if !new_exec.is_file() {
        bail!("the {key} build has no {} inside", build.exec);
    }
    let current = std::env::current_exe()?.canonicalize()?;
    let result = replace(&current, &unpacked, &build.exec, &new_exec);
    let _ = std::fs::remove_dir_all(&unpacked);
    if result.is_ok() {
        let _ = std::fs::remove_file(&download);
    }
    result
}

fn replace(current: &Path, unpacked: &Path, exec: &str, new_exec: &Path) -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    if let (Some(old_bundle), Some(new_bundle_rel)) = (bundle_of(current), bundle_prefix(exec)) {
        let inner = Path::new(exec).strip_prefix(&new_bundle_rel)?;
        replace_bundle(&old_bundle, &unpacked.join(&new_bundle_rel))?;
        return Ok(old_bundle.join(inner));
    }
    let _ = (unpacked, exec);
    // An AppImage runs from a read-only mount; the file to replace is the AppImage itself.
    #[cfg(target_os = "linux")]
    if let Some(appimage) = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        let tmp = appimage.with_extension("new");
        std::fs::copy(new_exec, &tmp)?;
        std::fs::rename(&tmp, &appimage)
            .with_context(|| format!("replacing {}", appimage.display()))?;
        return Ok(appimage);
    }
    self_replace::self_replace(new_exec)
        .map_err(|e| anyhow!("couldn't replace {}: {e}", current.display()))?;
    Ok(current.to_path_buf())
}

/// Starts `program` with `args`; the caller should quit right after.
pub fn restart(program: &Path, args: &[String]) -> Result<()> {
    std::process::Command::new(program)
        .args(args)
        .spawn()
        .with_context(|| format!("couldn't start {}", program.display()))?;
    Ok(())
}

/// Call once at startup: removes what the last self-update left behind.
pub fn finish() {
    #[cfg(target_os = "macos")]
    if let Some(bundle) = std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok())
        .as_deref()
        .and_then(bundle_of)
    {
        let _ = std::fs::remove_dir_all(backup_of(&bundle));
    }
}

/// The `.app` bundle `path` is inside, if any.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn bundle_of(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
}

/// `"My App.app"` from `"My App.app/Contents/MacOS/My App"`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn bundle_prefix(exec: &str) -> Option<PathBuf> {
    let mut prefix = PathBuf::new();
    for part in Path::new(exec).components() {
        prefix.push(part);
        if prefix.extension().is_some_and(|e| e == "app") {
            return Some(prefix);
        }
    }
    None
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn backup_of(bundle: &Path) -> PathBuf {
    let mut name = bundle.as_os_str().to_owned();
    name.push(".old");
    PathBuf::from(name)
}

/// Moves the running bundle aside, moves the new one into its place, and puts the old one back
/// if that fails. The old one is deleted by [`finish`] at the next start.
#[cfg(target_os = "macos")]
fn replace_bundle(old: &Path, new: &Path) -> Result<()> {
    let backup = backup_of(old);
    let _ = std::fs::remove_dir_all(&backup);
    std::fs::rename(old, &backup).with_context(|| {
        format!(
            "couldn't move {} aside (is the folder writable?)",
            old.display()
        )
    })?;
    let moved = std::fs::rename(new, old).or_else(|_| {
        // A different disk: copy, keeping symlinks, permissions and signatures.
        let status = std::process::Command::new("/usr/bin/ditto")
            .arg(new)
            .arg(old)
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other("ditto failed"))
        }
    });
    if let Err(e) = moved {
        let _ = std::fs::remove_dir_all(old);
        let _ = std::fs::rename(&backup, old);
        bail!("couldn't put the new version in place: {e}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_bundle_in_an_exec_path() {
        assert_eq!(
            bundle_prefix("My App.app/Contents/MacOS/My App"),
            Some(PathBuf::from("My App.app"))
        );
        assert_eq!(
            bundle_prefix("dist/Tool.app/Contents/MacOS/tool"),
            Some(PathBuf::from("dist/Tool.app"))
        );
        assert_eq!(bundle_prefix("my-app/my-app"), None);
        assert_eq!(
            bundle_of(Path::new("/Applications/X.app/Contents/MacOS/x")),
            Some(PathBuf::from("/Applications/X.app"))
        );
    }
}
