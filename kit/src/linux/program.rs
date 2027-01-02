//! What is known of a program that runs, and ending it.

use super::apps;
use rustix::process::{kill_process, test_kill_process, Pid, Signal};
use std::time::{Duration, Instant};

/// The program behind a process id, or nothing if it is none of ours to know.
pub fn path_of(id: u32) -> String {
    let path = std::fs::read_link(format!("/proc/{id}/exe")).map(|path| path.to_string_lossy().into_owned());
    if let Ok(path) = path {
        // One that was replaced while it runs, as with every update.
        return path.strip_suffix(" (deleted)").map(String::from).unwrap_or(path);
    }
    let first = std::fs::read(format!("/proc/{id}/cmdline")).unwrap_or_default();
    let first = first.split(|b| *b == 0).next().map(|first| String::from_utf8_lossy(first).into_owned()).unwrap_or_default();
    Some(first).filter(|first| first.starts_with('/')).unwrap_or_default()
}

/// What people call the program in this file.
pub fn description(path: &str) -> Option<String> {
    apps::of_program(path).map(|app| app.name)
}

/// Asks a process to end, and no longer asks when it does not. False if this needs more rights.
pub fn end(id: u32) -> bool {
    const PATIENCE: Duration = Duration::from_millis(1500);
    let Some(process) = Pid::from_raw(id as i32).filter(|_| id > 1) else { return true };
    let is_gone = |error| error == rustix::io::Errno::SRCH;
    match kill_process(process, Signal::TERM) {
        Err(error) => is_gone(error),
        Ok(()) => {
            // One that is paused hears it only when it goes on.
            let _ = kill_process(process, Signal::CONT);
            std::thread::spawn(move || {
                let start = Instant::now();
                while start.elapsed() < PATIENCE {
                    std::thread::sleep(Duration::from_millis(50));
                    if test_kill_process(process).is_err() {
                        return;
                    }
                }
                let _ = kill_process(process, Signal::KILL);
            });
            true
        }
    }
}

/// The same, and only comes back when it is done.
pub fn end_now(id: u32) -> bool {
    let has_ended = end(id);
    let start = Instant::now();
    while has_ended && Pid::from_raw(id as i32).is_some_and(|process| test_kill_process(process).is_ok()) && start.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(40));
    }
    has_ended
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_found_and_ended() {
        let mut child = std::process::Command::new("sleep").arg("50").spawn().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let path = path_of(child.id());
        assert!(path.starts_with('/') && (path.ends_with("sleep") || path.contains("coreutils") || path.contains("busybox")), "{path}");
        assert!(end(child.id()) && !child.wait().unwrap().success());
        assert!(end(child.id()), "what is gone needs no more rights");
        assert!(end(1) && path_of(u32::MAX).is_empty());
    }
}
