//! `launcher-release`: everything needed to publish an update.
//!
//! ```text
//! launcher-release keygen [--out update-signing-key.txt]
//! launcher-release pack <folder-or-file> <out.tar.gz|out.zip> [--name <top-level name>]
//! launcher-release manifest --app <id> --version <x.y.z> --base-url <url/> \
//!     --build <platform> <archive> <exec> [--build …] [--notes <text> | --notes-file <file>] \
//!     [--date <rfc3339>] [--key-file <file>] --out <folder>
//! launcher-release sign <file> [--key-file <file>]
//! launcher-release verify <latest.json> --public-key <base64> --app <id>
//! ```
//!
//! The signing key is read from `--key-file`, or else from the `UPDATE_SIGNING_KEY` environment
//! variable (a GitHub Actions secret).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use launcher_core::manifest::{Build, Manifest, archive_kind};
use launcher_core::{platform, signing};

const HELP: &str = "launcher-release: publish updates for the launcher

  keygen   [--out update-signing-key.txt]
           Make a signing key pair. Keep the private key secret (a GitHub secret named
           UPDATE_SIGNING_KEY); put the public key in apps/launcher/update-public-key.txt.

  pack     <folder-or-file> <out.tar.gz|out.zip> [--name <name inside the archive>]
           Pack one build. Use .tar.gz for macOS and Linux, .zip for Windows.

  manifest --app <id> --version <x.y.z> --base-url <https://github.com/o/r/releases/download/vX.Y.Z/>
           --build <platform> <archive> <exec>   (once per platform)
           [--notes <text> | --notes-file <file>] [--date <rfc3339>] [--key-file <file>] --out <folder>
           Write <folder>/latest.json and <folder>/latest.json.sig.
           Platforms: macos-aarch64 macos-x86_64 macos-universal windows-x86_64 windows-aarch64
                      linux-x86_64 linux-aarch64

  sign     <file> [--key-file <file>]          Write <file>.sig.
  verify   <latest.json> --public-key <base64> --app <id>
";

fn main() {
    if let Err(e) = run(std::env::args().skip(1).collect()) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn run(args: Vec<String>) -> anyhow::Result<()> {
    let mut args = Args(args);
    match args.next().as_deref() {
        Some("keygen") => keygen(&mut args),
        Some("pack") => pack(&mut args),
        Some("manifest") => manifest(&mut args),
        Some("sign") => sign(&mut args),
        Some("verify") => verify(&mut args),
        Some("-h" | "--help" | "help") | None => {
            print!("{HELP}");
            Ok(())
        }
        Some(other) => bail!("unknown command \"{other}\"\n\n{HELP}"),
    }
}

fn keygen(args: &mut Args) -> anyhow::Result<()> {
    let out = PathBuf::from(
        args.option("--out")?
            .unwrap_or_else(|| "update-signing-key.txt".into()),
    );
    args.done()?;
    if out.exists() {
        bail!("{} already exists; not overwriting a key", out.display());
    }
    let (private, public) = signing::generate()?;
    write_private(&out, &private)?;
    println!("Private key written to {}", out.display());
    println!(
        "  Add it as a GitHub Actions secret named UPDATE_SIGNING_KEY in every app repository,"
    );
    println!("  keep a copy in your password manager, then delete the file. Never commit it.");
    println!();
    println!("Public key (put it in apps/launcher/update-public-key.txt and in your apps):");
    println!("{public}");
    Ok(())
}

#[cfg(unix)]
fn write_private(path: &Path, key: &str) -> anyhow::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    writeln!(file, "{key}")?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private(path: &Path, key: &str) -> anyhow::Result<()> {
    std::fs::write(path, format!("{key}\n"))?;
    Ok(())
}

fn pack(args: &mut Args) -> anyhow::Result<()> {
    let name = args.option("--name")?;
    let src = PathBuf::from(args.positional("the folder or file to pack")?);
    let out = PathBuf::from(args.positional("the archive to write")?);
    args.done()?;
    if !src.exists() {
        bail!("{} doesn't exist", src.display());
    }
    launcher_core::archive::pack(&src, &out, name.as_deref())?;
    let size = std::fs::metadata(&out)?.len();
    println!(
        "{}  {} bytes  sha256 {}",
        out.display(),
        size,
        launcher_core::http::file_sha256(&out)?
    );
    Ok(())
}

fn manifest(args: &mut Args) -> anyhow::Result<()> {
    let app = args.required("--app")?;
    let version = args.required("--version")?;
    let version = semver::Version::parse(version.trim_start_matches('v'))
        .with_context(|| format!("\"{version}\" isn't a version like 1.2.0"))?;
    let base_url = args.required("--base-url")?;
    let base_url = if base_url.ends_with('/') {
        base_url
    } else {
        format!("{base_url}/")
    };
    let notes = match (args.option("--notes")?, args.option("--notes-file")?) {
        (Some(_), Some(_)) => bail!("use --notes or --notes-file, not both"),
        (Some(text), None) => text,
        (None, Some(file)) => {
            std::fs::read_to_string(&file).with_context(|| format!("reading {file}"))?
        }
        (None, None) => String::new(),
    };
    let date = args.option("--date")?;
    let key = signing_key(args.option("--key-file")?)?;
    let out = PathBuf::from(args.required("--out")?);
    let mut platforms = BTreeMap::new();
    while let Some([key_name, archive, exec]) = args.triple("--build")? {
        if !platform::ALL_KEYS.contains(&key_name.as_str()) {
            bail!(
                "unknown platform \"{key_name}\"; use one of {}",
                platform::ALL_KEYS.join(", ")
            );
        }
        let archive = PathBuf::from(archive);
        let file_name = archive
            .file_name()
            .context("--build needs an archive file")?
            .to_string_lossy()
            .into_owned();
        if !file_name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
        {
            bail!(
                "rename {file_name}: release file names may only use letters, digits, '.', '_', '-' and '+'"
            );
        }
        if archive_kind(&file_name).is_none() {
            bail!("{file_name} must be a .tar.gz or .zip (make one with `launcher-release pack`)");
        }
        let size = std::fs::metadata(&archive)
            .with_context(|| format!("reading {}", archive.display()))?
            .len();
        let build = Build {
            url: format!("{base_url}{file_name}"),
            sha256: launcher_core::http::file_sha256(&archive)?,
            size,
            exec,
        };
        if platforms.insert(key_name.clone(), build).is_some() {
            bail!("{key_name} is listed twice");
        }
    }
    args.done()?;
    let manifest = Manifest {
        app,
        version,
        notes,
        pub_date: date,
        platforms,
    };
    let loopback =
        base_url.starts_with("http://127.0.0.1") || base_url.starts_with("http://localhost");
    manifest.validate(loopback)?;
    let bytes = serde_json::to_vec_pretty(&manifest)?;
    std::fs::create_dir_all(&out)?;
    std::fs::write(out.join("latest.json"), &bytes)?;
    std::fs::write(out.join("latest.json.sig"), signing::sign(&key, &bytes))?;
    println!(
        "Wrote {} and latest.json.sig for {} {} ({} platforms)",
        out.join("latest.json").display(),
        manifest.app,
        manifest.version,
        manifest.platforms.len()
    );
    Ok(())
}

fn sign(args: &mut Args) -> anyhow::Result<()> {
    let key = signing_key(args.option("--key-file")?)?;
    let file = PathBuf::from(args.positional("the file to sign")?);
    args.done()?;
    let bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
    let mut sig_path = file.clone().into_os_string();
    sig_path.push(".sig");
    std::fs::write(&sig_path, signing::sign(&key, &bytes))?;
    println!("Wrote {}", PathBuf::from(sig_path).display());
    Ok(())
}

fn verify(args: &mut Args) -> anyhow::Result<()> {
    let public = args.required("--public-key")?;
    let app = args.required("--app")?;
    let file = PathBuf::from(args.positional("latest.json")?);
    args.done()?;
    let bytes = std::fs::read(&file)?;
    let mut sig_path = file.into_os_string();
    sig_path.push(".sig");
    let sig = std::fs::read_to_string(&sig_path).context("reading the .sig file next to it")?;
    let manifest = Manifest::parse_signed(
        &bytes,
        &sig,
        &signing::parse_public_key(&public)?,
        &app,
        true,
    )?;
    println!(
        "OK: {} {} is signed by this key; platforms: {}",
        manifest.app,
        manifest.version,
        manifest
            .platforms
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(())
}

fn signing_key(file: Option<String>) -> anyhow::Result<signing::SigningKey> {
    let text = match file {
        Some(f) => std::fs::read_to_string(&f).with_context(|| format!("reading {f}"))?,
        None => std::env::var("UPDATE_SIGNING_KEY")
            .context("no signing key: pass --key-file or set UPDATE_SIGNING_KEY")?,
    };
    signing::parse_signing_key(&text)
}

/// A tiny argument reader: options anywhere, positionals in order.
struct Args(Vec<String>);

impl Args {
    fn next(&mut self) -> Option<String> {
        (!self.0.is_empty()).then(|| self.0.remove(0))
    }

    fn option(&mut self, name: &str) -> anyhow::Result<Option<String>> {
        let Some(i) = self.0.iter().position(|a| a == name) else {
            return Ok(None);
        };
        if i + 1 >= self.0.len() {
            bail!("{name} needs a value");
        }
        let value = self.0.remove(i + 1);
        self.0.remove(i);
        Ok(Some(value))
    }

    fn required(&mut self, name: &str) -> anyhow::Result<String> {
        self.option(name)?
            .with_context(|| format!("{name} is required"))
    }

    fn triple(&mut self, name: &str) -> anyhow::Result<Option<[String; 3]>> {
        let Some(i) = self.0.iter().position(|a| a == name) else {
            return Ok(None);
        };
        if i + 3 >= self.0.len() {
            bail!("{name} needs three values: <platform> <archive> <exec>");
        }
        let values: Vec<String> = self.0.drain(i..i + 4).skip(1).collect();
        Ok(Some([
            values[0].clone(),
            values[1].clone(),
            values[2].clone(),
        ]))
    }

    fn positional(&mut self, what: &str) -> anyhow::Result<String> {
        match self.0.iter().position(|a| !a.starts_with("--")) {
            Some(i) => Ok(self.0.remove(i)),
            None => bail!("missing {what}"),
        }
    }

    fn done(&self) -> anyhow::Result<()> {
        match self.0.first() {
            Some(extra) => bail!("unexpected \"{extra}\""),
            None => Ok(()),
        }
    }
}
