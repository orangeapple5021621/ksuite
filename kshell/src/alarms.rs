//! Has the clock ring when an alarm or a timer is due. The bar runs all day anyway, so the clock need not.

use kit::clock::{self, Clock, MINUTE};
use kit::Win;
use std::time::SystemTime;

pub const CLOCK: &str = "kclock.exe";
/// Runs out when something is due.
pub const TIMER: usize = 7;
/// Closer than this, a timer is set for the very moment. Anything later is seen at another tick.
const NEAR: u64 = 2 * MINUTE;

#[derive(Default)]
pub struct Watch {
    /// The state of the clock's file that `next` is from.
    read: Option<SystemTime>,
    next: Option<u64>,
}

impl Watch {
    /// Called at every tick, and when the timer runs out.
    pub fn look(&mut self, bar: Win) {
        let now = std::fs::metadata(clock::file()).and_then(|file| file.modified()).ok();
        if now != self.read {
            self.read = now;
            self.next = Clock::read().next();
        }
        let Some(rest) = self.next.map(|next| next.saturating_sub(clock::now())) else { return bar.stop_timer(TIMER) };
        if rest == 0 {
            // The clock writes down what it rings for, and that tells what comes next.
            self.next = None;
            open("--ring");
        } else if rest < NEAR {
            bar.timer(TIMER, rest as u32 + 1, 0);
        }
    }
}

pub fn open(word: &str) {
    let _ = kit::sibling(CLOCK).map(|program| std::process::Command::new(program).arg(word).spawn());
}
