//! How times and days are written.

use kit::clock::{self, Alarm, HOUR, MINUTE, SECOND};
use kit::settings::Settings;
use std::sync::OnceLock;

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
pub const WEEKDAYS: u8 = 0b001_1111;
pub const WEEKEND: u8 = 0b110_0000;
pub const EVERY_DAY: u8 = 0b111_1111;

/// Whether the bar shows 7 PM rather than 19:00.
pub fn has_half_days() -> bool {
    static HALF: OnceLock<bool> = OnceLock::new();
    *HALF.get_or_init(|| Settings::load().text("clock") == "12")
}

pub fn time_of(at: u64) -> String {
    let here = clock::local(at);
    clock::time(here.wHour, here.wMinute, has_half_days())
}

/// `Monday`, counted from that day on.
pub fn day_name(from_monday: usize) -> &'static str {
    DAYS[from_monday % 7]
}

fn day_of(at: u64) -> usize {
    (clock::local(at).wDayOfWeek as usize + 6) % 7
}

/// Which days an alarm rings on.
pub fn days(alarm: &Alarm, now: u64) -> String {
    match alarm.days {
        0 => match alarm.next() {
            Some(at) if day_of(at) == day_of(now) => "Today".into(),
            Some(_) => "Tomorrow".into(),
            None => "Once".into(),
        },
        EVERY_DAY => "Every day".into(),
        WEEKDAYS => "Weekdays".into(),
        WEEKEND => "Weekends".into(),
        days => (0..7).filter(|day| days >> day & 1 == 1).map(|day| &DAYS[day][..3]).collect::<Vec<_>>().join(", "),
    }
}

/// `in 7 hours and 12 minutes`
pub fn until(rest: u64) -> String {
    let count = |count: u64, name: &str| (count > 0).then(|| format!("{count} {name}{}", if count == 1 { "" } else { "s" }));
    // The minute that has begun counts, as it does on a clock.
    let minutes = rest.div_ceil(MINUTE);
    let parts = [count(minutes / 1440, "day"), count(minutes / 60 % 24, "hour"), count(if minutes >= 1440 { 0 } else { minutes % 60 }, "minute")];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    if parts.is_empty() { "now".into() } else { format!("in {}", parts.join(" and ")) }
}

/// What a timer still has: `4:59`, or `1:04:59`.
pub fn rest(rest: u64) -> String {
    kit::length(rest.div_ceil(SECOND))
}

/// What a stopwatch shows: `02:31.07`
pub fn run(time: u64) -> String {
    let (hours, minutes, seconds, parts) = (time / HOUR, time / MINUTE % 60, time / SECOND % 60, time % SECOND / 10);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}.{parts:02}") } else { format!("{minutes:02}:{seconds:02}.{parts:02}") }
}

/// `5 minutes`, `1 hour 30 minutes`
pub fn length(length: u64) -> String {
    let count = |count: u64, name: &str| (count > 0).then(|| format!("{count} {name}{}", if count == 1 { "" } else { "s" }));
    [count(length / HOUR, "hour"), count(length / MINUTE % 60, "minute"), count(length / SECOND % 60, "second")].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// `8 hours ahead`, `30 minutes behind`
pub fn ahead(minutes: i32) -> String {
    match minutes {
        0 => "Same time as here".into(),
        _ => format!("{} {}", length(minutes.unsigned_abs() as u64 * MINUTE), if minutes > 0 { "ahead" } else { "behind" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_like_on_a_clock() {
        assert_eq!((rest(299_001), rest(0), rest(HOUR + 5 * SECOND)), ("5:00".into(), "0:00".into(), "1:00:05".into()));
        assert_eq!((run(151_079), run(HOUR)), ("02:31.07".into(), "1:00:00.00".into()));
        assert_eq!((until(HOUR + 1), until(1), until(25 * HOUR)), ("in 1 hour and 1 minute".into(), "in 1 minute".into(), "in 1 day and 1 hour".into()));
        assert_eq!((ahead(330), ahead(-60)), ("5 hours 30 minutes ahead".into(), "1 hour behind".into()));
    }

    #[test]
    fn days_have_names() {
        let now = clock::now();
        let alarm = |days| Alarm { minute: 0, days, is_on: true, name: String::new(), tune: 0, snooze: 0, since: now, again: None };
        assert_eq!((days(&alarm(WEEKDAYS), now), days(&alarm(0b101), now)), ("Weekdays".into(), "Mon, Wed".into()));
        assert!(["Today", "Tomorrow"].contains(&days(&alarm(0), now).as_str()));
    }
}
