//! `latest.json`: what one release of one app offers.
//!
//! ```json
//! {
//!   "app": "my-app",
//!   "version": "1.2.0",
//!   "notes": "What changed",
//!   "pub_date": "2026-11-24T12:00:00Z",
//!   "platforms": {
//!     "macos-aarch64": {
//!       "url": "https://github.com/you/my-app/releases/download/v1.2.0/my-app-1.2.0-macos-aarch64.tar.gz",
//!       "sha256": "…64 hex…",
//!       "size": 123456789,
//!       "exec": "My App.app/Contents/MacOS/My App"
//!     }
//!   }
//! }
//! ```
//!
//! `exec` is the program to start, relative to the unpacked archive. The file is only trusted
//! after its signature checks out ([`Manifest::parse_signed`]).

use std::collections::BTreeMap;
use std::path::{Component, Path};

use anyhow::{Context, bail};
use ed25519_dalek::VerifyingKey;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::Result;

/// The largest `latest.json` read.
pub const MAX_MANIFEST_BYTES: u64 = 1 << 20;
/// The largest single build accepted (8 GiB).
pub const MAX_BUILD_BYTES: u64 = 8 << 30;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub app: String,
    pub version: Version,
    #[serde(default)]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pub_date: Option<String>,
    pub platforms: BTreeMap<String, Build>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub exec: String,
}

impl Manifest {
    /// Reads `bytes` only after `signature` proves they came from your key unchanged, and only
    /// if they describe `expected_app` (so a signed file for one app can't be served for another).
    pub fn parse_signed(
        bytes: &[u8],
        signature: &str,
        key: &VerifyingKey,
        expected_app: &str,
        allow_loopback_http: bool,
    ) -> Result<Self> {
        crate::signing::verify(key, bytes, signature)?;
        let manifest: Manifest =
            serde_json::from_slice(bytes).context("latest.json isn't a valid update manifest")?;
        if manifest.app != expected_app {
            bail!(
                "latest.json is for \"{}\", not \"{expected_app}\"",
                manifest.app
            );
        }
        manifest.validate(allow_loopback_http)?;
        Ok(manifest)
    }

    /// Checks every field the launcher acts on.
    pub fn validate(&self, allow_loopback_http: bool) -> Result<()> {
        if !valid_id(&self.app) {
            bail!("\"{}\" isn't a valid app id (use a-z, 0-9 and -)", self.app);
        }
        if self.platforms.is_empty() {
            bail!("latest.json lists no builds");
        }
        for (key, build) in &self.platforms {
            if !crate::platform::ALL_KEYS.contains(&key.as_str()) {
                bail!("unknown platform \"{key}\" in latest.json");
            }
            crate::http::check_url(&build.url, allow_loopback_http)
                .with_context(|| format!("the {key} build's link"))?;
            if archive_kind(&build.url).is_none() {
                bail!("the {key} build must be a .zip or .tar.gz");
            }
            if build.sha256.len() != 64 || !build.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                bail!("the {key} build's sha256 isn't a SHA-256");
            }
            if build.size == 0 || build.size > MAX_BUILD_BYTES {
                bail!("the {key} build's size is out of range");
            }
            if !safe_relative_path(&build.exec) {
                bail!("the {key} build's exec must be a path inside the archive");
            }
        }
        Ok(())
    }

    /// The build for this computer and its key, best match first.
    pub fn build_for_this_computer(&self) -> Option<(&str, &Build)> {
        self.build_for(&crate::platform::build_keys())
    }

    pub fn build_for(&self, keys: &[&str]) -> Option<(&str, &Build)> {
        keys.iter()
            .find_map(|k| self.platforms.get_key_value(*k))
            .map(|(k, b)| (k.as_str(), b))
    }
}

/// `.zip` or `.tar.gz`, from the end of a URL or file name.
pub fn archive_kind(name: &str) -> Option<&'static str> {
    let name = name
        .split(['?', '#'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase();
    if name.ends_with(".zip") {
        Some("zip")
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Some("tar.gz")
    } else {
        None
    }
}

/// Lowercase letters, digits and `-`, 1 to 64 characters.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A relative path that stays inside its folder: no root, no drive, no `..`.
pub fn safe_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(url: &str, exec: &str) -> Manifest {
        Manifest {
            app: "demo".into(),
            version: Version::new(1, 2, 0),
            notes: String::new(),
            pub_date: None,
            platforms: BTreeMap::from([(
                "linux-x86_64".into(),
                Build {
                    url: url.into(),
                    sha256: "a".repeat(64),
                    size: 10,
                    exec: exec.into(),
                },
            )]),
        }
    }

    #[test]
    fn rejects_paths_that_leave_the_install_folder() {
        assert!(
            manifest("https://example.com/a.tar.gz", "demo/run")
                .validate(false)
                .is_ok()
        );
        for exec in [
            "../evil",
            "/usr/bin/evil",
            "demo/../../evil",
            "C:\\evil.exe",
            "",
        ] {
            assert!(
                manifest("https://example.com/a.tar.gz", exec)
                    .validate(false)
                    .is_err(),
                "{exec}"
            );
        }
    }

    #[test]
    fn plain_http_is_only_allowed_to_this_computer_in_development() {
        assert!(
            manifest("http://example.com/a.tar.gz", "run")
                .validate(true)
                .is_err()
        );
        assert!(
            manifest("http://127.0.0.1:8000/a.tar.gz", "run")
                .validate(false)
                .is_err()
        );
        assert!(
            manifest("http://127.0.0.1:8000/a.tar.gz", "run")
                .validate(true)
                .is_ok()
        );
    }

    #[test]
    fn a_signed_manifest_for_another_app_is_refused() {
        let (private, public) = crate::signing::generate().unwrap();
        let bytes = serde_json::to_vec(&manifest("https://example.com/a.tar.gz", "run")).unwrap();
        let sig = crate::signing::sign(
            &crate::signing::parse_signing_key(&private).unwrap(),
            &bytes,
        );
        let key = crate::signing::parse_public_key(&public).unwrap();
        assert!(Manifest::parse_signed(&bytes, &sig, &key, "demo", false).is_ok());
        assert!(Manifest::parse_signed(&bytes, &sig, &key, "other", false).is_err());
    }
}
