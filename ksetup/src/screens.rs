//! Windows' own Settings, its Control Panel, consoles and small tools: they leave, and whoever asks for them
//! gets the same page in ours.

use crate::change::{absent, text, Change};
use crate::depart::{self, Stand};
use crate::packages;
use std::path::{Path, PathBuf};

pub const SETTINGS: &str = "windows.immersivecontrolpanel";
pub const COPIES: [&str; 5] = [depart::PROGRAM, depart::PANEL, depart::OLD_PANEL, depart::CONSOLE, "ksetup.exe"];
pub const LINK_COPIES: [&str; 2] = [depart::PROGRAM, "ksetup.exe"];

/// What lies in Windows' own folder, too, or only there.
const ON_TOP: [&str; 2] = ["notepad.exe", "write.exe"];
/// Harmful scripts like to start this one, so virus protection distrusts whatever stands in its place, and with it
/// every other name of the same file. Help files open in Reader without it.
const DISTRUSTED: &str = "hh.exe";

/// Other parts of Windows take functions for Bluetooth out of these two, so only what opens them changes.
const NEEDED: [&str; 2] = ["bthprops.cpl", "irprops.cpl"];
pub const STORE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore";
const CLASSES: &str = r"SOFTWARE\Classes";
/// Windows signs in under this name itself, and has apps too.
const WINDOWS_ITSELF: &str = "S-1-5-18";
const SHORTCUTS: [&str; 12] = [
    "Computer Management", "dfrgui", "Disk Cleanup", "Event Viewer", "Performance Monitor", "Print Management", "Resource Monitor",
    "services", "System Configuration", "System Information", "Task Scheduler", "Task Manager",
];

fn windows() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into()))
}

fn way() -> String {
    format!("\"{}\"", crate::machine::folder().join(depart::PROGRAM).display())
}

/// Programs that open a page of Windows' own Settings get ours. This is only done for the whole machine: a user's own
/// entry would let any program get past Windows' question for an administrator.
pub fn links() -> Vec<Change> {
    let links = ["ms-settings"].into_iter().chain(kit::pages::OLD_LINKS.map(|(link, _)| link)).map(|link| format!(r"{CLASSES}\{link}\Shell\Open\Command"));
    links.flat_map(|link| [text(true, &link, "", &format!("{} \"%1\"", way())), absent(&link, "DelegateExecute")]).collect()
}

pub fn changes(user: &str) -> Vec<Change> {
    let way = way();
    let mut changes = links();
    // Windows only lets go of its own apps once they are listed, and brings them back as long as they are
    // listed in the other place.
    for name in packages::full_names(&[SETTINGS], user) {
        changes.extend([user, WINDOWS_ITSELF].map(|user| Change::Key(format!(r"{STORE}\EndOfLife\{user}\{name}"))));
        changes.push(absent(&format!(r"{STORE}\InboxApplications\{name}"), "Path"));
    }
    changes.push(text(true, &format!(r"{CLASSES}\cplfile\shell\cplopen\command"), "", &format!("{way} \"%1\" %*")));
    changes.push(text(true, &format!(r"{CLASSES}\MSCFile\shell\open\command"), "", &format!("{way} \"%1\" %*")));
    changes.extend(files(&windows()).into_iter().map(|(file, stand)| Change::Gone { file, stand }));
    changes
}

fn files(windows: &Path) -> Vec<(PathBuf, Stand)> {
    let mut all = vec![(windows.join("ImmersiveControlPanel"), Stand::Nothing)];
    for (folder, is_old) in [("", false), ("System32", false), ("SysWOW64", true)] {
        let is_top = folder.is_empty();
        let folder = if is_top { windows.to_path_buf() } else { windows.join(folder) };
        let languages: Vec<PathBuf> = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| is_language(path)).collect();
        for name in kpanel::ways::files().filter(|name| if is_top { ON_TOP.contains(name) } else { !NEEDED.contains(name) && *name != DISTRUSTED }) {
            let stand = match (name.rsplit('.').next(), is_old) {
                (Some("exe"), _) => Stand::Program,
                (Some("msc"), _) => Stand::Console,
                (_, false) => Stand::Panel,
                (_, true) => Stand::OldPanel,
            };
            all.push((folder.join(name), stand));
            // Their words, which are kept beside them so that they still work from where they are kept.
            let words = languages.iter().flat_map(|language| [language.join(format!("{name}.mui")), language.join(name)]);
            all.extend(words.map(|file| (file, Stand::Nothing)));
        }
    }
    let menu = PathBuf::from(std::env::var_os("ProgramData").unwrap_or(r"C:\ProgramData".into())).join(r"Microsoft\Windows\Start Menu\Programs");
    let places = ["", "Administrative Tools", "Accessories", "System Tools"].map(|folder| menu.join(folder));
    all.extend(places.iter().flat_map(|place| SHORTCUTS.map(|name| (place.join(format!("{name}.lnk")), Stand::Nothing))));
    all
}

/// Such as "en-US" or "zh-Hans-CN".
fn is_language(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut parts = name.split('-');
    parts.next().is_some_and(|part| (2..=3).contains(&part.len()) && part.chars().all(|letter| letter.is_ascii_lowercase()))
        && parts.next().is_some_and(|part| part.len() >= 2)
        && path.is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_leaves_is_known_and_nothing_else() {
        let all = files(&windows());
        let has = |end: &str| all.iter().any(|(file, _)| file.to_string_lossy().to_lowercase().ends_with(end));
        assert!(!has(r"\hh.exe") && has(r"\windows\notepad.exe") && has(r"\windows\write.exe") && !has(r"\windows\control.exe"));
        assert!(has(r"\system32\control.exe") && has(r"\syswow64\control.exe") && has(r"\system32\devmgmt.msc") && has(r"\immersivecontrolpanel"));
        for needed in [r"\services.exe", r"\explorer.exe", r"\mmc.exe", r"\bthprops.cpl", r"\rundll32.exe", r"\regedit.exe", r"\powercfg.exe"] {
            assert!(!has(needed), "{needed}");
        }
        assert!(is_language(&windows().join(r"System32\en-US")) && !is_language(&windows().join(r"System32\drivers")));
    }
}
