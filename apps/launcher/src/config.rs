//! Your launcher's name, update key, app list and where its own updates come from.
//! Change the constants below, `catalog.json` and `update-public-key.txt` for your product.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, bail};
use launcher_core::store::Store;
use launcher_core::{Catalog, Trust, Updater, Version};

/// Shown in the window title and sent as the HTTP User-Agent.
pub const PRODUCT_NAME: &str = "V12 Launcher";
/// The short label beside the wordmark in the window's header.
pub const SUITE_LABEL: &str = "App suite";
/// The data folder's name (`~/Library/Application Support/<this>`, `%LOCALAPPDATA%\<this>`,
/// `~/.local/share/<this>`). Apps use it to find the launcher; keep it the same forever.
pub const FOLDER_NAME: &str = "V12Launcher";
/// The `app` id in the launcher's own `latest.json`.
pub const LAUNCHER_ID: &str = "launcher";
/// Where the launcher's own updates are published.
pub const LAUNCHER_MANIFEST_URL: &str =
    "https://github.com/dev-v12/v12-launcher/releases/latest/download/latest.json";

const PUBLIC_KEY: &str = include_str!("../update-public-key.txt");
const CATALOG: &str = include_str!("../catalog.json");

pub struct Config {
    pub updater: Arc<Updater>,
    pub catalog: Catalog,
    pub launcher_manifest_url: String,
    pub version: Version,
}

/// Reads the built-in configuration.
///
/// Debug builds (`cargo run`) also read these, for testing against a local server; release
/// builds ignore them:
/// `LAUNCHER_DEV_PUBLIC_KEY`, `LAUNCHER_DEV_CATALOG` (a catalog.json file), `LAUNCHER_DEV_DATA_DIR`,
/// `LAUNCHER_DEV_SELF_MANIFEST_URL`, `LAUNCHER_DEV_VERSION`.
pub fn load() -> anyhow::Result<Config> {
    let dev = |name: &str| {
        if cfg!(debug_assertions) {
            std::env::var(name).ok().filter(|v| !v.is_empty())
        } else {
            None
        }
    };
    let key = dev("LAUNCHER_DEV_PUBLIC_KEY").unwrap_or_else(|| PUBLIC_KEY.trim().to_string());
    if key.starts_with("REPLACE") {
        bail!(
            "No update key is set yet.\n\nRun:  cargo run -p launcher-release -- keygen\n\
             then put the public key it prints into apps/launcher/update-public-key.txt and rebuild."
        );
    }
    let trust =
        Trust::new(&key, cfg!(debug_assertions)).context("apps/launcher/update-public-key.txt")?;
    let catalog = match dev("LAUNCHER_DEV_CATALOG") {
        Some(path) => Catalog::parse(
            &std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?,
        )?,
        None => Catalog::parse(CATALOG)?,
    };
    let store = match dev("LAUNCHER_DEV_DATA_DIR") {
        Some(dir) => Store::at(PathBuf::from(dir)),
        None => Store::standard(FOLDER_NAME)?,
    };
    let version =
        dev("LAUNCHER_DEV_VERSION").unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let updater = Updater::new(
        &format!("{}/{}", PRODUCT_NAME.replace(' ', ""), version),
        trust,
        store,
    );
    Ok(Config {
        updater: Arc::new(updater),
        catalog,
        launcher_manifest_url: dev("LAUNCHER_DEV_SELF_MANIFEST_URL")
            .unwrap_or_else(|| LAUNCHER_MANIFEST_URL.to_string()),
        version: Version::parse(&version).context("the launcher's version")?,
    })
}

/// Where the launcher keeps its own update while it downloads.
pub fn self_update_dir(config: &Config) -> PathBuf {
    config.updater.store.root().join("self-update")
}
