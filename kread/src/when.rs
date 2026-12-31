//! Days and times: how files write them, and how people read them.

use windows::core::PCWSTR;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_LONGDATE, TIME_NOSECONDS};
use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;

pub const DAY: i64 = 24 * 60 * 60;
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// How many days there are between a day and the first of 1970.
pub fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// Year, month and day of what `days` counts.
pub fn date(days: i64) -> (i64, i64, i64) {
    let left = days + 719_468;
    let era = left.div_euclid(146_097);
    let of_era = left.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let part = (5 * of_year + 2) / 153;
    let month = if part < 10 { part + 3 } else { part - 9 };
    (year + era * 400 + (month <= 2) as i64, month, of_year - (153 * part + 2) / 5 + 1)
}

/// 0 is Monday.
pub fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7)
}

fn system(moment: i64) -> SYSTEMTIME {
    let (year, month, day) = date(moment.div_euclid(DAY));
    let second = moment.rem_euclid(DAY);
    SYSTEMTIME { wYear: year.clamp(1601, 9999) as u16, wMonth: month as u16, wDay: day as u16, wHour: (second / 3600) as u16, wMinute: (second / 60 % 60) as u16, wSecond: (second % 60) as u16, ..SYSTEMTIME::default() }
}

fn moment(time: &SYSTEMTIME) -> i64 {
    days(time.wYear as i64, time.wMonth as i64, time.wDay as i64) * DAY + time.wHour as i64 * 3600 + time.wMinute as i64 * 60 + time.wSecond as i64
}

/// What clocks here show at a moment that is counted in the time of the world.
pub fn here(world: i64) -> i64 {
    let mut time = SYSTEMTIME::default();
    let is_known = unsafe { SystemTimeToTzSpecificLocalTime(None, &system(world), &mut time) }.is_ok();
    if is_known { moment(&time) } else { world }
}

/// A day as it is written where the user lives.
pub fn day_words(moment: i64) -> String {
    let mut units = [0u16; 100];
    let length = unsafe { GetDateFormatEx(PCWSTR::null(), DATE_LONGDATE, Some(&system(moment)), PCWSTR::null(), Some(&mut units), PCWSTR::null()) };
    String::from_utf16_lossy(&units[..(length as usize).saturating_sub(1)])
}

pub fn time_words(moment: i64) -> String {
    let mut units = [0u16; 60];
    let length = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&system(moment)), PCWSTR::null(), Some(&mut units)) };
    String::from_utf16_lossy(&units[..(length as usize).saturating_sub(1)])
}

pub fn words(moment: i64) -> String {
    format!("{}, {}", day_words(moment), time_words(moment))
}

/// `Tue, 03 Dec 2024 10:11:12 +0100 (CET)` in the time of the world.
pub fn from_mail(text: &str) -> Option<i64> {
    let text = text.split_once(',').map_or(text, |(_, rest)| rest);
    let mut parts = text.split_whitespace();
    let day: i64 = parts.next()?.parse().ok()?;
    let month = parts.next()?.to_lowercase();
    let month = MONTHS.iter().position(|known| month.starts_with(known))? as i64 + 1;
    let year: i64 = parts.next()?.parse().ok()?;
    let year = if year < 50 { year + 2000 } else if year < 1000 { year + 1900 } else { year };
    let mut clock = parts.next()?.split(':').map(|part| part.parse::<i64>().ok());
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next().flatten().unwrap_or(0));
    let zone = parts.next().unwrap_or("+0000");
    let ahead = match zone.parse::<i64>() {
        Ok(number) => (number.abs() / 100 * 3600 + number.abs() % 100 * 60) * number.signum(),
        Err(_) => [("EST", -5), ("EDT", -4), ("CST", -6), ("CDT", -5), ("MST", -7), ("MDT", -6), ("PST", -8), ("PDT", -7)].iter().find(|(name, _)| *name == zone).map_or(0, |(_, hours)| hours * 3600),
    };
    (1..=31).contains(&day).then(|| days(year, month, day) * DAY + hour * 3600 + minute * 60 + second - ahead)
}

/// What Windows counts in tenths of millionths since 1601.
pub fn from_windows(ticks: u64) -> i64 {
    (ticks / 10_000_000) as i64 - 11_644_473_600
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Time::TzSpecificLocalTimeToSystemTime;

    #[test]
    fn days_are_counted_both_ways() {
        assert_eq!([days(1970, 1, 1), days(2024, 2, 29), days(1969, 12, 31), days(2000, 3, 1)], [0, 19782, -1, 11017]);
        assert!((-200_000..200_000).step_by(37).all(|at| { let (year, month, day) = date(at); days(year, month, day) == at }));
        assert_eq!([weekday(0), weekday(days(2026, 12, 31))], [3, 3]);
    }

    #[test]
    fn mails_say_when_they_were_sent() {
        let noon = days(2024, 12, 3) * DAY + 12 * 3600;
        assert_eq!(from_mail("Tue, 3 Dec 2024 13:00:00 +0100 (CET)"), Some(noon));
        assert_eq!(from_mail("3 December 24 07:00 EST"), Some(noon));
        assert_eq!(from_mail("Tue, 03 Dec 2024 12:00:00 GMT"), Some(noon));
        assert_eq!((from_mail("yesterday"), from_mail("")), (None, None));
        assert_eq!(from_windows(133_777_008_000_000_000), noon);
    }

    #[test]
    fn times_go_there_and_back() {
        let noon = days(2026, 7, 1) * DAY + 12 * 3600;
        let mut back = SYSTEMTIME::default();
        unsafe { TzSpecificLocalTimeToSystemTime(None, &system(here(noon)), &mut back) }.unwrap();
        assert_eq!(moment(&back), noon);
        assert!(day_words(noon).contains("2026") && time_words(noon).contains("12"));
    }
}
