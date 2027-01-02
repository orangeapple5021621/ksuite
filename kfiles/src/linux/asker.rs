//! The program that waits for an answer.

use rustix::event::{poll, PollFd, PollFlags};
use rustix::process::{pidfd_open, Pid, PidfdFlags};
use std::fs::File;

/// No program knows here where the window of another one is.
pub fn place(_: isize, _: i32, _: i32) -> Option<[i32; 4]> {
    None
}

pub fn belong(_: isize, _: kit::Win) {}

/// Waits until the program that asks is gone. False if nobody knows which one that is.
pub fn outlive(_: isize, process: u32) -> bool {
    let Some(process) = Pid::from_raw(process as i32) else { return false };
    let Ok(program) = pidfd_open(process, PidfdFlags::empty()) else { return false };
    poll(&mut [PollFd::new(&program, PollFlags::IN)], None).is_ok()
}

/// The display gives the keyboard back by itself.
pub fn go_back(_: isize) {}

/// The line for the answer, which nothing that is started from here gets any more.
pub fn take_line() -> Option<File> {
    let line = rustix::io::fcntl_dupfd_cloexec(rustix::stdio::stdout(), 3).ok()?;
    if let Ok(nothing) = File::options().write(true).open("/dev/null") {
        let _ = rustix::stdio::dup2_stdout(nothing);
    }
    Some(line.into())
}
