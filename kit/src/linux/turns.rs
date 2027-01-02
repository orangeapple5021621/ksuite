//! Programs that change the same file do so one after the other.

use rustix::fs::{flock, FlockOperation};
use std::fs::File;
use std::time::{Duration, Instant};

/// Runs `job` while no other program is in the middle of one with the same name.
pub fn take<T>(name: &str, job: impl FnOnce() -> T) -> T {
    const PATIENCE: Duration = Duration::from_secs(2);
    let start = Instant::now();
    // Closing the file, at the latest when the program ends, lets the next one go on.
    let turn = File::create(super::post::folder().join(name.replace(' ', "-") + ".turn"));
    if let Ok(turn) = &turn {
        while flock(turn, FlockOperation::NonBlockingLockExclusive).is_err() && start.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    job()
}
