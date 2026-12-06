//! The update system shared by the launcher, the release tool and your own Rust apps.
//!
//! How an update travels:
//!
//! 1. CI builds each platform, packs it ([`archive::pack`]) and writes `latest.json`
//!    ([`manifest::Manifest`]) listing every build's URL, size and SHA-256. The release tool
//!    signs it with your Ed25519 key ([`signing`]) into `latest.json.sig`, and both go up to the
//!    GitHub Release next to the builds.
//! 2. The launcher (or an app checking for itself) downloads
//!    `https://github.com/<owner>/<repo>/releases/latest/download/latest.json` and its `.sig`,
//!    checks the signature against the public key built into it, and compares versions.
//! 3. The build for this computer ([`platform`]) is downloaded and checked against its SHA-256
//!    ([`http`]), unpacked next to the installed version ([`store`]), and only then made current.
//!    The version before it is kept for rollback.

pub mod archive;
pub mod catalog;
pub mod http;
pub mod manifest;
pub mod platform;
pub mod process;
pub mod self_update;
pub mod signing;
pub mod store;
pub mod updater;

pub use catalog::{Catalog, CatalogApp};
pub use manifest::{Build, Manifest};
pub use semver::Version;
pub use updater::{Trust, Updater};

/// Everything returns `anyhow` errors with a sentence a person can read.
pub type Result<T> = anyhow::Result<T>;
