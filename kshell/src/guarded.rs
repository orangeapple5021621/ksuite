//! Tells what the guard has found. It is a service and has no screen of its own.

use crate::arrivals::tell;
use kguard::talk::Line;
use std::io::Result;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// Most people have no guard, and looking for one costs next to nothing.
const LOOK_AGAIN: Duration = Duration::from_secs(20);

static IS_THERE: AtomicBool = AtomicBool::new(false);

pub fn watch() {
    std::thread::spawn(|| loop {
        let _ = listen();
        IS_THERE.store(false, Relaxed);
        std::thread::sleep(LOOK_AGAIN);
    });
}

/// Scans wait while somebody plays. The guard forgets this after a while, so it is said again and again.
pub fn play(is_playing: bool) {
    if is_playing && IS_THERE.load(Relaxed) {
        std::thread::spawn(|| kguard::talk::ask(&["busy", "1"]));
    }
}

/// Returns once the guard is gone.
fn listen() -> Result<()> {
    let mut line = Line::open()?;
    let mut last = line.ask(&["last"])?.first().and_then(|line| line[0].parse().ok()).unwrap_or(0u64);
    IS_THERE.store(true, Relaxed);
    loop {
        for event in line.ask(&["wait", &last.to_string()])? {
            last = event.first().and_then(|number| number.parse().ok()).unwrap_or(last).max(last);
            if let Some((leads, button)) = event.get(2).and_then(|kind| way(kind)).filter(|_| event.len() == 6) {
                let _ = tell(&format!("guard {last}"), &event[3], &event[4], leads, button);
            }
        }
    }
}

/// Where a notice about this leads. None for what is only written down.
fn way(kind: &str) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        "bad" | "script" | "odd" | "change" | "off" => ("ksuite:found", "Have a look"),
        "locking" | "ask" => ("ksuite:found", "Decide"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_matters_is_told() {
        assert!(["bad", "locking", "ask"].iter().all(|kind| way(kind).is_some()));
        assert!(["scan", "noted", "cleared"].iter().all(|kind| way(kind).is_none()));
    }
}
