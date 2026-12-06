//! Packing a build into `.tar.gz` or `.zip`, and unpacking it safely.
//!
//! Use `.tar.gz` for macOS and Linux: it keeps the symlinks and executable bits an `.app` bundle
//! or Electron build needs. Use `.zip` for Windows.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Component, Path};

use anyhow::{Context, bail};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;

use crate::Result;
use crate::manifest::archive_kind;

/// Packs `src` (a folder or a single file) into `out`, `.tar.gz` or `.zip` by its name. The
/// archive holds one top-level entry named `name` (by default `src`'s own name).
pub fn pack(src: &Path, out: &Path, name: Option<&str>) -> Result<()> {
    let name = match name {
        Some(n) => n.to_string(),
        None => src
            .file_name()
            .context("the folder to pack has no name")?
            .to_string_lossy()
            .into_owned(),
    };
    if !crate::manifest::safe_relative_path(&name) {
        bail!("\"{name}\" can't be used as the name inside the archive");
    }
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match archive_kind(&out.to_string_lossy()) {
        Some("tar.gz") => pack_tar_gz(src, out, &name),
        Some("zip") => pack_zip(src, out, &name),
        _ => bail!("the archive name must end in .tar.gz or .zip"),
    }
    .with_context(|| format!("packing {} into {}", src.display(), out.display()))
}

fn pack_tar_gz(src: &Path, out: &Path, name: &str) -> Result<()> {
    let gz = GzEncoder::new(BufWriter::new(File::create(out)?), Compression::best());
    let mut tar = tar::Builder::new(gz);
    tar.follow_symlinks(false);
    if src.is_dir() {
        tar.append_dir_all(name, src)?;
    } else {
        tar.append_path_with_name(src, name)?;
    }
    tar.into_inner()?.finish()?.flush()?;
    Ok(())
}

fn pack_zip(src: &Path, out: &Path, name: &str) -> Result<()> {
    let mut zip = zip::ZipWriter::new(BufWriter::new(File::create(out)?));
    add_to_zip(&mut zip, src, name)?;
    zip.finish()?.flush()?;
    Ok(())
}

fn add_to_zip<W: Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    path: &Path,
    name: &str,
) -> Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(mode(&meta));
    if meta.is_dir() {
        zip.add_directory(format!("{name}/"), options)?;
        let mut entries: Vec<_> = std::fs::read_dir(path)?.collect::<std::io::Result<_>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            add_to_zip(
                zip,
                &entry.path(),
                &format!("{name}/{}", entry.file_name().to_string_lossy()),
            )?;
        }
    } else if meta.file_type().is_symlink() {
        let target = std::fs::read_link(path)?;
        zip.add_symlink(name, target.to_string_lossy(), options)?;
    } else {
        zip.start_file(name, options)?;
        std::io::copy(&mut File::open(path)?, zip)?;
    }
    Ok(())
}

#[cfg(unix)]
fn mode(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o777
}

#[cfg(not(unix))]
fn mode(meta: &std::fs::Metadata) -> u32 {
    if meta.is_dir() { 0o755 } else { 0o644 }
}

/// Unpacks `archive` into the folder `dest`, which must not exist yet. Entries that would land
/// outside `dest` (absolute paths, `..`) are refused.
pub fn extract(archive: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        bail!("{} already exists", dest.display());
    }
    std::fs::create_dir_all(dest)?;
    match archive_kind(&archive.to_string_lossy()) {
        Some("tar.gz") => extract_tar_gz(archive, dest),
        Some("zip") => extract_zip(archive, dest),
        _ => bail!("{} isn't a .tar.gz or .zip", archive.display()),
    }
    .with_context(|| format!("unpacking {}", archive.display()))
}

fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<()> {
    let mut tar = tar::Archive::new(GzDecoder::new(BufReader::new(File::open(archive)?)));
    tar.set_preserve_permissions(true);
    tar.set_overwrite(false);
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        if !path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        {
            bail!(
                "the archive has an entry outside its folder: {}",
                path.display()
            );
        }
        // `unpack_in` also refuses to write through a symlink that points outside `dest`.
        if !entry.unpack_in(dest)? {
            bail!(
                "the archive has an entry outside its folder: {}",
                path.display()
            );
        }
    }
    Ok(())
}

fn extract_zip(archive: &Path, dest: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(BufReader::new(File::open(archive)?))?;
    for i in 0..zip.len() {
        let file = zip.by_index(i)?;
        if file.enclosed_name().is_none() {
            bail!(
                "the archive has an entry outside its folder: {}",
                file.name().unwrap_or_default()
            );
        }
    }
    // `extract` creates folders, files, executable bits and symlinks, inside `dest` only.
    zip.extract(dest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(dir: &Path) -> std::path::PathBuf {
        let app = dir.join("My App");
        std::fs::create_dir_all(app.join("bin")).unwrap();
        std::fs::write(app.join("bin/run"), b"#!/bin/sh\necho hi\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(app.join("bin/run"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
            std::os::unix::fs::symlink("bin/run", app.join("link")).unwrap();
        }
        app
    }

    #[test]
    fn both_formats_round_trip_with_executable_bits_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let app = sample(tmp.path());
        for ext in ["tar.gz", "zip"] {
            let out = tmp.path().join(format!("app.{ext}"));
            pack(&app, &out, None).unwrap();
            let dest = tmp.path().join(format!("out-{}", ext.replace('.', "-")));
            extract(&out, &dest).unwrap();
            let run = dest.join("My App/bin/run");
            assert_eq!(std::fs::read(&run).unwrap(), b"#!/bin/sh\necho hi\n");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_ne!(
                    std::fs::metadata(&run).unwrap().permissions().mode() & 0o111,
                    0,
                    "{ext} lost the executable bit"
                );
                assert!(
                    std::fs::symlink_metadata(dest.join("My App/link"))
                        .unwrap()
                        .file_type()
                        .is_symlink(),
                    "{ext} lost the symlink"
                );
            }
        }
    }

    #[test]
    fn an_entry_that_climbs_out_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("evil.tar.gz");
        {
            let gz = GzEncoder::new(File::create(&out).unwrap(), Compression::fast());
            let mut tar = tar::Builder::new(gz);
            let mut header = tar::Header::new_gnu();
            let data = b"x";
            header.set_size(1);
            header.set_mode(0o644);
            // `set_path` refuses `..`, so write the name bytes directly.
            header.as_gnu_mut().unwrap().name[..9].copy_from_slice(b"../escape");
            header.set_cksum();
            tar.append(&header, &data[..]).unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        assert!(extract(&out, &tmp.path().join("dest")).is_err());
        assert!(!tmp.path().join("escape").exists());
    }
}
