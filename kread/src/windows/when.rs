//! What clocks here show, and days as they are written here.

use crate::when::{date, days, DAY};
use windows::core::PCWSTR;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_LONGDATE, TIME_NOSECONDS};
use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;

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

/// The moment when clocks here show that.
#[cfg(test)]
pub fn world(here: i64) -> i64 {
    let mut back = SYSTEMTIME::default();
    unsafe { windows::Win32::System::Time::TzSpecificLocalTimeToSystemTime(None, &system(here), &mut back) }.unwrap();
    moment(&back)
}
