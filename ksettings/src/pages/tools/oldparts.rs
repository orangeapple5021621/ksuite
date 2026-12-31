//! Parts of Windows that came with it for old programs or for few people, and can be fetched again from Windows Update.

use super::features::service;
use crate::admin;
use crate::pages::Page;
use crate::rows::Row;
use crate::worker;
use kit::registry::{number, subkeys, text, MACHINE};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

const PACKAGES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\Packages";
const PENDING: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending";
const INSTALLED: u32 = 112;
/// WordPad is not in Windows Update for this build and newer ones.
const WITHOUT_WORDPAD: u32 = 26100;

struct Part {
    title: &'static str,
    note: &'static str,
    /// An old program or installer may still ask for it.
    is_missed: bool,
    /// What Windows calls it, and how its package begins.
    name: &'static str,
    package: &'static str,
}

const PARTS: [Part; 11] = [
    Part { title: "Steps Recorder", note: "Microsoft itself has given it up", is_missed: false, name: "App.StepsRecorder~~~~0.0.1.0", package: "Microsoft-Windows-StepsRecorder-Package" },
    Part { title: "Internet Explorer mode", note: "Only for company pages from its time, in Edge", is_missed: false, name: "Browser.InternetExplorer~~~~0.0.11.0", package: "Microsoft-Windows-InternetExplorer-Optional-Package" },
    Part { title: "Math Recognizer", note: "Reads formulas that are written with a pen", is_missed: false, name: "MathRecognizer~~~~0.0.1.0", package: "Microsoft-Windows-TabletPCMath-Package" },
    Part { title: "Windows Media Player Legacy", note: "The one from Windows 7. Some old programs play their videos with it", is_missed: true, name: "Media.WindowsMediaPlayer~~~~0.0.12.0", package: "Microsoft-Windows-MediaPlayer-Package" },
    Part { title: "PowerShell ISE", note: "An old editor for scripts", is_missed: false, name: "Microsoft.Windows.PowerShell.ISE~~~~0.0.1.0", package: "Microsoft-Windows-PowerShell-ISE-FOD-Package" },
    Part { title: "WordPad", note: "Microsoft itself has given it up", is_missed: false, name: "Microsoft.Windows.WordPad~~~~0.0.1.0", package: "Microsoft-Windows-WordPad-FoD-Package" },
    Part { title: "Pictures of more themes", note: "Wallpapers of Windows' own themes", is_missed: false, name: "Microsoft.Wallpapers.Extended~~~~0.0.1.0", package: "Microsoft-Windows-Wallpaper-Content-Extended-FoD-Package" },
    Part { title: "Sync of the old Mail and People", note: "Both are gone from Windows", is_missed: false, name: "OneCoreUAP.OneSync~~~~0.0.1.0", package: "Microsoft-OneCore-ApplicationModel-Sync-Desktop-FOD-Package" },
    Part { title: "Windows Fax and Scan", note: "For modems. Scanners also work with other programs", is_missed: false, name: "Print.Fax.Scan~~~~0.0.1.0", package: "Microsoft-Windows-Printing-WFS-FoD-Package" },
    Part { title: "VBScript", note: "Malware likes it. Some old installers need it", is_missed: true, name: "VBSCRIPT~~~~", package: "Microsoft-Windows-VBSCRIPT-FoD-Package" },
    Part { title: "WMIC", note: "A command that scripts of old programs may use", is_missed: true, name: "WMIC~~~~", package: "Microsoft-Windows-WMIC-FoD-Package" },
];

/// What is being removed or fetched right now, and whether anything was.
static WORK: Mutex<Vec<&str>> = Mutex::new(Vec::new());
static CHANGED: AtomicBool = AtomicBool::new(false);

pub fn build() -> u32 {
    text(MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber").and_then(|build| build.parse().ok()).unwrap_or(0)
}

fn installed() -> Vec<&'static Part> {
    let all = subkeys(MACHINE, PACKAGES);
    let is_here = |part: &&Part| {
        let start = format!("{}~", part.package).to_lowercase();
        all.iter().any(|package| package.to_lowercase().starts_with(&start) && number(MACHINE, &format!(r"{PACKAGES}\{package}"), "CurrentState") == Some(INSTALLED))
    };
    PARTS.iter().filter(is_here).collect()
}

pub fn summary() -> String {
    if !WORK.lock().unwrap().is_empty() {
        return "Windows works on it\u{2026}".into();
    }
    match installed().len() {
        0 => "None of them is here".into(),
        1 => "One of them is here".into(),
        count => format!("{count} of them are here"),
    }
}

pub fn rows() -> Vec<Row> {
    let (here, work) = (installed(), WORK.lock().unwrap().clone());
    let is_here = |part: &Part| here.iter().any(|known| known.name == part.name);
    let row = |part: &'static Part| match () {
        _ if work.contains(&part.name) => Row::value("", part.title, "Waits\u{2026}").note(part.note),
        _ if is_here(part) => Row::careful("", part.title, "Remove", || start("off", vec![part.name])).note(part.note),
        _ => Row::button("", part.title, "Fetch", || start("on", vec![part.name])).note(part.note),
    };
    let mut rows: Vec<Row> = Vec::new();
    if CHANGED.load(Relaxed) && kit::registry::has(MACHINE, PENDING) {
        rows.push(Row::value("", "Restart the PC to finish", "").note("What you changed is ready, but only counts after that"));
    }
    let safe: Vec<&'static str> = here.iter().filter(|part| !part.is_missed).map(|part| part.name).collect();
    if safe.len() > 1 && work.is_empty() {
        let count = safe.len();
        rows.push(Row::careful("", format!("The {count} that no program needs"), "Remove", move || start("off", safe.clone())).note("Takes a few minutes. Windows Update has them if you want one back"));
    }
    rows.extend(PARTS.iter().filter(|part| is_here(part)).map(row));
    let can_come = |part: &&Part| part.title != "WordPad" || build() < WITHOUT_WORDPAD;
    rows.extend(PARTS.iter().filter(|part| !is_here(part)).filter(can_come).map(row));
    rows
}

fn start(what: &'static str, names: Vec<&'static str>) {
    WORK.lock().unwrap().extend(&names);
    std::thread::spawn(move || {
        let arguments: Vec<&str> = ["old parts", what].into_iter().chain(names.iter().copied()).collect();
        if !admin::ask(&arguments) {
            super::complain(if what == "on" { "Windows Update did not have it, or it was not allowed" } else { "That did not work, or it was not allowed" });
        }
        CHANGED.store(true, Relaxed);
        WORK.lock().unwrap().retain(|name| !names.contains(name));
        worker::load(Page::Lean);
    });
}

/// This runs with administrator rights. Windows' own servicing does it, so that updates know about it.
pub fn set(what: &str, names: &[&str]) -> bool {
    let how = match what {
        "on" => "/Add-Capability",
        "off" => "/Remove-Capability",
        _ => return false,
    };
    let is_known = |name: &&str| PARTS.iter().any(|part| part.name == *name);
    let one = |name: &&str| service(&[how, &format!("/CapabilityName:{name}")]);
    // One that fails does not keep the others from going.
    !names.is_empty() && names.iter().all(|name| is_known(&name)) && names.iter().map(one).fold(true, |all, done| all & done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_parts_are_touched() {
        assert!(!set("off", &["OpenSSH.Client~~~~0.0.1.0"]) && !set("off", &[]) && !set("maybe", &[PARTS[0].name]));
        for (i, part) in PARTS.iter().enumerate() {
            assert!(part.name.contains("~~~~") && PARTS[i + 1..].iter().all(|other| other.name != part.name && other.package != part.package));
        }
    }
}
