//! What is inside the PC, its name, and the tools for when it needs repair.

use kit::registry::{number, text, MACHINE};
use crate::admin;
use crate::rows::{Group, Row};
use windows::core::*;
use windows::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW};
use windows::Win32::System::SystemInformation::*;

const WINDOWS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
/// The name the PC has from the next start on.
const COMING_NAME: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters";
const PROCESSOR: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

pub fn read() -> Vec<Group> {
    let now = name();
    let planned = text(MACHINE, COMING_NAME, "NV Hostname").filter(|name| !name.eq_ignore_ascii_case(&now));
    vec![
        Group::new("", vec![
            Row::field("\u{E977}", "Name", planned.as_deref().unwrap_or(&now), "Letters, digits and dashes", |name| {
                if admin::is_computer_name(name) {
                    admin::ask(&["rename", name]);
                }
            }).note(if planned.is_some() { format!("Still {now} until you restart") } else { String::new() }),
            Row::value("\u{E950}", "Processor", tidy(&text(MACHINE, PROCESSOR, "ProcessorNameString").unwrap_or_default())),
            Row::value("\u{E7F4}", "Graphics", graphics()),
            Row::value("\u{E964}", "Memory", format!("{:.0} GB", memory())),
        ]),
        Group::new("Windows", [Row::value("\u{E946}", "Version", version())].into_iter().chain(super::licence::rows()).collect()),
        Group::new("Repair", vec![
            Row::careful("\u{E90F}", "Restart into the repair tools", "Restart", || _ = admin::quietly("shutdown.exe", &["/r", "/o", "/t", "0"]))
                .note("Undo an update, start safely or change the firmware"),
            Row::button("\u{E777}", "Install Windows anew", "Open", || crate::open("systemreset.exe", "-factoryreset")).note("Asks before it changes anything"),
        ]),
        Group::new("For programmers", vec![
            Row::switch("\u{EC7A}", "Developer mode", admin::number("developer mode") == Some(1), |on| admin::set_number("developer mode", on as u32))
                .note("Apps from anywhere, and links between files"),
            Row::switch("\u{E8B7}", "Paths longer than 260 characters", admin::number("long paths") == Some(1), |on| admin::set_number("long paths", on as u32)),
        ]),
    ]
}

fn name() -> String {
    let (mut units, mut length) = ([0u16; 256], 256);
    let _ = unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, Some(PWSTR(units.as_mut_ptr())), &mut length) };
    String::from_utf16_lossy(&units[..length as usize])
}

/// Processor names are padded with marks and repeat the clock speed.
fn tidy(name: &str) -> String {
    let name = name.replace("(R)", "").replace("(TM)", "").replace(" CPU", "");
    let name = name.split('@').next().unwrap_or_default();
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn graphics() -> String {
    let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    let _ = unsafe { EnumDisplayDevicesW(None, 0, &mut device, 0) };
    String::from_utf16_lossy(&device.DeviceString).trim_end_matches('\0').to_string()
}

fn memory() -> f64 {
    let mut kilobytes = 0;
    if unsafe { GetPhysicallyInstalledSystemMemory(&mut kilobytes) }.is_ok() {
        return kilobytes as f64 / (1u64 << 20) as f64;
    }
    // Some boards do not say, and then a little is missing that Windows cannot use.
    let mut state = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let _ = unsafe { GlobalMemoryStatusEx(&mut state) };
    (state.ullTotalPhys as f64 / (1u64 << 30) as f64).ceil()
}

fn version() -> String {
    let read = |name: &str| text(MACHINE, WINDOWS, name).unwrap_or_default();
    let build = read("CurrentBuildNumber");
    // The name in the registry still says Windows 10 on Windows 11.
    let product = if build.parse().unwrap_or(0) >= 22000 { read("ProductName").replace("Windows 10", "Windows 11") } else { read("ProductName") };
    format!("{product} {} ({build}.{})", read("DisplayVersion"), number(MACHINE, WINDOWS, "UBR").unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor_names_are_tidied() {
        assert_eq!(tidy("12th Gen Intel(R) Core(TM) i5-12600KF"), "12th Gen Intel Core i5-12600KF");
        assert_eq!(tidy("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz"), "Intel Core i7-8700K");
    }
}
