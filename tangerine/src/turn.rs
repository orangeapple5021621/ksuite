//! Only one Tangerine runs, for the browser's windows and for Kcord's page alike. Whoever comes first prepares it
//! alone. Who comes later waits until that is done, and for one that is just leaving until it is gone.

use crate::home_folder;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::*;

const LEAVING: Duration = Duration::from_secs(20);
const LOOKS: Duration = Duration::from_millis(40);
/// Moving in from another browser takes a while.
const PREPARING: u32 = 20 * 60 * 1000;

/// The one that prepares. Nobody else starts the engine until it is done.
pub struct First {
    prepares: HANDLE,
}

fn name(what: &str) -> HSTRING {
    HSTRING::from(format!("Tangerine {what} {}", home_folder().to_string_lossy().replace('\\', "/")))
}

fn is_mine(mark: HANDLE, patience: u32) -> bool {
    let came = unsafe { WaitForSingleObject(mark, patience) };
    came == WAIT_OBJECT_0 || came == WAIT_ABANDONED
}

fn is_leaving() -> bool {
    let Ok(leaves) = (unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &name("leaves")) }) else { return false };
    let _ = unsafe { CloseHandle(leaves) };
    true
}

/// Tells whether Tangerine is not running yet. The mark that says so lasts as long as this process. One that is on
/// its way out is waited for; one that runs is joined at once, also by who was started to follow the one before it.
pub fn begin() -> Option<First> {
    unsafe {
        let prepares = CreateMutexW(None, false, &name("prepares")).ok()?;
        is_mine(prepares, PREPARING);
        let since = Instant::now();
        loop {
            // Asked first: one that goes between the two questions has let go of its mark by the second.
            let leaves = is_leaving();
            if hold() {
                return Some(First { prepares });
            }
            if !leaves || since.elapsed() > LEAVING {
                break;
            }
            std::thread::sleep(LOOKS);
        }
        let _ = ReleaseMutex(prepares);
        let _ = CloseHandle(prepares);
        None
    }
}

/// Takes the mark of the one that runs, if nobody has it.
pub fn hold() -> bool {
    let Ok(runs) = (unsafe { CreateMutexW(None, false, &name("runs")) }) else { return false };
    let is_mine = is_mine(runs, 0);
    if !is_mine {
        let _ = unsafe { CloseHandle(runs) };
    }
    is_mine
}

impl First {
    /// The engine runs, so the others may come to it.
    pub fn done(self) {
        unsafe {
            let _ = ReleaseMutex(self.prepares);
            let _ = CloseHandle(self.prepares);
        }
    }
}

/// From here on nothing new is taken in. Who comes now waits for the end and begins afresh.
pub fn leave() {
    // Lasts until the process is gone.
    let _ = unsafe { CreateEventW(None, true, true, &name("leaves")) };
}
