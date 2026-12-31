//! Whether everything is all right with this PC, instead of the Control Panel's "Security and Maintenance".

use super::{ask, devices, events, services};
use crate::admin::{quietly, write_number, write_text};
use crate::dates;
use crate::pages::Page;
use crate::rows::{Group, Row};
use crate::wmi::Directory;
use kit::registry::{number, string, MACHINE};
use windows::Win32::System::SecurityCenter::*;

const PERMISSION: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const PLAN: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\Maintenance";
const HOUR: &str = "Activation Boundary";
const OFF: &str = "MaintenanceDisabled";
const GOOD: &str = "\u{E73E}";
const BAD: &str = "\u{E7BA}";
/// How many days back it looks for crashes.
const DAYS: u64 = 7;

pub fn read() -> Vec<Group> {
    let mut groups = vec![Group::new("Safety", safety())];
    groups.push(Group::new("The parts of this PC", parts()));
    groups.push(Group::new("What crashed in the last seven days", crashes()));
    groups.push(Group::new("Upkeep", upkeep()));
    groups
}

fn state(is_good: bool, title: &str, page: Page, row: &'static str, good: &str, bad: &str) -> Row {
    Row::lead(if is_good { GOOD } else { BAD }, title, page, row).note(if is_good { good } else { bad })
}

fn is_well(what: WSC_SECURITY_PROVIDER) -> bool {
    let mut health = WSC_SECURITY_PROVIDER_HEALTH::default();
    unsafe { WscGetSecurityProviderHealth(what.0 as u32, &mut health) }.is_ok() && health == WSC_SECURITY_PROVIDER_HEALTH_GOOD
}

fn safety() -> Vec<Row> {
    let asks = number(MACHINE, PERMISSION, "EnableLUA") != Some(0) && number(MACHINE, PERMISSION, "ConsentPromptBehaviorAdmin") != Some(0);
    let updates = !services::is_off("wuauserv");
    vec![
        state(is_well(WSC_SECURITY_PROVIDER_ANTIVIRUS), "Virus protection", Page::Protection, "", "Something watches for viruses", "Nothing watches, or it needs you"),
        state(is_well(WSC_SECURITY_PROVIDER_FIREWALL), "Firewall", Page::Protection, "Firewall of Windows", "Others in the network cannot reach in", "It is not on everywhere"),
        state(updates, "Updates", Page::Updates, "", "Windows can get them", "Windows Update is switched off"),
        state(asks, "Permission", Page::System, "Ask before Windows is changed", "Programs have to ask before they change Windows", "Every program may change Windows without asking"),
    ]
}

fn parts() -> Vec<Row> {
    let troubled = devices::troubled();
    let devices = state(troubled.is_empty(), "Devices", Page::Drivers, "", "All of them work", &format!("{} not working: {}", troubled.len(), troubled.join(", ")));
    let drives = Directory::open(r"root\Microsoft\Windows\Storage").and_then(|storage| storage.find("SELECT FriendlyName, HealthStatus FROM MSFT_PhysicalDisk")).unwrap_or_default();
    let ill: Vec<String> = drives.iter().filter(|drive| drive.number("HealthStatus") != 0).map(|drive| drive.text("FriendlyName")).collect();
    let mut rows = vec![devices];
    if !drives.is_empty() {
        rows.push(state(ill.is_empty(), "Drives", Page::Disks, "", "None of them expects to fail", &format!("Save your files soon: {}", ill.join(", "))));
    }
    rows
}

fn crashes() -> Vec<Row> {
    let since = format!("TimeCreated[timediff(@SystemTime) <= {}]", DAYS * 24 * 3_600_000);
    let programs = events::named("Application", &format!("*[System[(Provider[@Name='Application Error'] or Provider[@Name='Application Hang']) and {since}]]")).unwrap_or_default();
    let windows = events::last("System", &format!("*[System[Provider[@Name='Microsoft-Windows-WER-SystemErrorReporting'] and {since}]]"));
    let mut rows: Vec<Row> = windows.map(|(at, count)| Row::value(BAD, "Windows itself", times(count)).note(format!("Last on {}", dates::moment(at)))).into_iter().collect();
    rows.extend(programs.into_iter().take(8).map(|(name, at, count)| Row::value("\u{E74C}", readable(&name), times(count)).note(format!("Last on {}", dates::moment(at)))));
    if rows.is_empty() {
        rows.push(Row::value(GOOD, "Nothing", ""));
    }
    rows.push(Row::inside("\u{E8A5}", "Everything that was written down", Page::Events));
    rows
}

/// Services share one program, which Windows puts in front of their names.
fn readable(name: &str) -> String {
    match name.split_once('_') {
        Some((host, service)) if host.eq_ignore_ascii_case("svchost.exe") => format!("{service}, a service"),
        _ => name.into(),
    }
}

fn times(count: usize) -> String {
    if count == 1 { "Once".into() } else { format!("{count} times") }
}

/// The hour in `2001-01-01T02:00:00`, which is also what counts where nothing is set.
fn hour(text: &str) -> usize {
    text.split_once('T').and_then(|(_, time)| time.get(..2)?.parse().ok()).filter(|hour| *hour < 24).unwrap_or(2)
}

fn upkeep() -> Vec<Row> {
    let is_on = number(MACHINE, PLAN, OFF) != Some(1);
    let mut rows = vec![Row::switch("\u{E90F}", "Windows looks after itself", is_on, |on| ask(&["upkeep", if on { "on" } else { "off" }]))
        .note("Checks drives, cleans up and looks for updates while nobody uses the PC")];
    if is_on {
        let now = hour(&string(MACHINE, PLAN, HOUR).unwrap_or_default());
        rows.push(Row::pick("\u{E823}", "Every day at", (0..24).map(|hour| format!("{hour:02}:00")).collect(), now, |i| ask(&["upkeep", &i.to_string()])));
        rows.push(Row::switch("\u{E708}", "Wake the PC for it", number(MACHINE, PLAN, "WakeUp") == Some(1), |on| ask(&["upkeep", if on { "wake" } else { "sleep" }])));
        rows.push(Row::button("\u{E768}", "Do it now", "Start", || ask(&["upkeep", "now"])).note("The PC can be used meanwhile, but may be slower"));
    }
    rows.push(Row::inside("\u{E90F}", "Something does not work", Page::Repairs));
    rows
}

/// This runs with administrator rights.
pub fn set(what: &str) -> bool {
    match what {
        "on" | "off" => write_number(PLAN, OFF, (what == "off") as u32),
        "wake" | "sleep" => write_number(PLAN, "WakeUp", (what == "wake") as u32),
        "now" => quietly("MSchedExe.exe", &["Start"]),
        hour => hour.parse::<u32>().is_ok_and(|hour| hour < 24 && write_text(PLAN, HOUR, &format!("2001-01-01T{hour:02}:00:00"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hour_is_read_from_windows_time() {
        assert_eq!((hour("2001-01-01T03:00:00"), hour("2001-01-01T23:30:00"), hour(""), hour("2001-01-01T99:00:00")), (3, 23, 2, 2));
        assert!(!set("24") && !set("never") && !set(""));
    }

    #[test]
    fn every_part_says_how_it_is() {
        crate::worker::prepare();
        assert_eq!(safety().len(), 4);
        assert!(safety().iter().chain(&parts()).all(|row| !row.note.is_empty()));
        assert_eq!((readable("svchost.exe_CaptureService"), readable("my_game.exe")), ("CaptureService, a service".into(), "my_game.exe".into()));
    }
}
