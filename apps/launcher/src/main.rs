// Release builds on Windows are window apps (no console window); the command line attaches to
// the terminal it was started from instead.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod config;
mod gui;
mod theme;
mod widgets;

fn main() {
    launcher_core::self_update::finish();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = cli::wanted(&args);
    #[cfg(windows)]
    if cli {
        attach_console();
    }
    if matches!(args.first().map(String::as_str), Some("--help" | "-h")) {
        print!("{}", cli::HELP);
        return;
    }
    let config = config::load();
    if let (Ok(config), Ok(exe)) = (&config, std::env::current_exe()) {
        // Lets apps find the launcher to hand their updates to it.
        let _ = config
            .updater
            .store
            .write_launcher_location(&exe, &config.version.to_string());
    }
    let result = if cli {
        config
            .and_then(|c| cli::run(&c, args))
            .map_err(|e| format!("error: {e:#}"))
    } else {
        gui::run(config)
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn attach_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: takes no pointers; it fails harmlessly when there is no parent console.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
