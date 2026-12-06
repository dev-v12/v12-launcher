//! Which installed versions are running, and waiting for a process to quit.

use std::path::Path;
use std::time::{Duration, Instant};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Whether any running program was started from inside `dir`; `None` when the system's process
/// list can't be read.
pub fn running_from(dir: &Path) -> Option<bool> {
    let Ok(dir) = dir.canonicalize() else {
        return Some(false);
    };
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    Some(
        system
            .processes()
            .values()
            .any(|p| p.exe().is_some_and(|exe| exe.starts_with(&dir))),
    )
}

/// Waits until process `pid` has quit, up to `timeout`. Returns whether it quit.
pub fn wait_for_exit(pid: u32, timeout: Duration) -> bool {
    let pid = Pid::from_u32(pid);
    let deadline = Instant::now() + timeout;
    let Ok(mut system) = System::new() else {
        // Can't watch it: give it a moment to close.
        std::thread::sleep(Duration::from_secs(3));
        return true;
    };
    loop {
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        if system.process(pid).is_none() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}
