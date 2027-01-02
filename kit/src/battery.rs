//! How full the battery of the PC is.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    /// Of a hundred.
    pub full: u32,
    pub is_plugged_in: bool,
}

impl Battery {
    /// From here on it is told, and drawn in red.
    pub const LOW: u32 = 20;

    pub fn is_low(&self) -> bool {
        !self.is_plugged_in && self.full <= Self::LOW
    }

    pub fn sign(&self) -> &'static str {
        const SIGNS: [&str; 11] = ["\u{E850}", "\u{E851}", "\u{E852}", "\u{E853}", "\u{E854}", "\u{E855}", "\u{E856}", "\u{E857}", "\u{E858}", "\u{E859}", "\u{E83F}"];
        const PLUGGED_IN: [&str; 11] = ["\u{E85A}", "\u{E85B}", "\u{E85C}", "\u{E85D}", "\u{E85E}", "\u{E85F}", "\u{E860}", "\u{E861}", "\u{E862}", "\u{E83E}", "\u{EA93}"];
        let signs = if self.is_plugged_in { PLUGGED_IN } else { SIGNS };
        signs[(self.full as usize + 5).min(100) / 10]
    }
}

/// None if this PC has no battery.
#[cfg(windows)]
pub fn read() -> Option<Battery> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    const NONE: u8 = 128;
    const UNKNOWN: u8 = 255;
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    let is_there = status.BatteryFlag & NONE == 0 && status.BatteryLifePercent != UNKNOWN;
    is_there.then(|| Battery { full: status.BatteryLifePercent.min(100) as u32, is_plugged_in: status.ACLineStatus == 1 })
}

/// None if this PC has no battery.
#[cfg(not(windows))]
pub fn read() -> Option<Battery> {
    read_in(std::path::Path::new("/sys/class/power_supply"))
}

/// Some laptops have two, which may be of different sizes. Mice and headphones are here as well.
#[cfg(not(windows))]
fn read_in(folder: &std::path::Path) -> Option<Battery> {
    let (mut full, mut size, mut is_plugged_in) = (0.0, 0.0, true);
    for one in std::fs::read_dir(folder).ok()?.flatten() {
        let text = |name: &str| std::fs::read_to_string(one.path().join(name)).map(|text| text.trim().to_string()).unwrap_or_default();
        let number = |name: &str| text(name).parse::<f64>().ok();
        if text("type") != "Battery" || text("scope") == "Device" || text("present") == "0" {
            continue;
        }
        let Some(share) = number("capacity") else { continue };
        let own = number("energy_full").or_else(|| number("charge_full")).filter(|own| *own > 0.0).unwrap_or(1.0);
        full += share * own;
        size += own;
        is_plugged_in &= text("status") != "Discharging";
    }
    (size > 0.0).then(|| Battery { full: (full / size).round().clamp(0.0, 100.0) as u32, is_plugged_in })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_shows_the_nearest_tenth() {
        let sign = |full, is_plugged_in| Battery { full, is_plugged_in }.sign();
        assert_eq!([0, 4, 5, 94, 95, 100].map(|full| sign(full, false)), ["\u{E850}", "\u{E850}", "\u{E851}", "\u{E859}", "\u{E83F}", "\u{E83F}"]);
        assert_eq!([84, 90, 100].map(|full| sign(full, true)), ["\u{E862}", "\u{E83E}", "\u{EA93}"]);
    }

    #[cfg(not(windows))]
    #[test]
    fn two_batteries_count_by_their_size() {
        let folder = std::env::temp_dir().join(format!("kit battery {}", std::process::id()));
        let put = |name: &str, about: &[(&str, &str)]| {
            std::fs::create_dir_all(folder.join(name)).unwrap();
            about.iter().for_each(|(what, value)| std::fs::write(folder.join(name).join(what), format!("{value}\n")).unwrap());
        };
        std::fs::create_dir_all(&folder).unwrap();
        put("AC", &[("type", "Mains"), ("online", "0")]);
        put("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("capacity", "5"), ("status", "Discharging")]);
        assert_eq!(read_in(&folder), None);
        put("BAT0", &[("type", "Battery"), ("present", "1"), ("capacity", "100"), ("energy_full", "10000000"), ("status", "Full")]);
        assert_eq!(read_in(&folder), Some(Battery { full: 100, is_plugged_in: true }));
        put("BAT1", &[("type", "Battery"), ("present", "1"), ("capacity", "20"), ("energy_full", "30000000"), ("status", "Discharging")]);
        assert_eq!(read_in(&folder), Some(Battery { full: 40, is_plugged_in: false }));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
