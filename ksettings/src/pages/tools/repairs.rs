//! Puts right what most often goes wrong, instead of the "Troubleshooting" of the Control Panel.

use super::{ask, rescue, services};
use crate::admin::quietly;
use crate::pages::{time, Page};
use crate::rows::{Control, Group, Row};
use crate::worker;
use kit::registry::MACHINE;
use std::path::PathBuf;
use std::sync::Mutex;

const RETURNS: &str = "Windows' own Settings come back with it. The next update of K Suite, or their switch under Look, removes them again";
const MEMORY: &str = "Microsoft-Windows-MemoryDiagnostics-Results";
/// Where the test leaves what it found. Windows only writes it down where its Diagnostic Policy Service runs.
const FOUND: &str = r"SYSTEM\CurrentControlSet\Control\MemoryDiagnostic";
const PLANNED: &str = "The memory is tested at the next start";

/// What is being repaired right now, and what came out of it.
static WORK: Mutex<Vec<(&str, String)>> = Mutex::new(Vec::new());

struct Repair {
    name: &'static str,
    glyph: &'static str,
    title: &'static str,
    note: &'static str,
    label: &'static str,
    /// Something is thrown away for it.
    is_careful: bool,
    /// The service it is about, if it only makes sense with one.
    needs: &'static str,
}

const DEVICES: [Repair; 4] = [
    Repair { name: "internet", glyph: "\u{E774}", title: "The internet does not work", note: "Gets a new address from the router and forgets old answers. Connections break off for a moment", label: "Repair", is_careful: false, needs: "Dhcp" },
    Repair { name: "sound", glyph: "\u{E767}", title: "There is no sound", note: "Starts the sound of Windows again. Programs that play something may have to be opened again", label: "Repair", is_careful: false, needs: "Audiosrv" },
    Repair { name: "bluetooth", glyph: "\u{E702}", title: "Bluetooth finds nothing", note: "Starts it again. Devices connect once more", label: "Repair", is_careful: false, needs: "bthserv" },
    Repair { name: "printing", glyph: "\u{E749}", title: "A printer is stuck", note: "Throws away everything that waits to be printed", label: "Empty", is_careful: true, needs: "Spooler" },
];
const WINDOWS: [Repair; 5] = [
    Repair { name: "clock", glyph: "\u{E823}", title: "The clock is wrong", note: "Asks the internet for the time", label: "Repair", is_careful: false, needs: "" },
    Repair { name: "updates", glyph: "\u{E895}", title: "Updates fail again and again", note: "Throws away what Windows has downloaded of them. Its list of earlier updates begins anew", label: "Repair", is_careful: true, needs: "wuauserv" },
    Repair { name: "windows", glyph: "\u{E7BA}", title: "Windows itself is damaged", note: "Checks all its files and gets whole ones for the broken ones. Takes 10 to 30 minutes, meanwhile the PC can be used", label: "Check", is_careful: false, needs: "" },
    Repair { name: "directory", glyph: "\u{E8F1}", title: "Programs cannot read what is in this PC", note: "Checks the directory in which Windows keeps its parts and settings (WMI), and mends it", label: "Check", is_careful: false, needs: "" },
    Repair { name: "memory", glyph: "\u{E950}", title: "The PC crashes for no reason", note: "Tests the memory at the next start, before Windows. Takes about 20 minutes, and says here what came out", label: "Plan it", is_careful: false, needs: "" },
];

pub fn read() -> Vec<Group> {
    let work = WORK.lock().unwrap().clone();
    let has_removed = crate::setup::screens().is_some_and(|row| matches!(row.control, Control::Switch(true)));
    let row = |repair: &'static Repair| {
        let about = if repair.name == "windows" && has_removed { format!("{}. {RETURNS}", repair.note) } else { repair.note.into() };
        if !repair.needs.is_empty() && services::is_off(repair.needs) {
            return Row::button(repair.glyph, repair.title, "Switch on", || ask(&["service", repair.needs, "on"])).note("It is switched off in Windows");
        }
        match work.iter().find(|(name, _)| *name == repair.name) {
            Some((_, words)) if words == PLANNED => Row::button(repair.glyph, repair.title, "Call it off", || start("no memory")).note(PLANNED),
            _ if repair.name == "memory" && was_tested() => {
                let note = work.iter().find(|(name, _)| *name == "result").map_or("The memory was tested", |(_, words)| words.as_str());
                Row::button(repair.glyph, repair.title, "See the result", || start("result")).note(note)
            }
            Some((_, words)) if words.ends_with('\u{2026}') => Row::value(repair.glyph, repair.title, words.clone()).note(about),
            state => {
                let result = || (repair.name == "memory").then(|| super::events::last_words(MEMORY)).flatten().unwrap_or(about);
                let note = state.map_or_else(result, |(_, words)| words.clone());
                let make = if repair.is_careful { Row::careful } else { Row::button };
                make(repair.glyph, repair.title, repair.label, || start(repair.name)).note(note)
            }
        }
    };
    vec![
        Group::new("Devices and internet", DEVICES.iter().map(row).collect()),
        Group::new("Windows", WINDOWS.iter().map(row).collect()),
        rescue::read(),
        Group::new("Elsewhere", vec![
            Row::inside("\u{EDA2}", "Check a drive", Page::Disks),
            Row::inside("\u{E950}", "Find out which device causes trouble", Page::Drivers),
            Row::inside("\u{E81C}", "Go back to how it was, or start safely", Page::System),
            Row::inside("\u{E7BA}", "See what Windows wrote down about errors", Page::Events),
        ]),
    ]
}

fn was_tested() -> bool {
    kit::registry::bytes(MACHINE, FOUND, "Results").is_some()
}

fn start(name: &'static str) {
    note(name, "Works on it\u{2026}");
    std::thread::spawn(move || {
        let done = crate::admin::ask(&["repair", name]);
        note(name, match (done, name) {
            (true, "memory") => PLANNED,
            (true, "no memory" | "result") => return forget(&["memory", name], Page::Repairs),
            (true, "windows" | "directory") => "Everything is whole now",
            (true, _) => "Done. See whether it works now",
            (false, "windows") => "Not everything could be repaired. A restart and a second try often help",
            (false, _) => "That did not work, or it was not allowed",
        });
        worker::load(Page::Repairs);
    });
}

fn forget(names: &[&str], page: Page) {
    WORK.lock().unwrap().retain(|(known, _)| !names.contains(known));
    worker::load(page);
}

fn note(name: &'static str, words: &str) {
    let mut work = WORK.lock().unwrap();
    work.retain(|(known, _)| *known != name);
    work.push((name, words.into()));
}

/// This runs with administrator rights.
pub fn run(name: &str) -> bool {
    let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default());
    match name {
        "internet" => {
            let forgot = quietly("ipconfig.exe", &["/flushdns"]);
            quietly("ipconfig.exe", &["/renew"]) || forgot
        }
        "sound" => services::restart("AudioEndpointBuilder") && services::restart("Audiosrv"),
        "bluetooth" => services::restart("bthserv"),
        "printing" => {
            services::set("Spooler", "stop");
            let is_empty = clear(windows.join(r"System32\spool\PRINTERS"));
            services::set("Spooler", "start") && is_empty
        }
        "clock" => time::ask_the_internet(),
        "updates" => {
            for name in ["wuauserv", "bits"] {
                services::set(name, "stop");
            }
            let is_empty = ["Download", "DataStore"].into_iter().all(|folder| clear(windows.join("SoftwareDistribution").join(folder)));
            services::set("wuauserv", "start") && is_empty
        }
        "windows" => {
            // The second takes whole files from where the first has put them.
            quietly("dism.exe", &["/Online", "/Cleanup-Image", "/RestoreHealth", "/Quiet"]);
            quietly("sfc.exe", &["/scannow"])
        }
        "directory" => {
            let is_whole = || quietly("winmgmt.exe", &["/verifyrepository"]);
            is_whole() || quietly("winmgmt.exe", &["/salvagerepository"]) && is_whole()
        }
        "memory" => quietly("bcdedit.exe", &["/bootsequence", "{memdiag}"]),
        "no memory" => quietly("bcdedit.exe", &["/bootsequence", "{memdiag}", "/remove"]),
        "result" => quietly("relpost.exe", &["-m"]) && !was_tested(),
        _ => false,
    }
}

/// Empties a folder but keeps it, with the rights that it has.
fn clear(folder: PathBuf) -> bool {
    let Ok(inside) = std::fs::read_dir(folder) else { return true };
    inside.flatten().fold(true, |is_empty, entry| {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let gone = if is_folder { std::fs::remove_dir_all(entry.path()) } else { std::fs::remove_file(entry.path()) };
        is_empty && gone.is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_emptied_but_stays() {
        let folder = std::env::temp_dir().join(format!("ksettings-clear-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("inner")).unwrap();
        std::fs::write(folder.join("inner").join("file"), "x").unwrap();
        std::fs::write(folder.join("file"), "x").unwrap();
        assert!(clear(folder.clone()) && folder.is_dir() && std::fs::read_dir(&folder).unwrap().next().is_none());
        std::fs::remove_dir(&folder).unwrap();
        assert!(clear(folder), "one that is not there is empty");
    }

    #[test]
    fn every_repair_has_its_own_name() {
        let mut names: Vec<&str> = DEVICES.iter().chain(&WINDOWS).map(|repair| repair.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), DEVICES.len() + WINDOWS.len());
        assert!(!run("something else"));
    }
}
