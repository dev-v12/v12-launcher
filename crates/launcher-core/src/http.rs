//! HTTPS: small files (manifests, signatures) and verified downloads.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use sha2::{Digest, Sha256};

use crate::Result;

/// The message a cancelled download ends with.
pub const CANCELLED: &str = "cancelled";

#[derive(Clone)]
pub struct Http {
    small: ureq::Agent,
    large: ureq::Agent,
    allow_loopback_http: bool,
}

impl Http {
    /// `user_agent` is sent with every request, e.g. `V12Launcher/0.1.0`.
    pub fn new(user_agent: &str, allow_loopback_http: bool) -> Self {
        let agent = |timeout: Option<Duration>| -> ureq::Agent {
            ureq::Agent::config_builder()
                .user_agent(user_agent)
                .timeout_global(timeout)
                .timeout_connect(Some(Duration::from_secs(15)))
                .https_only(!allow_loopback_http)
                .build()
                .into()
        };
        Self {
            small: agent(Some(Duration::from_secs(30))),
            large: agent(None),
            allow_loopback_http,
        }
    }

    /// The body of `url`, refused when larger than `max` bytes.
    pub fn get_small(&self, url: &str, max: u64) -> Result<Vec<u8>> {
        check_url(url, self.allow_loopback_http)?;
        // A dropped connection (reset, broken pipe, a busy server) is tried again twice, after a
        // short pause; an answer from the server, such as a 404, is not.
        let mut attempt = 0;
        let mut response = loop {
            match self.small.get(url).call() {
                Ok(response) => break response,
                Err(e) if attempt < 2 && !matches!(e, ureq::Error::StatusCode(_)) => {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(400 * attempt));
                }
                Err(e) => return Err(describe(url, e)),
            }
        };
        let mut body = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(max + 1)
            .read_to_end(&mut body)
            .with_context(|| format!("reading {url}"))?;
        if body.len() as u64 > max {
            bail!("{url} is larger than expected");
        }
        Ok(body)
    }

    /// Downloads `url` to `dest`, checking it is exactly `size` bytes with SHA-256 `sha256`.
    /// The file only appears at `dest` once it has passed; `progress` gets `(done, total)`.
    pub fn download(
        &self,
        url: &str,
        dest: &Path,
        size: u64,
        sha256: &str,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> Result<()> {
        check_url(url, self.allow_loopback_http)?;
        if dest.is_file() && file_sha256(dest).is_ok_and(|h| h.eq_ignore_ascii_case(sha256)) {
            progress(size, size);
            return Ok(());
        }
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let part = dest.with_extension("part");
        let result = self.fetch(url, &part, size, sha256, progress, cancel);
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        result?;
        std::fs::rename(&part, dest)
            .with_context(|| format!("moving the download to {}", dest.display()))
    }

    fn fetch(
        &self,
        url: &str,
        part: &Path,
        size: u64,
        sha256: &str,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> Result<()> {
        let mut response = self.large.get(url).call().map_err(|e| describe(url, e))?;
        let mut reader = response.body_mut().with_config().limit(size + 1).reader();
        let mut file =
            std::fs::File::create(part).with_context(|| format!("creating {}", part.display()))?;
        let mut hasher = Sha256::new();
        let mut done = 0u64;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            if cancel.load(Ordering::Relaxed) {
                bail!(CANCELLED);
            }
            let n = reader
                .read(&mut buf)
                .context("the download was interrupted")?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if done > size {
                bail!("the download is larger than the release says, so it wasn't installed");
            }
            hasher.update(&buf[..n]);
            file.write_all(&buf[..n])?;
            progress(done, size);
        }
        file.sync_all()?;
        if done != size {
            bail!("the download stopped early ({done} of {size} bytes)");
        }
        if !hex::encode(hasher.finalize()).eq_ignore_ascii_case(sha256) {
            bail!("the download doesn't match its published SHA-256, so it wasn't installed");
        }
        Ok(())
    }
}

/// `https://…`, or `http://` to this computer (127.0.0.1, ::1, localhost) when allowed, for
/// testing against a local server.
pub fn check_url(url: &str, allow_loopback_http: bool) -> Result<()> {
    if url.starts_with("https://") && url.len() > "https://".len() {
        return Ok(());
    }
    if allow_loopback_http && let Some(rest) = url.strip_prefix("http://") {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let host = host
            .rsplit_once(':')
            .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()))
            .map_or(host, |(h, _)| h);
        if matches!(host, "127.0.0.1" | "[::1]" | "localhost") {
            return Ok(());
        }
    }
    Err(anyhow!("{url} isn't an https:// link"))
}

pub fn file_sha256(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

fn describe(url: &str, e: ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::StatusCode(404) => anyhow!("nothing published at {url} yet (HTTP 404)"),
        ureq::Error::StatusCode(403 | 429) => {
            anyhow!("GitHub refused the request for now (rate limit); try again later")
        }
        ureq::Error::StatusCode(code) => anyhow!("{url} answered HTTP {code}"),
        other => anyhow!("couldn't reach {url}: {other}"),
    }
}
