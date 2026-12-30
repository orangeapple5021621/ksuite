//! Game controllers: what their sticks and buttons say right now, and whether they can shake.

use crate::rows::{percent, Group, Row};
use kit::registry::{text, MACHINE, USER};
use windows::Win32::Media::Multimedia::*;
use windows::Win32::UI::Input::XboxController::*;
use windows::Win32::UI::Input::*;

const NAMES: &str = r"System\CurrentControlSet\Control\MediaProperties\PrivateProperties\Joystick\OEM";
const EVERYTHING: u32 = 0xFF;
const NOWHERE: u32 = 0xFFFF;
const BUTTONS: [(XINPUT_GAMEPAD_BUTTON_FLAGS, &str); 14] = [
    (XINPUT_GAMEPAD_A, "A"),
    (XINPUT_GAMEPAD_B, "B"),
    (XINPUT_GAMEPAD_X, "X"),
    (XINPUT_GAMEPAD_Y, "Y"),
    (XINPUT_GAMEPAD_LEFT_SHOULDER, "LB"),
    (XINPUT_GAMEPAD_RIGHT_SHOULDER, "RB"),
    (XINPUT_GAMEPAD_BACK, "View"),
    (XINPUT_GAMEPAD_START, "Menu"),
    (XINPUT_GAMEPAD_LEFT_THUMB, "Left stick"),
    (XINPUT_GAMEPAD_RIGHT_THUMB, "Right stick"),
    (XINPUT_GAMEPAD_DPAD_UP, "Up"),
    (XINPUT_GAMEPAD_DPAD_DOWN, "Down"),
    (XINPUT_GAMEPAD_DPAD_LEFT, "Left"),
    (XINPUT_GAMEPAD_DPAD_RIGHT, "Right"),
];

/// Read many times a second while the page is open.
pub fn read() -> Vec<Group> {
    let mut groups: Vec<Group> = (0..4).filter_map(pad).collect();
    let pads = known_pads();
    groups.extend((0..unsafe { joyGetNumDevs() }.min(16)).filter_map(|i| other(i, &pads)));
    if groups.is_empty() {
        groups.push(Group::new("", vec![Row::value("\u{E7FC}", "No controller is connected", "").note("It shows up here as soon as there is one")]));
    }
    groups
}

/// The kind that works like the one of an Xbox, which most do.
fn pad(i: u32) -> Option<Group> {
    let mut state = XINPUT_STATE::default();
    if unsafe { XInputGetState(i, &mut state) } != 0 {
        return None;
    }
    let now = state.Gamepad;
    let pressed: Vec<&str> = BUTTONS.iter().filter(|(button, _)| now.wButtons.0 & button.0 != 0).map(|(_, name)| *name).collect();
    let mut rows = vec![
        Row::value("\u{E7FC}", "Pressed", if pressed.is_empty() { "Nothing".into() } else { pressed.join(", ") }),
        axis("Left stick, sideways", half(now.sThumbLX)),
        axis("Left stick, up and down", half(now.sThumbLY)),
        axis("Right stick, sideways", half(now.sThumbRX)),
        axis("Right stick, up and down", half(now.sThumbRY)),
        axis("Left trigger", now.bLeftTrigger as f32 / 255.0),
        axis("Right trigger", now.bRightTrigger as f32 / 255.0),
    ];
    if let Some(battery) = battery(i) {
        rows.push(Row::value("\u{E83F}", "Battery", battery));
    }
    rows.push(Row::button("\u{E877}", "Does it shake?", "Try", move || {
        let shake = |left, right| unsafe { XInputSetState(i, &XINPUT_VIBRATION { wLeftMotorSpeed: left, wRightMotorSpeed: right }) };
        shake(40_000, 0);
        std::thread::sleep(std::time::Duration::from_millis(350));
        shake(0, 40_000);
        std::thread::sleep(std::time::Duration::from_millis(350));
        shake(0, 0);
    }).note("First the left side, then the right"));
    Some(Group::new(&format!("Controller {}", i + 1), rows))
}

fn axis(name: &str, at: f32) -> Row {
    Row::meter("", name, at, percent(at))
}

fn half(value: i16) -> f32 {
    (value as f32 + 32768.0) / 65535.0
}

fn battery(i: u32) -> Option<&'static str> {
    let mut about = XINPUT_BATTERY_INFORMATION::default();
    let read = unsafe { XInputGetBatteryInformation(i, BATTERY_DEVTYPE_GAMEPAD, &mut about) } == 0;
    (read && (about.BatteryType == BATTERY_TYPE_ALKALINE || about.BatteryType == BATTERY_TYPE_NIMH)).then_some(match about.BatteryLevel {
        BATTERY_LEVEL_EMPTY => "Nearly empty",
        BATTERY_LEVEL_LOW => "Low",
        BATTERY_LEVEL_MEDIUM => "Half full",
        _ => "Full",
    })
}

/// Wheels, flight sticks and older controllers.
fn other(i: u32, pads: &[(u16, u16)]) -> Option<Group> {
    let mut now = JOYINFOEX { dwSize: size_of::<JOYINFOEX>() as u32, dwFlags: EVERYTHING, ..Default::default() };
    let mut can = JOYCAPSW::default();
    let is_there = unsafe { joyGetPosEx(i, &mut now) == 0 && joyGetDevCapsW(i as usize, &mut can, size_of::<JOYCAPSW>() as u32) == 0 };
    let (maker, product, buttons) = (can.wMid, can.wPid, can.wNumButtons);
    if !is_there || pads.contains(&(maker, product)) {
        return None;
    }
    let key = format!(r"{NAMES}\VID_{maker:04X}&PID_{product:04X}");
    let name = text(USER, &key, "OEMName").or_else(|| text(MACHINE, &key, "OEMName")).unwrap_or("Controller".into());
    let pressed: Vec<String> = (0..32).filter(|button| now.dwButtons >> button & 1 == 1).map(|button| (button + 1).to_string()).collect();
    let mut rows = vec![Row::value("\u{E7FC}", "Pressed", if pressed.is_empty() { "Nothing".into() } else { pressed.join(", ") }).note(format!("It has {buttons} buttons"))];
    let axes = [("Sideways", now.dwXpos, can.wXmax), ("Up and down", now.dwYpos, can.wYmax), ("Third", now.dwZpos, can.wZmax), ("Fourth", now.dwRpos, can.wRmax), ("Fifth", now.dwUpos, can.wUmax), ("Sixth", now.dwVpos, can.wVmax)];
    rows.extend(axes.into_iter().take(can.wNumAxes as usize).map(|(name, at, most)| axis(name, at as f32 / most.max(1) as f32)));
    if can.wCaps & JOYCAPS_HASPOV != 0 {
        rows.push(Row::value("", "Little cross", direction(now.dwPOV)));
    }
    Some(Group::new(&name, rows))
}

/// Windows counts hundredths of a degree, clockwise from the top.
fn direction(at: u32) -> &'static str {
    const WAYS: [&str; 8] = ["Up", "Up and right", "Right", "Down and right", "Down", "Down and left", "Left", "Up and left"];
    if at == NOWHERE { "Not pressed" } else { WAYS[((at + 2250) / 4500 % 8) as usize] }
}

/// Makers and products of those that were shown already.
fn known_pads() -> Vec<(u16, u16)> {
    let size = size_of::<RAWINPUTDEVICELIST>() as u32;
    unsafe {
        let mut count = 0;
        GetRawInputDeviceList(None, &mut count, size);
        let mut all = vec![RAWINPUTDEVICELIST::default(); count as usize];
        let found = GetRawInputDeviceList(Some(all.as_mut_ptr()), &mut count, size);
        all.truncate(if found == u32::MAX { 0 } else { found as usize });
        all.iter().filter_map(|device| {
            let (mut name, mut length) = ([0u16; 512], 512);
            let read = GetRawInputDeviceInfoW(Some(device.hDevice), RIDI_DEVICENAME, Some(name.as_mut_ptr().cast()), &mut length);
            (read != u32::MAX).then(|| pad_in(&String::from_utf16_lossy(&name[..read as usize]).to_uppercase()))?
        }).collect()
    }
}

/// `IG_` in the address of a device says that it is one of those.
fn pad_in(address: &str) -> Option<(u16, u16)> {
    let number = |name: &str| u16::from_str_radix(address.split(name).nth(1)?.get(..4)?, 16).ok();
    address.contains("IG_").then(|| Some((number("VID_")?, number("PID_")?)))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controllers_are_told_apart() {
        assert_eq!(pad_in(r"\\?\HID#VID_045E&PID_02FF&IG_00#8&1"), Some((0x045E, 0x02FF)));
        assert_eq!((pad_in(r"\\?\HID#VID_046D&PID_C24F#8&1"), pad_in("")), (None, None));
        assert_eq!([0, 4500, 9000, 31500, 35900, NOWHERE].map(direction), ["Up", "Up and right", "Right", "Up and left", "Up", "Not pressed"]);
        assert_eq!((half(i16::MIN), half(i16::MAX)), (0.0, 1.0));
    }
}
