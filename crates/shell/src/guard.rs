//! A second, tiny process that waits for the first one to end. However that happens, the
//! Windows taskbar comes back.
use smooth_platform::{taskbar, util};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

/// What a program that has panicked ends with.
pub const PANIC: u32 = 101;

fn spawn(how: &str, pid: u32) {
    if let Ok(exe) = std::env::current_exe() {
        // Its own process group, so closing a console does not take it along.
        let _ = Command::new(exe).args([how, &pid.to_string()]).creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn();
    }
}
pub fn start() {
    spawn("--guard", std::process::id());
}
/// The guard is started by a process that ends at once. That way it belongs to nobody, and
/// "End process tree" in Task Manager does not reach it.
pub fn detach(pid: u32) {
    spawn("--watch", pid);
}

fn timeout_ms(time: Duration) -> u32 {
    u32::try_from(time.as_millis()).unwrap_or(INFINITE - 1)
}
fn should_restart(code: u32, lived: Duration) -> bool {
    (code == PANIC || code >= 0xC000_0000) && lived > Duration::from_secs(60)
}

/// The guard itself.
pub fn watch(pid: u32) {
    let exit = (pid != 0)
        .then(|| {
            // SAFETY: `p` is only used while open and is closed before returning.
            unsafe {
                let p = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
                // Holds almost nothing in memory while it waits.
                let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
                let started = Instant::now();
                WaitForSingleObject(p, INFINITE);
                let mut code = 0;
                let _ = GetExitCodeProcess(p, &mut code);
                let _ = CloseHandle(p);
                Some((code, started.elapsed()))
            }
        })
        .flatten();
    // The next copy may be there already. It looks after the taskbar itself.
    if !running() {
        taskbar::restore();
    }
    let second = Duration::from_secs(1);
    std::thread::sleep(second * 2);
    if !running() {
        taskbar::settle();
        // Come back after a crash, but not in circles, and not when somebody ended it on purpose.
        if exit.is_some_and(|(code, lived)| should_restart(code, lived)) {
            if let Ok(exe) = std::env::current_exe() {
                let _ = Command::new(exe).spawn();
            }
            return;
        }
    }
    // Explorer itself may be down, or just starting. Wait until there is a taskbar to give back,
    // unless another copy has taken over.
    for _ in 0..600 {
        if !taskbar::hidden() || running() {
            break;
        }
        std::thread::sleep(second);
        if running() {
            break;
        }
        taskbar::restore();
        if !taskbar::hidden() {
            std::thread::sleep(second * 2);
            if !running() {
                taskbar::settle();
            }
        }
    }
}

/// Each data folder has its own instance.
fn name() -> HSTRING {
    let id = util::data_dir().to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    HSTRING::from(format!("Local\\SmoothShell-{id:016x}"))
}
fn running() -> bool {
    // SAFETY: `OpenMutexW` returns a valid handle only on `Ok`, which is closed immediately.
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name()).map(|m| CloseHandle(m)).is_ok() }
}
/// `true` when this is the only instance using this data folder.
pub fn alone() -> bool {
    // SAFETY: the handle is kept open until process exit if we created it, or closed immediately otherwise.
    unsafe {
        let Ok(m) = CreateMutexW(None, false, &name()) else { return false };
        // Kept open until the process ends, but not if it belongs to somebody else: it would outlive them.
        let ours = GetLastError() != ERROR_ALREADY_EXISTS;
        if !ours {
            let _ = CloseHandle(m);
        }
        ours
    }
}
/// Wait for a process to end, but not for longer than that.
pub fn ended(pid: u32, time: Duration) -> bool {
    // SAFETY: `p` is valid for the duration of `WaitForSingleObject` and closed right after.
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let gone = WaitForSingleObject(p, timeout_ms(time)) == WAIT_OBJECT_0;
        let _ = CloseHandle(p);
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_saturates_instead_of_wrapping() {
        assert_eq!(timeout_ms(Duration::ZERO), 0);
        assert_eq!(timeout_ms(Duration::from_millis(1500)), 1500);
        assert_eq!(timeout_ms(Duration::from_secs(u64::MAX)), INFINITE - 1);
    }

    #[test]
    fn restart_only_after_late_crash() {
        let short = Duration::from_secs(60);
        let long = Duration::from_secs(61);
        assert!(should_restart(PANIC, long));
        assert!(should_restart(0xC000_0005, long));
        assert!(!should_restart(PANIC, short));
        assert!(!should_restart(0xC000_0005, short));
        assert!(!should_restart(0, long));
        assert!(!should_restart(1, long));
    }
}
