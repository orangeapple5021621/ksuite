//! What a program does when something goes wrong that should not.

use std::time::Instant;

/// Notes a crash in crash.txt and starts this program again with `arguments`, unless it
/// crashed right after it started.
pub fn recover(arguments: &'static [&'static str]) {
    let started = Instant::now();
    std::panic::set_hook(Box::new(move |problem| {
        let _ = std::fs::write(crate::settings::folder().join("crash.txt"), problem.to_string());
        if started.elapsed().as_secs() > 20 {
            start_again(arguments);
        }
    }));
}

fn start_again(arguments: &[&str]) {
    if let Ok(program) = std::env::current_exe() {
        let mut command = std::process::Command::new(program);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
        let _ = command.args(arguments).spawn();
    }
}
