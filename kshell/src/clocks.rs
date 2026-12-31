//! The time in other places, under the calendar. Windows keeps them in the same way.

use kit::registry::{number, text, USER};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::*;

const CLOCKS: &str = r"Control Panel\TimeDate\AdditionalClocks";

pub struct Clock {
    pub name: String,
    /// Such as `19:30`, and `Tomorrow` if it is another day there.
    pub time: String,
    pub day: &'static str,
}

pub fn read() -> Vec<Clock> {
    ["1", "2"].iter().filter_map(|which| {
        let key = format!(r"{CLOCKS}\{which}");
        (number(USER, &key, "Enable") == Some(1)).then_some(())?;
        let zone = text(USER, &key, "TzRegKeyName")?;
        let (hour, minute, day) = in_zone(&zone)?;
        let name = text(USER, &key, "DisplayName").unwrap_or(zone);
        Some(Clock { name, time: format!("{hour:02}:{minute:02}"), day })
    }).collect()
}

fn in_zone(name: &str) -> Option<(u16, u16, &'static str)> {
    let zone = (0..).map_while(|i| {
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        (unsafe { EnumDynamicTimeZoneInformation(i, &mut zone) } == 0).then_some(zone)
    }).find(|zone| String::from_utf16_lossy(zone.TimeZoneKeyName.split(|unit| *unit == 0).next().unwrap_or_default()) == name)?;
    let (there, here) = unsafe {
        let mut there = Default::default();
        SystemTimeToTzSpecificLocalTimeEx(Some(&zone), &GetSystemTime(), &mut there).ok()?;
        (there, GetLocalTime())
    };
    let day = |time: &windows::Win32::Foundation::SYSTEMTIME| (time.wYear, time.wMonth, time.wDay);
    let other = match day(&there).cmp(&day(&here)) {
        std::cmp::Ordering::Less => "Yesterday",
        std::cmp::Ordering::Equal => "",
        std::cmp::Ordering::Greater => "Tomorrow",
    };
    Some((there.wHour, there.wMinute, other))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_places_have_other_times() {
        let minutes = |zone| in_zone(zone).map(|(hour, minute, _)| hour as i32 * 60 + minute as i32).unwrap();
        // The clock may move on between the two.
        let apart = (minutes("India Standard Time") - minutes("UTC")).rem_euclid(1440);
        assert!((329..=330).contains(&apart), "{apart}");
        assert!(in_zone("Nowhere").is_none());
    }
}
