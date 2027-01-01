//! What happens once a day: looking through the PC, and fetching what is newly known.

use crate::guard::Guard;
use crate::{news, sweep};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::System::SystemInformation::GetLocalTime;

/// After the start everything else has more to do.
const FIRST_FETCH: Duration = Duration::from_secs(120);
const FIRST_SCAN: Duration = Duration::from_secs(900);
/// Whoever cannot be reached now is not asked every minute.
const FETCH_AGAIN: Duration = Duration::from_secs(3600);

/// The day as a number that is another one tomorrow, and the hour.
fn today() -> (String, u32) {
    let now = unsafe { GetLocalTime() };
    (format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay), now.wHour as u32)
}

/// Whether it is time and was not done today. What was missed while the PC was off comes later that day.
fn is_due(done: &str, day: &str, hour: u32, wished: u32) -> bool {
    !done.starts_with(day) && hour >= wished
}

fn read(file: &Path) -> String {
    std::fs::read_to_string(file).unwrap_or_default()
}

pub fn run(guard: &Arc<Guard>) {
    let start = Instant::now();
    let (scanned, fetched) = (guard.home.join("last scan.txt"), guard.home.join("last fetch.txt"));
    let mut tried: Option<Instant> = None;
    while !guard.is_ending.load(Relaxed) {
        let (options, (day, hour)) = (guard.options(), today());
        let is_free = !guard.is_busy();
        let may_try = tried.map_or(start.elapsed() > FIRST_FETCH, |tried| tried.elapsed() > FETCH_AGAIN);
        if options.is("fetch") && may_try && is_free && is_due(&read(&fetched), &day, hour, 0) {
            tried = Some(Instant::now());
            if news::fetch(guard).is_ok() {
                let _ = std::fs::write(&fetched, &day);
            }
        }
        let wished = options.get("hour").parse().unwrap_or(12);
        if options.get("daily") != "off" && start.elapsed() > FIRST_SCAN && is_free && is_due(&read(&scanned), &day, hour, wished) {
            sweep::start(guard, options.get("daily"));
        }
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// Remembers when somebody looked through the PC last.
pub fn note(guard: &Guard) {
    let now = unsafe { GetLocalTime() };
    let _ = std::fs::write(guard.home.join("last scan.txt"), format!("{} {:02}:{:02}", today().0, now.wHour, now.wMinute));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn once_a_day_and_not_too_early() {
        assert!(is_due("2026-12-28 12:01", "2026-12-29", 12, 12));
        assert!(!is_due("2026-12-28 12:01", "2026-12-29", 11, 12));
        assert!(!is_due("2026-12-29 09:01", "2026-12-29", 15, 12));
        assert!(is_due("", "2026-12-29", 23, 12));
    }
}
