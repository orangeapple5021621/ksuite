//! Keeps what was copied when the program closes. Here the clipboard holds nothing itself: it only knows which program
//! has to be asked, and with that program everything copied in it would be gone.

use super::screen::Screen;
use std::os::fd::{AsRawFd, RawFd};

unsafe extern "C" {
    fn fork() -> i32;
    fn _exit(code: i32) -> !;
}

/// Leaves a second half of this program behind that gives what was copied to others, until something else is copied.
/// It has no windows and nothing to do in between.
pub fn leave_behind(screen: &mut dyn Screen) {
    // SAFETY: the other half only goes on with memory and the line to the display, both of which are its own copies.
    if !screen.has_copied() || unsafe { fork() } != 0 {
        return;
    }
    let _ = rustix::process::setsid();
    shut_all_but(screen.fd().as_raw_fd());
    screen.give_copied();
    unsafe { _exit(0) }
}

/// Whoever waits for this program to end waits for all of its lines to be closed: pipes, and its names on the bus.
fn shut_all_but(kept: RawFd) {
    if let Ok(nothing) = std::fs::File::options().read(true).write(true).open("/dev/null") {
        let _ = rustix::stdio::dup2_stdin(&nothing);
        let _ = rustix::stdio::dup2_stdout(&nothing);
        let _ = rustix::stdio::dup2_stderr(&nothing);
    }
    let open = std::fs::read_dir("/proc/self/fd").map(|all| all.flatten().filter_map(|one| one.file_name().to_str()?.parse().ok()).collect::<Vec<RawFd>>());
    for line in open.unwrap_or_default().into_iter().filter(|line| *line > 2 && *line != kept) {
        // SAFETY: nothing of this half uses them any more, and it ends without cleaning up after itself.
        unsafe { rustix::io::close(line) };
    }
}
