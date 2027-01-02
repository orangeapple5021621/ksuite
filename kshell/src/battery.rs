//! Follows the battery for the bar, and warns before it is empty.

use kit::battery::{read, Battery};
use std::sync::Mutex;
use std::time::Duration;

/// Asking takes some laptops a moment, so a thread does it.
const PAUSE: Duration = Duration::from_secs(10);
/// It is told once at each of these, of a hundred.
const LEVELS: [u32; 2] = [Battery::LOW, 7];

static NOW: Mutex<Option<Battery>> = Mutex::new(None);

pub fn now() -> Option<Battery> {
    *NOW.lock().unwrap()
}

/// PCs without a battery are only asked once. `warn` is called when somebody has to know.
pub fn watch(warn: impl Fn(Battery) + Send + 'static) {
    *NOW.lock().unwrap() = read();
    if now().is_none() {
        return;
    }
    std::thread::spawn(move || {
        let mut told = None;
        loop {
            let battery = read();
            *NOW.lock().unwrap() = battery;
            battery.filter(|battery| is_due(&mut told, *battery)).into_iter().for_each(&warn);
            std::thread::sleep(PAUSE);
        }
    });
}

/// `told` is the lowest level that was told since the PC was last plugged in.
fn is_due(told: &mut Option<u32>, battery: Battery) -> bool {
    if battery.is_plugged_in {
        *told = None;
        return false;
    }
    let level = LEVELS.into_iter().filter(|level| battery.full <= *level).min();
    let is_new = level.is_some_and(|level| told.is_none_or(|told| level < told));
    if is_new {
        *told = level;
    }
    is_new
}

/// What it says then.
pub fn words(battery: Battery) -> (String, &'static str) {
    (format!("{}% of the battery left", battery.full), if battery.full <= LEVELS[1] { "Plug the PC in now, or it turns off." } else { "Time to plug the PC in." })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_level_is_told_once_until_the_pc_is_plugged_in() {
        let mut told = None;
        let mut due = |full, is_plugged_in| is_due(&mut told, Battery { full, is_plugged_in });
        assert_eq!([30, 20, 19, 8, 7, 6, 1].map(|full| due(full, false)), [false, true, false, false, true, false, false]);
        assert_eq!([(5, true), (5, false), (15, false), (30, true), (18, false)].map(|(full, is_plugged_in)| due(full, is_plugged_in)), [false, true, false, false, true]);
    }
}
