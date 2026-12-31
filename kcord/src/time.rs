//! Times and days in the words people use.

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// The time here of a moment given in milliseconds since 1970.
pub fn local(ms: u64) -> SYSTEMTIME {
    let ticks = ms.saturating_add(11_644_473_600_000).saturating_mul(10_000);
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&file, &mut world);
        let _ = SystemTimeToTzSpecificLocalTime(None, &world, &mut here);
    }
    here
}

/// A number for the day, to tell days apart and count them.
pub fn day(ms: u64) -> i64 {
    let t = local(ms);
    // Days since the first of March in the year 0.
    let (y, m) = if t.wMonth > 2 { (t.wYear as i64, t.wMonth as i64 - 3) } else { (t.wYear as i64 - 1, t.wMonth as i64 + 9) };
    y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + t.wDay as i64
}

pub fn clock(ms: u64) -> String {
    let t = local(ms);
    format!("{:02}:{:02}", t.wHour, t.wMinute)
}

pub fn date(ms: u64, now: u64) -> String {
    let (t, days) = (local(ms), day(now) - day(ms));
    match days {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => DAYS[t.wDayOfWeek as usize % 7].into(),
        _ if t.wYear == local(now).wYear => format!("{} {}", t.wDay, MONTHS[(t.wMonth as usize + 11) % 12]),
        _ => format!("{} {} {}", t.wDay, MONTHS[(t.wMonth as usize + 11) % 12], t.wYear),
    }
}

/// A day with its year, however near it is.
pub fn full(ms: u64) -> String {
    let t = local(ms);
    format!("{} {} {}", t.wDay, MONTHS[(t.wMonth as usize + 11) % 12], t.wYear)
}

/// How long ago or how soon.
fn away(ms: u64, now: u64) -> String {
    let (gap, is_past) = (now.abs_diff(ms) / 1000, ms <= now);
    let (count, unit) = match gap {
        0..=59 => (gap, "second"),
        60..=3599 => (gap / 60, "minute"),
        3600..=86_399 => (gap / 3600, "hour"),
        86_400..=2_591_999 => (gap / 86_400, "day"),
        2_592_000..=31_535_999 => (gap / 2_592_000, "month"),
        _ => (gap / 31_536_000, "year"),
    };
    let many = if count == 1 { "" } else { "s" };
    if is_past { format!("{count} {unit}{many} ago") } else { format!("in {count} {unit}{many}") }
}

/// A time in a message, in one of the ways Discord knows.
pub fn told(ms: u64, way: &str) -> String {
    let now = crate::model::now();
    match way {
        "t" | "T" => clock(ms),
        "d" | "D" => date(ms, now),
        "R" => away(ms, now),
        _ => format!("{} {}", date(ms, now), clock(ms)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_have_names() {
        const DAY: u64 = 86_400_000;
        let now = 1_798_459_200_000; // 28 December 2026, at noon in London
        assert_eq!((date(now, now), date(now - DAY, now), date(now - 3 * DAY, now)), ("Today".into(), "Yesterday".into(), "Friday".to_string()));
        assert_eq!((date(now - 20 * DAY, now), date(now - 400 * DAY, now)), ("8 December".into(), "23 November 2025".to_string()));
        assert_eq!((away(now - 90_000, now), away(now + 2 * DAY, now)), ("1 minute ago".into(), "in 2 days".to_string()));
    }
}
