//! Everything the window does, from a terminal or from an app asking for its own update.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use anyhow::{Context, bail};
use launcher_core::updater::Phase;

use crate::config::{self, Config};

pub const HELP: &str = "Usage:
  launcher                              open the window
  launcher --list                       installed and latest versions of every app
  launcher --install <app>              install or update an app
  launcher --update <app> [--wait-pid <pid>] [--open]
                                        update an app; with --open, wait for <pid> to quit
                                        and then open the new version (used by the apps)
  launcher --open <app> [-- <args>…]    open an installed app
  launcher --rollback <app>             go back to the version before the current one
  launcher --uninstall <app>            remove an app
  launcher --self-update                update the launcher itself
  launcher --help
";

/// Whether `args` ask for the command line rather than the window.
pub fn wanted(args: &[String]) -> bool {
    args.first().is_some_and(|a| a.starts_with("--"))
}

pub fn run(config: &Config, mut args: Vec<String>) -> anyhow::Result<()> {
    let command = args.remove(0);
    let forwarded = match args.iter().position(|a| a == "--") {
        Some(i) => args.split_off(i).into_iter().skip(1).collect(),
        None => Vec::new(),
    };
    let wait_pid = take_option(&mut args, "--wait-pid")?
        .map(|p| p.parse::<u32>().context("--wait-pid needs a process id"))
        .transpose()?;
    let open = take_flag(&mut args, "--open");
    let app = |args: &mut Vec<String>| -> anyhow::Result<String> {
        let id = if args.is_empty() {
            bail!("{command} needs an app id")
        } else {
            args.remove(0)
        };
        if config.catalog.get(&id).is_none() {
            bail!(
                "unknown app \"{id}\"; known: {}",
                config
                    .catalog
                    .apps
                    .iter()
                    .map(|a| a.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        Ok(id)
    };
    match command.as_str() {
        "--help" | "-h" => print!("{HELP}"),
        "--list" => list(config),
        "--install" | "--update" => {
            let id = app(&mut args)?;
            let installed = install(config, &id);
            if open {
                // The app quit to be updated: open it again even if the update failed, so the
                // person isn't left with nothing (it reopens on the version it had).
                if let Some(pid) = wait_pid
                    && !launcher_core::process::wait_for_exit(pid, Duration::from_secs(120))
                {
                    bail!("the old copy of {id} is still running");
                }
                config.updater.launch(&id, &forwarded)?;
            }
            installed?;
        }
        "--open" => {
            let id = app(&mut args)?;
            config.updater.launch(&id, &forwarded)?;
        }
        "--rollback" => {
            let id = app(&mut args)?;
            println!("{id} is back on {}", config.updater.rollback(&id)?);
        }
        "--uninstall" => {
            let id = app(&mut args)?;
            config.updater.uninstall(&id)?;
            println!("{id} was removed");
        }
        "--self-update" => self_update(config)?,
        other => bail!("unknown option {other}\n\n{HELP}"),
    }
    if let Some(extra) = args.first() {
        bail!("unexpected \"{extra}\"");
    }
    Ok(())
}

fn list(config: &Config) {
    let state = config.updater.store.load();
    for app in &config.catalog.apps {
        let installed = state
            .apps
            .get(&app.id)
            .map_or_else(|| "not installed".to_string(), |i| i.current.to_string());
        let latest = match config.updater.fetch_manifest(&app.id, &app.manifest_url) {
            Ok(m) if m.build_for_this_computer().is_none() => {
                format!("{} (no build for this computer)", m.version)
            }
            Ok(m) => m.version.to_string(),
            Err(e) => format!("couldn't check: {e:#}"),
        };
        println!(
            "{:<24} installed: {:<16} latest: {latest}",
            app.id, installed
        );
    }
}

fn install(config: &Config, id: &str) -> anyhow::Result<()> {
    let app = config.catalog.get(id).context("unknown app")?;
    let manifest = config.updater.fetch_manifest(id, &app.manifest_url)?;
    let before = config.updater.installed(id).map(|i| i.current);
    if before.as_ref() == Some(&manifest.version) {
        println!("{id} {} is up to date", manifest.version);
        return Ok(());
    }
    let cancel = AtomicBool::new(false);
    let version = config
        .updater
        .install(&manifest, &mut progress_printer(id), &cancel)?;
    eprintln!();
    match before {
        Some(old) => println!("{id} updated from {old} to {version}"),
        None => println!("{id} {version} installed"),
    }
    Ok(())
}

fn self_update(config: &Config) -> anyhow::Result<()> {
    let manifest = config
        .updater
        .fetch_manifest(config::LAUNCHER_ID, &config.launcher_manifest_url)?;
    if manifest.version <= config.version {
        println!("The launcher is up to date ({})", config.version);
        return Ok(());
    }
    let dir = config::self_update_dir(config);
    std::fs::create_dir_all(&dir)?;
    let program = launcher_core::self_update::apply(
        &config.updater.http,
        &manifest,
        &dir,
        &mut progress_printer("launcher"),
        &AtomicBool::new(false),
    )?;
    eprintln!();
    println!(
        "The launcher was updated to {}: {}",
        manifest.version,
        program.display()
    );
    Ok(())
}

fn progress_printer(id: &str) -> impl FnMut(Phase) + '_ {
    let mut last = u64::MAX;
    move |phase| match phase {
        Phase::Downloading { done, total } => {
            let pct = (done * 100).checked_div(total).unwrap_or(0);
            if pct != last {
                last = pct;
                eprint!("\r{id}: downloading {pct}%");
            }
        }
        Phase::Installing => eprint!("\r{id}: installing…      "),
    }
}

fn take_flag(args: &mut Vec<String>, name: &str) -> bool {
    match args.iter().position(|a| a == name) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    }
}

fn take_option(args: &mut Vec<String>, name: &str) -> anyhow::Result<Option<String>> {
    let Some(i) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    if i + 1 >= args.len() {
        bail!("{name} needs a value");
    }
    let value = args.remove(i + 1);
    args.remove(i);
    Ok(Some(value))
}
