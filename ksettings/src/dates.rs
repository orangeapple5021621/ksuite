//! Points in time, counted like Windows counts them: in steps of 100 ns since 1601.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};

pub const DAY: u64 = 864_000_000_000;

pub fn now() -> u64 {
    joined(unsafe { GetSystemTimeAsFileTime() })
}

fn joined(time: FILETIME) -> u64 {
    (time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64
}

/// Windows Update and Office count days since the end of 1899.
pub fn from_days(days: f64) -> u64 {
    ((days + 109_205.0).max(0.0) * DAY as f64) as u64
}

pub fn parts(time: u64) -> SYSTEMTIME {
    let mut parts = SYSTEMTIME::default();
    let time = FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 };
    let _ = unsafe { FileTimeToSystemTime(&time, &mut parts) };
    parts
}

/// The same as the clock here shows it.
pub fn here(time: u64) -> SYSTEMTIME {
    let (all, mut own) = (parts(time), SYSTEMTIME::default());
    let done = unsafe { SystemTimeToTzSpecificLocalTime(None, &all, &mut own) };
    if done.is_ok() { own } else { all }
}

/// Such as `2026-12-28T07:15:00Z`.
pub fn stamp(time: u64) -> String {
    let p = parts(time);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", p.wYear, p.wMonth, p.wDay, p.wHour, p.wMinute, p.wSecond)
}

/// A local time to be changed by hand, such as `2026-12-28 07:15`.
pub fn stamp_local(p: &SYSTEMTIME) -> String {
    format!("{:04}-{:02}-{:02} {:02}:{:02}", p.wYear, p.wMonth, p.wDay, p.wHour, p.wMinute)
}

/// Reads what `stamp` writes; the seconds may be missing.
pub fn read_stamp(text: &str) -> Option<u64> {
    let p = read_parts(text)?;
    let mut time = FILETIME::default();
    unsafe { SystemTimeToFileTime(&p, &mut time) }.ok()?;
    Some(joined(time))
}

pub fn read_parts(text: &str) -> Option<SYSTEMTIME> {
    let numbers: Vec<u16> = text.split(|c: char| !c.is_ascii_digit()).filter(|part| !part.is_empty()).map_while(|part| part.parse().ok()).collect();
    let [year, month, day, hour, minute, rest @ ..] = &numbers[..] else { return None };
    let fits = (1980..2100).contains(year) && (1..=12).contains(month) && (1..=31).contains(day) && *hour < 24 && *minute < 60;
    let second = rest.first().copied().unwrap_or(0);
    fits.then_some(SYSTEMTIME { wYear: *year, wMonth: *month, wDay: *day, wHour: *hour, wMinute: *minute, wSecond: second, ..Default::default() })
}

/// Windows' directory writes times as `20261229045500.000000-000`.
pub fn from_wmi(text: &str) -> Option<u64> {
    let part = |from: usize, to: usize| text.get(from..to);
    read_stamp(&[part(0, 4)?, part(4, 6)?, part(6, 8)?, part(8, 10)?, part(10, 12)?, part(12, 14)?].join("-"))
}

/// The date and the time of day, as the clock here shows them.
pub fn moment(time: u64) -> String {
    let parts = here(time);
    format!("{} {:02}:{:02}", date(&parts, None), parts.wHour, parts.wMinute)
}

/// The date in the way the user writes dates, or as `pattern` says.
pub fn date(day: &SYSTEMTIME, pattern: Option<&str>) -> String {
    let (mut units, pattern) = ([0u16; 128], pattern.map(windows::core::HSTRING::from));
    let shape = pattern.as_ref().map_or(PCWSTR::null(), |pattern| PCWSTR(pattern.as_ptr()));
    let flags = if pattern.is_some() { ENUM_DATE_FORMATS_FLAGS(0) } else { DATE_SHORTDATE };
    let length = unsafe { GetDateFormatEx(PCWSTR::null(), flags, Some(day), shape, Some(&mut units), PCWSTR::null()) };
    String::from_utf16_lossy(&units[..(length as usize).saturating_sub(1)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_can_be_read_again() {
        let time = read_stamp("2026-12-28T07:15:00Z").unwrap();
        assert_eq!(stamp(time), "2026-12-28T07:15:00Z");
        assert_eq!(stamp(time + 7 * DAY), "2027-01-04T07:15:00Z");
        assert_eq!(read_stamp("2026-12-28 07:15"), Some(time));
        assert!(["", "tomorrow", "2026-13-01 10:00", "2026-01-01 25:00"].iter().all(|text| read_stamp(text).is_none()));
        assert_eq!(stamp(from_days(46_022.5)), "2025-12-31T12:00:00Z");
    }
}
