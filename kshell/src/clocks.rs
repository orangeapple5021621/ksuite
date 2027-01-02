//! The time in other places, under the calendar: those of Windows' settings, and those of the clock.

use kit::clock::Clock as Kept;
use kit::places::{in_zone, zone_of};
#[cfg(windows)]
use kit::registry::{number, text, USER};

/// How many fit under the calendar.
const MOST: usize = 5;

pub struct Clock {
    pub name: String,
    /// Such as `19:30`, and `Tomorrow` if it is another day there.
    pub time: String,
    pub day: &'static str,
}

pub fn read(kept: &Kept, half_day: bool) -> Vec<Clock> {
    let own = kept.places.iter().filter_map(|city| Some((city.split(',').next()?.to_string(), zone_of(city)?.to_string())));
    set_elsewhere().chain(own).filter_map(|(name, zone)| {
        let there = in_zone(&zone)?;
        Some(Clock { name, time: kit::clock::time(there.hour, there.minute, half_day), day: there.day_name() })
    }).take(MOST).collect()
}

/// The clocks of Windows' settings, as name and zone.
#[cfg(windows)]
fn set_elsewhere() -> impl Iterator<Item = (String, String)> {
    const CLOCKS: &str = r"Control Panel\TimeDate\AdditionalClocks";
    ["1", "2"].iter().filter_map(|which| {
        let key = format!(r"{CLOCKS}\{which}");
        (number(USER, &key, "Enable") == Some(1)).then_some(())?;
        let zone = text(USER, &key, "TzRegKeyName")?;
        Some((text(USER, &key, "DisplayName").unwrap_or(zone.clone()), zone))
    })
}

#[cfg(not(windows))]
fn set_elsewhere() -> impl Iterator<Item = (String, String)> {
    std::iter::empty()
}
