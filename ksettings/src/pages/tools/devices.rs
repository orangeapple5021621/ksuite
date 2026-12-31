//! Every part of this PC and its driver, instead of the Device Manager.

use super::{ask, List};
use crate::admin::quietly;
use crate::dates;
use crate::picker;
use crate::rows::{Group, Row};
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::DEVPROPKEY;

/// Kinds that nobody looks for: inner parts of Windows and what other devices are made of.
const INNER: [&str; 8] = ["System", "SoftwareDevice", "SoftwareComponent", "Volume", "VolumeSnapshot", "Computer", "Extension", "PrintQueue"];
/// Without these the PC may not be usable any more, so switching them off is asked twice.
const RISKY: [&str; 9] = ["DiskDrive", "SCSIAdapter", "HDC", "Display", "Keyboard", "Mouse", "HIDClass", "USB", "Monitor"];
const SWITCHED_OFF: u32 = 22;

static LIST: List = List::new();

struct Device {
    id: String,
    name: String,
    /// Its kind, for Windows and in words.
    class: String,
    kind: String,
    problem: u32,
    maker: String,
    version: String,
    date: String,
}

pub fn read() -> Vec<Group> {
    let mut all = devices().unwrap_or_default();
    all.retain(|device| LIST.fits(&format!("{} {} {}", device.name, device.kind, device.maker)));
    all.sort_by_key(|device| (device.kind.to_lowercase(), device.name.to_lowercase()));
    let inner = |device: &Device| INNER.contains(&device.class.as_str());
    let trouble: Vec<Row> = all.iter().filter(|device| ![0, SWITCHED_OFF].contains(&device.problem)).flat_map(rows).collect();
    let mut groups = vec![Group::new("", vec![
        LIST.search("Name, kind or maker"),
        Row::button("\u{E72C}", "Look for new devices", "Look", || ask(&["look for devices"])),
        Row::button("\u{E8B7}", "Take drivers from a folder", "Choose", || {
            if let Some(folder) = picker::ask(picker::DRIVERS).and_then(|file| Some(std::path::Path::new(&file).parent()?.to_string_lossy().into_owned())) {
                ask(&["drivers from", &folder]);
            }
        }).note("Pick the .inf file that came with the device"),
    ])];
    groups.push(Group::new("Need attention", trouble));
    for part in [false, true] {
        for device in all.iter().filter(|device| inner(device) == part && [0, SWITCHED_OFF].contains(&device.problem)) {
            match groups.last_mut().filter(|group| group.title == device.kind) {
                Some(group) => group.rows.extend(rows(device)),
                None => groups.push(Group::new(device.kind.clone(), rows(device))),
            }
        }
    }
    groups
}

fn rows(device: &Device) -> Vec<Row> {
    let is_on = device.problem != SWITCHED_OFF;
    let note = match device.problem {
        0 => device.maker.clone(),
        SWITCHED_OFF => "Switched off".into(),
        problem => words(problem).into(),
    };
    LIST.entry(&device.id, glyph(&device.class), device.name.clone(), note, || {
        let act = |what: &'static str| {
            let id = device.id.clone();
            move || ask(&["device", &id, what])
        };
        let mut rows = Vec::new();
        if INNER.contains(&device.class.as_str()) {
            rows.push(Row::value("", "Windows needs it as it is", ""));
        } else if !is_on {
            rows.push(Row::button("", "Use it again", "Switch on", act("on")));
        } else {
            rows.push(if RISKY.contains(&device.class.as_str()) { Row::careful("", "Stop using it", "Switch off", act("off")) } else { Row::button("", "Stop using it", "Switch off", act("off")) });
            rows.push(Row::button("", "Start it afresh", "Restart", act("again")).note("Helps when it hangs"));
            rows.push(Row::careful("", "Forget it", "Remove", act("remove")).note("Windows finds and sets it up again when it is plugged in or looked for"));
        }
        rows.push(Row::value("", "Driver", device.version.clone()).note(device.date.clone()));
        rows.push(Row::inside("", "Look for a newer driver", crate::pages::Page::Updates).note("Drivers come with Windows Update"));
        rows
    })
}

fn words(problem: u32) -> &'static str {
    match problem {
        1 | 28 => "It has no driver",
        10 | 31 | 37 | 39 => "Its driver does not start",
        12 => "Another device is in its way",
        14 | 21 | 38 => "It needs a restart of the PC",
        18 | 19 | 40 => "Its driver has to be installed again",
        24 | 45 => "It is not plugged in",
        43 => "It has reported a fault",
        48 | 52 => "Windows does not trust its driver",
        _ => "Something is wrong with it",
    }
}

fn glyph(class: &str) -> &'static str {
    match class {
        "Display" => "\u{E950}",
        "Monitor" => "\u{E7F4}",
        "AudioEndpoint" | "MEDIA" => "\u{E767}",
        "Bluetooth" => "\u{E702}",
        "Camera" | "Image" => "\u{E722}",
        "DiskDrive" | "CDROM" | "SCSIAdapter" | "HDC" => "\u{EDA2}",
        "Keyboard" => "\u{E765}",
        "Mouse" => "\u{E962}",
        "Net" => "\u{E839}",
        "Printer" | "PrintQueue" => "\u{E749}",
        "Processor" => "\u{E9D9}",
        "Battery" => "\u{E83F}",
        "USB" | "USBDevice" => "\u{E88E}",
        _ => "\u{E772}",
    }
}

/// The names of those that do not work, without those that somebody has turned off.
pub fn troubled() -> Vec<String> {
    let all = devices().unwrap_or_default();
    all.into_iter().filter(|device| ![0, SWITCHED_OFF].contains(&device.problem)).map(|device| device.name).collect()
}

/// Whether somebody has turned off a device whose address begins like this.
pub fn is_off(address: &str) -> bool {
    devices().is_ok_and(|all| all.iter().any(|device| device.problem == CM_PROB_DISABLED.0 && device.id.to_ascii_uppercase().starts_with(address)))
}

fn before_the_end(units: &[u16]) -> String {
    String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or_default())
}

/// 0 if there is none. Windows also has a property for this, but leaves it empty for some that are switched off.
fn problem_of(node: u32) -> u32 {
    let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS::default(), CM_PROB::default());
    let asked = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) };
    if asked == CR_SUCCESS && status.contains(DN_HAS_PROBLEM) { problem.0 } else { 0 }
}

fn devices() -> Result<Vec<Device>> {
    unsafe {
        let set = SetupDiGetClassDevsW(None, None, None, DIGCF_ALLCLASSES | DIGCF_PRESENT)?;
        let mut all = Vec::new();
        let mut entry = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        for i in 0.. {
            if SetupDiEnumDeviceInfo(set, i, &mut entry).is_err() {
                break;
            }
            let raw = |key: &DEVPROPKEY| -> Vec<u8> {
                let (mut kind, mut bytes, mut size) = (DEVPROPTYPE::default(), vec![0u8; 1024], 0);
                let read = SetupDiGetDevicePropertyW(set, &entry, key, &mut kind, Some(&mut bytes), Some(&mut size), 0);
                bytes.truncate(if read.is_ok() { size as usize } else { 0 });
                bytes
            };
            let words = |key: &DEVPROPKEY| {
                let units: Vec<u16> = raw(key).chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
                before_the_end(&units)
            };
            let time = raw(&DEVPKEY_Device_DriverDate).try_into().map_or(0, u64::from_le_bytes);
            let name = [&DEVPKEY_Device_FriendlyName, &DEVPKEY_Device_DeviceDesc].into_iter().map(words).find(|name| !name.is_empty());
            let class = words(&DEVPKEY_Device_Class);
            let mut kind = [0u16; 128];
            let kind = SetupDiGetClassDescriptionW(&entry.ClassGuid, &mut kind, None).map(|()| before_the_end(&kind)).ok().filter(|kind| !kind.is_empty());
            all.push(Device {
                id: words(&DEVPKEY_Device_InstanceId),
                name: name.unwrap_or_else(|| "Unknown device".into()),
                kind: kind.unwrap_or_else(|| if class.is_empty() { "Others".into() } else { class.clone() }),
                class,
                problem: problem_of(entry.DevInst),
                maker: words(&DEVPKEY_Device_Manufacturer),
                version: words(&DEVPKEY_Device_DriverVersion),
                date: if time == 0 { String::new() } else { format!("From {}", dates::date(&dates::parts(time), None)) },
            });
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
        Ok(all)
    }
}

/// These run with administrator rights.
pub fn set(id: &str, what: &str) -> bool {
    let is_here = devices().is_ok_and(|all| all.iter().any(|device| device.id == id && !INNER.contains(&device.class.as_str())));
    let how = match what {
        "on" => "/enable-device",
        "off" => "/disable-device",
        "again" => "/restart-device",
        "remove" => "/remove-device",
        _ => return false,
    };
    is_here && quietly("pnputil.exe", &[how, id])
}

pub fn take_from(folder: &str) -> bool {
    let folder = std::path::Path::new(folder);
    folder.is_dir() && quietly("pnputil.exe", &["/add-driver", &folder.join("*.inf").to_string_lossy(), "/install"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_are_the_ones_that_windows_counts() {
        let all = devices().unwrap();
        let mut whole = 0;
        for device in &all {
            let mut node = 0;
            let id = HSTRING::from(device.id.as_str());
            let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS::default(), CM_PROB::default());
            unsafe {
                if CM_Locate_DevNodeW(&mut node, &id, CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS && CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) == CR_SUCCESS {
                    let wanted = if status.contains(DN_HAS_PROBLEM) { problem.0 } else { 0 };
                    assert_eq!(device.problem, wanted, "{}", device.id);
                    whole += 1;
                }
            }
        }
        assert!(whole * 10 > all.len() * 9, "{whole} of {}", all.len());
        assert!(!is_off(r"ROOT\NOBODY"));
    }

    #[test]
    fn devices_are_found_with_their_drivers() {
        let all = devices().unwrap();
        assert!(all.len() > 30 && all.iter().all(|device| !device.id.is_empty() && !device.name.is_empty()));
        assert!(all.iter().any(|device| device.class == "Display" && !device.version.is_empty()));
        assert!(!set("no such device", "off") && !set(&all[0].id, "explode"));
    }
}
