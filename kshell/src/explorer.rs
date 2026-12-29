//! Starts Explorer again when it ends, because the desktop and the wallpaper go with it.
//! Windows does that by itself only for the Explorer that it started at sign-in.

use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Ended or crashed: Windows gets a moment to do it first, because a second Explorer opens a folder.
const ENDED: Duration = Duration::from_millis(700);
/// Closed properly: probably an installer, which starts it again when it is done.
const CLOSED: Duration = Duration::from_secs(20);
/// How long Explorer may take until the desktop is there.
const START: Duration = Duration::from_secs(15);

pub fn look_after() {
    let watch = || {
        while unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } == 0 {
            let patience = match desktop() {
                Some(explorer) => wait_for_end(explorer),
                None => ENDED,
            };
            if !is_back(patience) {
                let folder = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into());
                let _ = std::process::Command::new(format!(r"{folder}\explorer.exe")).current_dir(folder).spawn();
                is_back(START);
            }
        }
    };
    let _ = std::thread::Builder::new().name("explorer".into()).stack_size(128 * 1024).spawn(watch);
}

/// The Explorer that holds the desktop.
fn desktop() -> Option<u32> {
    let mut explorer = 0;
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut explorer)) };
    (explorer != 0).then_some(explorer)
}

/// Returns how long to wait for someone else to start it again.
fn wait_for_end(explorer: u32) -> Duration {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, explorer) else {
            std::thread::sleep(START);
            return ENDED;
        };
        let mut code = 1;
        WaitForSingleObject(process, INFINITE);
        let _ = GetExitCodeProcess(process, &mut code);
        let _ = CloseHandle(process);
        if code == 0 { CLOSED } else { ENDED }
    }
}

/// Waits for the desktop, and longer than `patience` while an Explorer is just starting.
fn is_back(patience: Duration) -> bool {
    let since = Instant::now();
    loop {
        if desktop().is_some() {
            return true;
        }
        let limit = if crate::status::is_running(w!("explorer.exe")) { patience.max(START) } else { patience };
        if since.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
