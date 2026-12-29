//! Small calls into Windows used by the menu and the bar.

use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;

pub fn power(action: &str) {
    let shutdown = |arguments: &[&str]| {
        let _ = std::process::Command::new("shutdown.exe").args(arguments).spawn();
    };
    match action {
        "off" => shutdown(&["/s", "/t", "0"]),
        "restart" => shutdown(&["/r", "/t", "0"]),
        "signout" => shutdown(&["/l"]),
        "lock" => _ = unsafe { LockWorkStation() },
        "sleep" => _ = unsafe { SetSuspendState(false, false, false) },
        _ => {}
    }
}
