//! What Windows' own virus protection sees, instead of the window of "Windows Security", which only opens with Explorer.

use super::{ask, services};
use crate::admin::quietly;
use crate::dates;
use crate::pages::Page;
use crate::rows::{Group, Row};
use crate::wmi::{Directory, Thing};
use crate::{picker, worker};
use kit::registry::{number, MACHINE};
use std::path::PathBuf;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::System::Variant::VARIANT;

const PLACE: &str = r"root\Microsoft\Windows\Defender";
const RULES: &str = r"SOFTWARE\Policies\Microsoft\Windows Defender";
const SERVICE: &str = "WinDefend";
const SHIELD: &str = "\u{EA18}";
const SEARCH: &str = "\u{E721}";
/// The number that Windows has for this state.
const LOCKED_AWAY: u64 = 3;
/// How many findings are listed.
const LISTED: usize = 30;

static LOOK: Mutex<Work> = Mutex::new(Work::None);
static UPDATE: Mutex<Work> = Mutex::new(Work::None);

/// Something that takes a while, and what came out of it.
#[derive(Clone, Copy)]
enum Work {
    None,
    Runs(&'static str),
    Done(&'static str),
}

struct Found {
    what: String,
    place: String,
    /// The file that can be got back.
    kept: Option<String>,
    when: u64,
    fate: &'static str,
}

pub fn read() -> Vec<Group> {
    let defender = Directory::open(PLACE);
    let state = defender.as_ref().ok().and_then(|defender| defender.find("SELECT * FROM MSFT_MpComputerStatus").ok()?.into_iter().next());
    let is_on = state.as_ref().is_some_and(|state| state.is("AntivirusEnabled"));
    let mut first = others();
    match state.filter(|_| is_on) {
        Some(state) => first.extend(watched(&state)),
        None => first.extend(unwatched(!first.is_empty())),
    }
    first.push(firewall());
    first.push(Row::inside(SHIELD, "K Suite's guard", Page::Guard).note("Another pair of eyes beside it, if you like"));
    let mut groups = vec![Group::new("", first)];
    if is_on {
        groups.push(Group::new("Look for viruses", scans()));
        let found = defender.and_then(|defender| found(&defender)).unwrap_or_default();
        groups.push(Group::new("What was found", findings(&found)));
    }
    groups
}

/// Protection by other companies. Windows switches its own off for them.
fn others() -> Vec<Row> {
    let all = Directory::open(r"root\SecurityCenter2").and_then(|center| center.find("SELECT * FROM AntiVirusProduct")).unwrap_or_default();
    all.iter().filter(|one| !one.text("pathToSignedProductExe").starts_with("windowsdefender")).map(|one| {
        let (is_on, is_new) = product(one.number("productState"));
        Row::value(SHIELD, one.text("displayName"), if is_on { "On" } else { "Off" }).note(if is_new { "" } else { "It does not know the newest viruses" })
    }).collect()
}

/// Whether a product is on, and whether it is up to date.
fn product(state: u64) -> (bool, bool) {
    (state >> 12 & 0xF == 1, state >> 4 & 0xF == 0)
}

fn watched(state: &Thing) -> Vec<Row> {
    let watches = if state.is("RealTimeProtectionEnabled") {
        Row::value(SHIELD, "Windows watches this PC", "On").note("Every file is checked when it is opened")
    } else {
        Row::button(SHIELD, "Nobody checks the files that are opened", "Switch on", || ask(&["protection", "on"])).note("The virus protection of Windows is paused")
    };
    let known = dates::from_wmi(&state.text("AntivirusSignatureLastUpdated")).map_or(String::new(), |time| format!("From {}", dates::moment(time)));
    let button = || Row::button("\u{E895}", "Known viruses", "Update", update);
    let viruses = match *UPDATE.lock().unwrap() {
        Work::None => button().note(known),
        Work::Runs(what) => Row::value("\u{E895}", "Known viruses", what).note(known),
        Work::Done(result) => button().note([known.as_str(), result].join("  \u{B7}  ")),
    };
    vec![watches, viruses]
}

fn unwatched(has_other: bool) -> Vec<Row> {
    if has_other {
        return Vec::new();
    }
    let is_forbidden = number(MACHINE, RULES, "DisableAntiSpyware") == Some(1);
    let off = Row::value("\u{E7BA}", "Nothing protects this PC from viruses", "Off");
    match (is_forbidden, services::is_off(SERVICE)) {
        (true, _) => vec![off.note("A rule for the whole PC switches off what Windows has for it"), Row::inside("\u{E72E}", "See the rules", Page::Rules)],
        (_, true) => vec![off.note("Somebody has switched off the service of Windows that does it")],
        _ => vec![off.note("Windows has it, but it does not run. A restart may help")],
    }
}

/// Only says how it is, for all three kinds of networks together.
fn firewall() -> Row {
    let profiles = Directory::open(r"root\StandardCimv2").and_then(|network| network.find("SELECT * FROM MSFT_NetFirewallProfile")).unwrap_or_default();
    let is_on = !services::is_off("mpssvc") && !profiles.is_empty() && profiles.iter().all(|profile| profile.number("Enabled") == 1);
    Row::inside("\u{EA18}", "Firewall of Windows", Page::Firewall).note(if is_on { "On. Keeps other PCs from reaching into this one" } else { "Not everywhere on, so other PCs may reach into this one" })
}

fn scans() -> Vec<Row> {
    let state = *LOOK.lock().unwrap();
    if let Work::Runs(place) = state {
        return vec![Row::button(SEARCH, "Looks for viruses\u{2026}", "Stop", || ask(&["protection", "stop"])).note(place)];
    }
    let mut rows = vec![
        Row::button(SEARCH, "Where they usually are", "Look", || look("Where they usually are", &["1"])).note("Takes a few minutes"),
        Row::button("\u{EDA2}", "Everywhere", "Look", || look("Everywhere", &["2"])).note("Can take hours. The PC can be used meanwhile"),
        Row::button("\u{E8B7}", "In one folder", "Choose", || {
            if let Some(folder) = picker::folder() {
                look("In one folder", &["3", "-File", &folder]);
            }
        }),
    ];
    if let Work::Done(result) = state {
        rows.insert(0, Row::value(SHIELD, result, ""));
    }
    rows
}

fn look(place: &'static str, how: &[&str]) {
    let how: Vec<String> = ["-Scan", "-ScanType"].iter().chain(how).map(|word| word.to_string()).collect();
    let begin = dates::now();
    work(&LOOK, place, move || {
        let is_clean = tell(&how.iter().map(String::as_str).collect::<Vec<_>>());
        let has_found = Directory::open(PLACE).and_then(|defender| found(&defender)).is_ok_and(|all| all.iter().any(|one| one.when >= begin));
        match (has_found, is_clean) {
            (true, _) => "Something was found. It stands below",
            (_, true) => "Nothing was found",
            _ => "It did not get to the end",
        }
    });
}

fn update() {
    work(&UPDATE, "Looks for new ones\u{2026}", || if tell(&["-SignatureUpdate"]) { "There are no newer ones" } else { "There was no answer. Is the internet there?" });
}

/// Shows what is going on until `act` is through, and then what it says.
fn work(state: &'static Mutex<Work>, what: &'static str, act: impl FnOnce() -> &'static str + Send + 'static) {
    *state.lock().unwrap() = Work::Runs(what);
    std::thread::spawn(move || {
        worker::prepare();
        let result = act();
        *state.lock().unwrap() = Work::Done(result);
        worker::load(Page::Protection);
    });
}

fn tell(words: &[&str]) -> bool {
    let programs = PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_default());
    quietly(&programs.join(r"Windows Defender\MpCmdRun.exe").to_string_lossy(), words)
}

/// Newest first.
fn found(defender: &Directory) -> Result<Vec<Found>> {
    let names: Vec<(u64, String)> = defender.find("SELECT * FROM MSFT_MpThreat")?.iter().map(|threat| (threat.number("ThreatID"), threat.text("ThreatName"))).collect();
    let mut all: Vec<Found> = defender.find("SELECT * FROM MSFT_MpThreatDetection")?.iter().map(|one| Found {
        what: names.iter().find(|(id, _)| *id == one.number("ThreatID")).map_or("Something without a name".into(), |(_, name)| name.clone()),
        place: place(&one.texts("Resources")),
        kept: file(&one.texts("Resources")).filter(|_| one.number("ThreatStatusID") == LOCKED_AWAY),
        when: dates::from_wmi(&one.text("InitialDetectionTime")).unwrap_or(0),
        fate: fate(one.number("ThreatStatusID")),
    }).collect();
    all.sort_by_key(|one| std::cmp::Reverse(one.when));
    Ok(all)
}

fn findings(found: &[Found]) -> Vec<Row> {
    let mut rows: Vec<Row> = found.iter().take(LISTED).map(finding).collect();
    if found.is_empty() {
        rows.push(Row::value(SHIELD, "Nothing yet", ""));
    }
    if found.iter().take(LISTED).any(|one| one.kept.is_some()) {
        rows.push(Row::value("\u{E72E}", "What is locked away can do no harm", "").note("Only get back what you know for sure. Scanners take a harmless file for a bad one now and then"));
    }
    rows
}

fn finding(one: &Found) -> Row {
    let about = [dates::moment(one.when), one.place.clone()].join("  \u{B7}  ");
    match one.kept.clone() {
        Some(file) => Row::careful("\u{E72E}", one.what.clone(), "Get it back", move || ask(&["protection", "back", &file])).note(format!("{}  \u{B7}  {about}", one.fate)),
        None => Row::value("\u{E7BA}", one.what.clone(), one.fate).note(about),
    }
}

/// The file among everything that Windows lists for a finding, such as `file:_C:\a.exe`.
fn file(all: &[String]) -> Option<String> {
    all.iter().find_map(|one| one.strip_prefix("file:_")).map(String::from)
}

fn place(all: &[String]) -> String {
    let around = || all.iter().find_map(|one| one.strip_prefix("containerfile:_")).or(all.first().map(String::as_str)).map(String::from);
    file(all).or_else(around).unwrap_or_default()
}

fn fate(status: u64) -> &'static str {
    match status {
        2 => "Cleaned",
        LOCKED_AWAY => "Locked away",
        4 => "Removed",
        5 => "Allowed",
        6 => "Blocked",
        7 => "Given back",
        102..=107 => "Still there",
        _ => "Seen",
    }
}

/// These need administrator rights.
pub fn run(words: &[&str]) -> bool {
    match words {
        ["on"] => watch().is_ok(),
        ["stop"] => tell(&["-Scan", "-Cancel"]),
        ["back", file] => tell(&["-Restore", "-FilePath", file]),
        _ => false,
    }
}

fn watch() -> Result<()> {
    let defender = Directory::open(PLACE)?;
    let choices = defender.kind("MSFT_MpPreference")?;
    defender.have(&choices, "Set", &[("DisableRealtimeMonitoring", VARIANT::from(false)), ("Force", VARIANT::from(true))])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products_say_how_they_are_in_one_number() {
        assert_eq!([397_568, 0x62100, 0x60110, 0x41010].map(product), [(true, true), (false, true), (false, false), (true, false)]);
    }

    #[test]
    fn a_finding_is_named_by_its_file() {
        let all = |texts: &[&str]| place(&texts.iter().map(|text| text.to_string()).collect::<Vec<_>>());
        assert_eq!(all(&["process:_pid:4", r"file:_C:\a.exe"]), r"C:\a.exe");
        assert_eq!((all(&["regkey:_HKCU"]), all(&[])), ("regkey:_HKCU".into(), String::new()));
        assert_eq!(all(&["webfile:_x", r"containerfile:_C:\a.zip"]), r"C:\a.zip");
        assert_eq!((file(&[r"containerfile:_C:\a.zip".into()]), file(&[r"file:_C:\a.exe".into()])), (None, Some(r"C:\a.exe".into())));
    }

    #[test]
    fn nothing_can_be_switched_off_here() {
        assert!(!run(&["off"]) && !run(&[]) && !run(&["back"]));
    }
}
