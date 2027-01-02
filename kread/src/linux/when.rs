//! What clocks here show, and days as they are written here.

use crate::when::{date, days, weekday, DAY};

/// What clocks here show at a moment that is counted in the time of the world.
pub fn here(world: i64) -> i64 {
    let Ok(at) = u64::try_from(world * 1000) else { return world };
    let time = kit::hours::local(at);
    days(time.wYear as i64, time.wMonth as i64, time.wDay as i64) * DAY + time.wHour as i64 * 3600 + time.wMinute as i64 * 60 + time.wSecond as i64
}

pub fn day_words(moment: i64) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let count = moment.div_euclid(DAY);
    let (year, month, day) = date(count);
    format!("{}, {day} {} {year}", DAYS[weekday(count) as usize], MONTHS[month as usize - 1])
}

pub fn time_words(moment: i64) -> String {
    let minute = moment.rem_euclid(DAY) / 60;
    let has_half_days = kit::settings::Settings::load().text("clock") == "12";
    kit::clock::time((minute / 60) as u16, (minute % 60) as u16, has_half_days)
}

/// The moment when clocks here show that.
#[cfg(test)]
pub fn world(here: i64) -> i64 {
    let (year, month, day) = date(here.div_euclid(DAY));
    let second = here.rem_euclid(DAY);
    let time = windows::Win32::Foundation::SYSTEMTIME { wYear: year as u16, wMonth: month as u16, wDay: day as u16, wHour: (second / 3600) as u16, wMinute: (second / 60 % 60) as u16, wSecond: (second % 60) as u16, ..Default::default() };
    kit::hours::at(&time).unwrap() as i64 / 1000
}
