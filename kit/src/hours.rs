//! What clocks show at a moment, here and elsewhere. Moments are milliseconds since 1970.

use std::collections::HashMap;
use std::sync::OnceLock;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Time::*;

/// From 1601, where Windows starts to count, to 1970.
const EPOCH: u64 = 11_644_473_600_000;

pub fn now() -> u64 {
    moment(unsafe { GetSystemTimeAsFileTime() })
}

fn moment(time: FILETIME) -> u64 {
    (((time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64) / 10_000).saturating_sub(EPOCH)
}

fn plain(at: u64) -> Option<SYSTEMTIME> {
    let ticks = (at + EPOCH) * 10_000;
    let time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    unsafe { FileTimeToSystemTime(&time, &mut utc) }.ok()?;
    Some(utc)
}

/// What clocks here show at that moment.
pub fn local(at: u64) -> SYSTEMTIME {
    let mut here = SYSTEMTIME::default();
    if let Some(utc) = plain(at) {
        let _ = unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut here) };
    }
    here
}

/// When clocks here show that.
pub fn at(here: &SYSTEMTIME) -> Option<u64> {
    let (mut utc, mut time) = Default::default();
    unsafe { TzSpecificLocalTimeToSystemTime(None, here, &mut utc).and_then(|_| SystemTimeToFileTime(&utc, &mut time)) }.ok()?;
    Some(moment(time))
}

/// Every zone that Windows knows, by its name. Reading them goes through a hundred keys of the registry.
fn zones() -> &'static HashMap<String, DYNAMIC_TIME_ZONE_INFORMATION> {
    static ZONES: OnceLock<HashMap<String, DYNAMIC_TIME_ZONE_INFORMATION>> = OnceLock::new();
    ZONES.get_or_init(|| {
        let all = (0..).map_while(|i| {
            let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
            (unsafe { EnumDynamicTimeZoneInformation(i, &mut zone) } == 0).then_some(zone)
        });
        all.map(|zone| (String::from_utf16_lossy(zone.TimeZoneKeyName.split(|unit| *unit == 0).next().unwrap_or_default()), zone)).collect()
    })
}

/// What clocks show at that moment in one of Windows' zones.
pub fn in_zone(name: &str, at: u64) -> Option<SYSTEMTIME> {
    let (zone, mut there) = (zones().get(name)?, SYSTEMTIME::default());
    unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(zone), &plain(at)?, &mut there) }.ok()?;
    Some(there)
}
