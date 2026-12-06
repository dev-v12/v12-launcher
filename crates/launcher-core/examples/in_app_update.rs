//! How a Rust app checks for its own updates.
//!
//! Add to your app's Cargo.toml:
//! `launcher-core = { git = "https://github.com/dev-v12/v12-launcher" }`
//! and call something like `check_for_update()` at startup (on a background thread) or from a
//! "Check for updates" menu item.

use std::sync::atomic::AtomicBool;

use launcher_core::http::Http;
use launcher_core::{Trust, Version, self_update, updater};

/// Must match the app's `id` in the launcher's catalog.json and `--app` in its release workflow.
const APP_ID: &str = "my-rust-app";
const MANIFEST_URL: &str =
    "https://github.com/YOUR_GITHUB_USER/my-rust-app/releases/latest/download/latest.json";
/// The same public key as apps/launcher/update-public-key.txt.
const PUBLIC_KEY: &str = "5Gje8YXBBFOZsGN8yo+chaHBNSz92O5e5UlT4odPDO4=";
/// FOLDER_NAME in apps/launcher/src/config.rs.
const LAUNCHER_FOLDER: &str = "V12Launcher";

fn main() {
    if let Err(e) = check_for_update() {
        eprintln!("update check failed: {e:#}");
    }
}

fn check_for_update() -> anyhow::Result<()> {
    let trust = Trust::new(PUBLIC_KEY, false)?;
    let http = Http::new(concat!("my-rust-app/", env!("CARGO_PKG_VERSION")), false);
    let running = Version::parse(env!("CARGO_PKG_VERSION"))?;
    let Some(update) = updater::newer_release(&http, &trust, APP_ID, MANIFEST_URL, &running)?
    else {
        println!("Up to date");
        return Ok(());
    };
    println!("Version {} is available:\n{}", update.version, update.notes);
    // (Ask the user here before going on.)

    if self_update::managed_by_launcher(LAUNCHER_FOLDER) {
        // Installed by the launcher: it downloads the update, waits for us to quit, then reopens us.
        self_update::hand_to_launcher(APP_ID, LAUNCHER_FOLDER)?;
    } else {
        // Shipped on its own: replace this program (or .app bundle) and restart.
        let work = std::env::temp_dir().join(format!("{APP_ID}-update"));
        std::fs::create_dir_all(&work)?;
        let program =
            self_update::apply(&http, &update, &work, &mut |_| {}, &AtomicBool::new(false))?;
        self_update::restart(&program, &[])?;
    }
    std::process::exit(0);
}
