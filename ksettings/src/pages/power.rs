//! The power plan, the battery, and when the screen and the PC go to sleep.

use crate::admin;
use crate::rows::{nearest, Group, Row};
use windows::core::GUID;
use windows::Win32::Foundation::{LocalFree, ERROR_SUCCESS, HLOCAL, WIN32_ERROR};
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemServices::*;

const MINUTES: [u32; 12] = [0, 1, 2, 5, 10, 15, 20, 30, 45, 60, 120, 300];
/// In the order Windows counts them.
const ACTIONS: [&str; 4] = ["Does nothing", "Goes to sleep", "Saves to the drive and turns off", "Shuts down"];

pub fn read() -> Vec<Group> {
    let Some(active) = active() else { return Vec::new() };
    let plans = plans();
    let names = plans.iter().map(name).collect();
    let chosen = plans.iter().position(|plan| *plan == active);
    let mut rows = Vec::new();
    if let Some(chosen) = chosen {
        rows.push(Row::pick("\u{E945}", "Power plan", names, chosen, move |i| {
            let _ = unsafe { PowerSetActiveScheme(None, Some(&plans[i])) };
        }));
    }
    rows.push(Row::inside("\u{E9E9}", "Everything in this plan", super::Page::Plan).note("Processor, USB, drives and more"));
    let battery = battery();
    rows.extend(battery.map(|full| Row::meter("\u{E83F}", "Battery", full, crate::rows::percent(full))));
    let waits = |on_battery: bool| {
        let screen = wait("\u{E7F4}", "Turn off the screen", active, on_battery, GUID_VIDEO_SUBGROUP, GUID_VIDEO_POWERDOWN_TIMEOUT);
        screen.into_iter().chain(wait("\u{E708}", "Go to sleep", active, on_battery, GUID_SLEEP_SUBGROUP, GUID_STANDBY_TIMEOUT)).collect::<Vec<Row>>()
    };
    let mut groups = vec![Group::new("", rows)];
    if battery.is_some() {
        groups.push(Group::new("When you are away, on battery", waits(true)));
        groups.push(Group::new("When you are away, plugged in", waits(false)));
    } else {
        groups.push(Group::new("When you are away", waits(false)));
    }
    let press = |glyph, title: &str, setting| {
        let now = value(GUID_SYSTEM_BUTTON_SUBGROUP, setting)?;
        Some(Row::pick(glyph, title, ACTIONS.map(String::from).to_vec(), (now as usize).min(3), move |i| set_value(GUID_SYSTEM_BUTTON_SUBGROUP, setting, i as u32)))
    };
    let mut buttons: Vec<Row> = press("\u{E7E8}", "The power button", GUID_POWERBUTTON_ACTION).into_iter().collect();
    if battery.is_some() {
        buttons.extend(press("\u{E7F8}", "Closing the lid", GUID_LIDCLOSE_ACTION));
    }
    buttons.push(Row::switch("\u{E945}", "Start faster after shutting down", admin::number("fast startup") == Some(1), |on| {
        admin::set_number("fast startup", on as u32);
    }).note("Keeps part of Windows on the drive. Off is the cleaner start"));
    groups.push(Group::new("Off and on", buttons));
    groups
}

/// The plan, and the battery if there is one.
pub fn at_hand() -> Vec<Row> {
    let Some(first) = read().into_iter().next() else { return Vec::new() };
    first.rows.into_iter().filter(|row| ["Power plan", "Battery"].contains(&row.title.as_str())).collect()
}

/// How full the battery is, or None if there is none.
pub fn battery() -> Option<f32> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    let is_there = status.BatteryFlag & 128 == 0 && status.BatteryFlag != 255;
    is_there.then(|| status.BatteryLifePercent.min(100) as f32 / 100.0)
}

/// A setting of the plan in use, on mains power.
pub fn value(group: GUID, setting: GUID) -> Option<u32> {
    let (plan, mut value) = (active()?, 0);
    let read = unsafe { PowerReadACValueIndex(None, Some(&plan), Some(&group), Some(&setting), &mut value) };
    (read == ERROR_SUCCESS).then_some(value)
}

/// What the setting is where nobody has changed it.
pub fn usual(group: GUID, setting: GUID) -> Option<u32> {
    let plan = active().filter(|plan| [GUID_MAX_POWER_SAVINGS, GUID_MIN_POWER_SAVINGS].contains(plan)).unwrap_or(GUID_TYPICAL_POWER_SAVINGS);
    let mut value = 0;
    let read = unsafe { PowerReadACDefaultIndex(None, &plan, Some(&group), &setting, &mut value) };
    (WIN32_ERROR(read) == ERROR_SUCCESS).then_some(value)
}

/// Sets it for mains power and battery alike.
pub fn set_value(group: GUID, setting: GUID, value: u32) {
    let Some(plan) = active() else { return };
    unsafe {
        let _ = PowerWriteACValueIndex(None, &plan, Some(&group), Some(&setting), value);
        let _ = PowerWriteDCValueIndex(None, &plan, Some(&group), Some(&setting), value);
        let _ = PowerSetActiveScheme(None, Some(&plan));
    }
}

fn wait(glyph: &'static str, title: &str, plan: GUID, on_battery: bool, group: GUID, setting: GUID) -> Option<Row> {
    let mut seconds = 0;
    let read = unsafe {
        if on_battery {
            WIN32_ERROR(PowerReadDCValueIndex(None, Some(&plan), Some(&group), Some(&setting), &mut seconds))
        } else {
            PowerReadACValueIndex(None, Some(&plan), Some(&group), Some(&setting), &mut seconds)
        }
    };
    let mut choices = MINUTES.to_vec();
    if !choices.contains(&(seconds / 60)) {
        choices.push(seconds / 60);
        choices.sort_unstable();
    }
    let options = choices.iter().map(|minutes| words(*minutes)).collect();
    let chosen = nearest(&choices, seconds / 60);
    (read == ERROR_SUCCESS).then(|| Row::pick(glyph, title, options, chosen, move |i| unsafe {
        if on_battery {
            let _ = PowerWriteDCValueIndex(None, &plan, Some(&group), Some(&setting), choices[i] * 60);
        } else {
            let _ = PowerWriteACValueIndex(None, &plan, Some(&group), Some(&setting), choices[i] * 60);
        }
        // A change only counts once its plan is chosen again.
        let _ = PowerSetActiveScheme(None, Some(&plan));
    }))
}

fn words(minutes: u32) -> String {
    match minutes {
        0 => "Never".into(),
        1 => "After 1 minute".into(),
        60 => "After 1 hour".into(),
        minutes if minutes % 60 == 0 => format!("After {} hours", minutes / 60),
        minutes => format!("After {minutes} minutes"),
    }
}

pub fn active() -> Option<GUID> {
    unsafe {
        let mut plan = std::ptr::null_mut();
        if PowerGetActiveScheme(None, &mut plan) != ERROR_SUCCESS {
            return None;
        }
        let active = *plan;
        LocalFree(Some(HLOCAL(plan as *mut _)));
        Some(active)
    }
}

fn plans() -> Vec<GUID> {
    let plan = |i| {
        let (mut plan, mut size) = (GUID::default(), size_of::<GUID>() as u32);
        let into = Some(&mut plan as *mut GUID as *mut u8);
        (unsafe { PowerEnumerate(None, None, None, ACCESS_SCHEME, i, into, &mut size) } == ERROR_SUCCESS).then_some(plan)
    };
    (0..).map_while(plan).collect()
}

fn name(plan: &GUID) -> String {
    let mut units = [0u16; 128];
    let mut size = size_of_val(&units) as u32;
    let _ = unsafe { PowerReadFriendlyName(None, Some(plan), None, None, Some(units.as_mut_ptr() as *mut u8), &mut size) };
    String::from_utf16_lossy(&units[..(size as usize / 2).min(units.len())]).trim_end_matches('\0').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_read_well() {
        assert_eq!([0, 1, 20, 60, 120].map(words), ["Never", "After 1 minute", "After 20 minutes", "After 1 hour", "After 2 hours"]);
    }
}
