//! How Windows shares out the processor, what it does when it crashes, what it asks for, and the points it can go back
//! to, instead of the Control Panel's "System Properties" and `msconfig`.

use super::ask;
use crate::admin::{number, quietly, set_number, write_number, write_text};
use crate::dates;
use crate::rows::{Group, Row};
use crate::wmi::{Directory, Thing};
use kit::registry::{lines, MACHINE};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::System::Registry::{RegSetKeyValueW, REG_MULTI_SZ};
use windows::Win32::System::Variant::VARIANT;

const PAGING: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
const PERMISSION: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const POINTS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore";
const REMOTE: &str = r"SYSTEM\CurrentControlSet\Control\Terminal Server";
/// The words Windows' firewall has for the rules of the remote desktop, in every language.
const REMOTE_RULES: &str = "@FirewallAPI.dll,-28752";
/// Where the entry for starting safely is remembered.
const OWN: &str = r"SOFTWARE\K Suite";
const SAFE_START: &str = "SafeStart";
const LIST: &str = "restore points.txt";

/// How long each program may use the processor before the next one gets it, and whether the front one gets more.
const SHARES: [(&str, u32); 2] = [("The program in front", 38), ("Everything alike", 24)];
const DUMPS: [(&str, u32); 5] = [("Nothing", 0), ("A few lines", 3), ("What Windows was doing", 2), ("As much as is useful", 7), ("Everything in memory", 1)];
/// What to ask, and whether the screen goes dark for it.
const QUESTIONS: [(&str, [u32; 2]); 4] = [("Always", [2, 1]), ("When a program changes it", [5, 1]), ("The same, without a dark screen", [5, 0]), ("Never", [0, 0])];
const SIZES: [(&str, &str); 6] = [("As Windows sees fit", ""), ("None", "none"), ("8 GB", "8"), ("16 GB", "16"), ("32 GB", "32"), ("64 GB", "64")];

/// Something was changed that only counts after a restart.
static WAITS: AtomicBool = AtomicBool::new(false);

pub fn read() -> Vec<Group> {
    let mut groups = vec![
        Group::new("Speed", vec![
            choice("\u{E950}", "The processor works for", &SHARES, "processor share"),
            page_file(),
        ]),
        Group::new("When Windows crashes", vec![
            Row::switch("\u{E72C}", "Start again by itself", number("restart after crash") != Some(0), |on| set_number("restart after crash", on as u32)),
            choice("\u{E74E}", "Keep for finding out why", &DUMPS, "crash dump").note("Written to the Windows folder"),
        ]),
        Group::new("Permission", vec![permission()]),
        Group::new("From another PC", remote()),
        Group::new("Points to go back to", points()),
        Group::new("When something is wrong", vec![
            Row::careful("\u{E90F}", "Start safely", "Restart", || ask(&["start safely", "minimal"])).note("Only with what Windows needs, and only once. If the drive is encrypted, Windows asks for its recovery key"),
            Row::careful("\u{E90F}", "Start safely, with internet", "Restart", || ask(&["start safely", "network"])),
        ]),
    ];
    if WAITS.load(Relaxed) {
        groups.insert(0, Group::new("", vec![Row::value("\u{E777}", "Restart the PC to finish", "").note("What you changed only counts after that")]));
    }
    groups
}

/// One of several numbers. One that nobody here knows is shown and stays until something else is chosen.
fn choice(glyph: &'static str, title: &str, all: &'static [(&str, u32)], name: &'static str) -> Row {
    let now = number(name);
    let known = all.iter().position(|(_, value)| Some(*value) == now);
    let mut names: Vec<String> = all.iter().map(|(name, _)| name.to_string()).collect();
    names.extend(known.is_none().then(|| "Something of its own".to_string()));
    Row::pick(glyph, title, names, known.unwrap_or(all.len()), move |i| if let Some((_, value)) = all.get(i) {
        set_number(name, *value);
    })
}

/// How large the page file is: nothing if Windows decides, otherwise in gigabytes or words.
fn page_size(files: &[String]) -> Option<String> {
    let Some(first) = files.first() else { return Some("none".into()) };
    let sizes: Vec<u64> = first.rsplit(' ').take(2).filter_map(|size| size.parse().ok()).collect();
    match sizes[..] {
        [_, _] if files.len() > 1 => None,
        [0, 0] | [] => Some(String::new()),
        [most, least] if most == least && most % 1024 == 0 => Some((most / 1024).to_string()),
        _ => None,
    }
}

fn page_file() -> Row {
    let now = page_size(&lines(MACHINE, PAGING, "PagingFiles"));
    let mut sizes: Vec<(String, String)> = SIZES.map(|(name, size)| (name.to_string(), size.to_string())).to_vec();
    if !sizes.iter().any(|(_, size)| Some(size) == now.as_ref()) {
        sizes.push((now.as_ref().map_or("Something of its own".into(), |size| format!("{size} GB")), now.clone().unwrap_or("?".into())));
    }
    let chosen = sizes.iter().position(|(_, size)| *size == now.clone().unwrap_or("?".into())).unwrap_or(0);
    let (names, sizes): (Vec<String>, Vec<String>) = sizes.into_iter().unzip();
    Row::pick("\u{E964}", "Memory on the drive", names, chosen, move |i| if i != chosen {
        ask(&["page file", &sizes[i]]);
        WAITS.store(true, Relaxed);
    }).note("Used when the real memory is full. Some games don't start without it")
}

/// This runs with administrator rights.
pub fn set_page_file(size: &str) -> bool {
    let drive = std::env::var("SystemDrive").unwrap_or("C:".into());
    let line = match (size, size.parse::<u64>()) {
        ("", _) => r"?:\pagefile.sys".to_string(),
        ("none", _) => String::new(),
        (_, Ok(giga)) if (1..=512).contains(&giga) => format!(r"{drive}\pagefile.sys {0} {0}", giga * 1024),
        _ => return false,
    };
    let units: Vec<u16> = line.encode_utf16().chain([0, 0]).collect();
    unsafe { RegSetKeyValueW(MACHINE, &HSTRING::from(PAGING), w!("PagingFiles"), REG_MULTI_SZ.0, Some(units.as_ptr().cast()), size_of_val(&units[..]) as u32) }.is_ok()
}

fn permission() -> Row {
    let read = |name| kit::registry::number(MACHINE, PERMISSION, name);
    let now = [read("ConsentPromptBehaviorAdmin").unwrap_or(5), read("PromptOnSecureDesktop").unwrap_or(1)];
    let known = QUESTIONS.iter().position(|(_, values)| *values == now);
    let mut names: Vec<String> = QUESTIONS.map(|(name, _)| name.into()).to_vec();
    names.extend(known.is_none().then(|| "Something of its own".into()));
    Row::pick("\u{EA18}", "Ask before Windows is changed", names, known.unwrap_or(QUESTIONS.len()), |i| if i < QUESTIONS.len() {
        ask(&["permission", &i.to_string()]);
    }).note("\"Never\" lets every program that you start do whatever it wants")
}

pub fn set_permission(which: &str) -> bool {
    let Some((_, [question, dark])) = which.parse::<usize>().ok().and_then(|i| QUESTIONS.get(i)) else { return false };
    write_number(PERMISSION, "ConsentPromptBehaviorAdmin", *question) && write_number(PERMISSION, "PromptOnSecureDesktop", *dark)
}

fn remote() -> Vec<Row> {
    // The Home edition can only connect to others.
    let can_be_used = kit::registry::text(MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "EditionID").is_some_and(|edition| !edition.starts_with("Core"));
    let is_on = kit::registry::number(MACHINE, REMOTE, "fDenyTSConnections") == Some(0);
    let mut rows = Vec::new();
    if can_be_used {
        rows.push(Row::switch("\u{E8AF}", "Use this PC from another one", is_on, |on| ask(&["remote desktop", if on { "on" } else { "off" }])).note("Remote desktop. Only for people with a password on this PC"));
    }
    rows.push(Row::switch("\u{E8F2}", "Let somebody help you", number("remote help") == Some(1), |on| set_number("remote help", on as u32)).note("They see your screen only after you have invited them"));
    rows
}

pub fn set_remote_desktop(what: &str) -> bool {
    let is_on = match what {
        "on" => true,
        "off" => false,
        _ => return false,
    };
    let done = write_number(REMOTE, "fDenyTSConnections", !is_on as u32);
    // Nobody may get in before they have signed in.
    let is_safe = !is_on || write_number(&format!(r"{REMOTE}\WinStations\RDP-Tcp"), "UserAuthentication", 1);
    // Without Windows' firewall there is nothing to open.
    quietly("netsh.exe", &["advfirewall", "firewall", "set", "rule", &format!("group={REMOTE_RULES}"), "new", if is_on { "enable=yes" } else { "enable=no" }]);
    done && is_safe
}

fn list() -> PathBuf {
    kit::settings::folder().join(LIST)
}

fn points() -> Vec<Row> {
    let is_on = kit::registry::number(MACHINE, POINTS, "RPSessionInterval") == Some(1);
    let mut rows = vec![Row::switch("\u{E81C}", "Keep them", is_on, |on| ask(&["points", if on { "on" } else { "off" }])).note("Windows makes one before updates. Your own files are not part of them")];
    if !is_on {
        return rows;
    }
    rows.push(Row::button("\u{E710}", "Make one now", "Make it", || ask(&["points", "make"])).note("Takes a moment"));
    let Ok(all) = std::fs::read_to_string(list()) else {
        rows.push(Row::button("\u{E8FD}", "The ones there are", "Show", || ask(&["list points", &list().to_string_lossy()])).note("Only administrators may see them"));
        return rows;
    };
    // They are only right for a moment.
    let _ = std::fs::remove_file(list());
    let known: Vec<Row> = all.lines().rev().filter_map(|line| {
        let (id, rest) = line.split_once('\t')?;
        let (time, name) = rest.split_once('\t')?;
        let id = id.to_string();
        let parts = dates::here(time.parse().ok()?);
        Some(Row::careful("\u{E81C}", name, "Go back", move || ask(&["points", &id])).note(format!("{} {:02}:{:02}. Restarts the PC", dates::date(&parts, None), parts.wHour, parts.wMinute)))
    }).collect();
    rows.extend(if known.is_empty() { vec![Row::value("\u{E81C}", "There are none yet", "")] } else { known });
    rows
}

fn restore() -> Result<(Directory, Thing)> {
    let directory = Directory::open(r"root\default")?;
    let kind = directory.kind("SystemRestore")?;
    Ok((directory, kind))
}

/// These run with administrator rights.
pub fn set_points(what: &str) -> Result<()> {
    /// Kinds that Windows gives a point: made by hand, and the beginning of a change.
    const BY_HAND: i32 = 7;
    const BEGINS: i32 = 100;
    let (directory, points) = restore()?;
    let drive = || VARIANT::from(format!(r"{}\", std::env::var("SystemDrive").unwrap_or("C:".into())).as_str());
    match what {
        "on" => directory.have(&points, "Enable", &[("Drive", drive()), ("WaitTillEnabled", VARIANT::from(true))])?,
        "off" => directory.have(&points, "Disable", &[("Drive", drive())])?,
        "make" => {
            // Otherwise Windows makes only one a day, and says nothing.
            write_number(POINTS, "SystemRestorePointCreationFrequency", 0);
            directory.have(&points, "CreateRestorePoint", &[("Description", VARIANT::from("Made by you")), ("RestorePointType", VARIANT::from(BY_HAND)), ("EventType", VARIANT::from(BEGINS))])?
        }
        number => {
            let number: i32 = number.parse().map_err(|_| Error::empty())?;
            directory.have(&points, "Restore", &[("SequenceNumber", VARIANT::from(number))])?;
            quietly("shutdown.exe", &["/r", "/t", "0"]);
            return Ok(());
        }
    };
    Ok(())
}

pub fn list_points(to: &str) -> Result<()> {
    if Path::new(to).file_name().is_none_or(|name| name != LIST) {
        return Err(Error::empty());
    }
    let (directory, _) = restore()?;
    let line = |point: &Thing| Some(format!("{}\t{}\t{}\n", point.number("SequenceNumber"), time(&point.text("CreationTime"))?, point.text("Description")));
    let all: String = directory.find("SELECT * FROM SystemRestore")?.iter().filter_map(line).collect();
    std::fs::write(to, all).map_err(|_| Error::empty())
}

/// Windows' directory writes times as `20261229045500.000000-000`.
fn time(text: &str) -> Option<u64> {
    let part = |from: usize, to: usize| text.get(from..to);
    dates::read_stamp(&[part(0, 4)?, part(4, 6)?, part(6, 8)?, part(8, 10)?, part(10, 12)?, part(12, 14)?].join("-"))
}

/// Windows starts from a copy of its own entry, and only once. Whatever happens there, the start after it is a normal one.
pub fn start_safely(how: &str) -> bool {
    if !["minimal", "network"].contains(&how) {
        return false;
    }
    if let Some(old) = kit::registry::text(MACHINE, OWN, SAFE_START) {
        quietly("bcdedit.exe", &["/delete", &old]);
    }
    let Some(new) = copy_entry() else { return false };
    let is_ready = write_text(OWN, SAFE_START, &new)
        && quietly("bcdedit.exe", &["/displayorder", &new, "/remove"])
        && quietly("bcdedit.exe", &["/set", &new, "safeboot", how])
        && quietly("bcdedit.exe", &["/bootsequence", &new]);
    is_ready && quietly("shutdown.exe", &["/r", "/t", "0"])
}

/// Copies the entry that Windows was started with, and returns the number of the copy.
fn copy_entry() -> Option<String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let answer = std::process::Command::new("bcdedit.exe").args(["/copy", "{current}", "/d", "Windows, started safely"]).creation_flags(NO_WINDOW).output().ok()?;
    entry(&String::from_utf8_lossy(&answer.stdout))
}

/// The number between braces, whatever language the words around it are in.
fn entry(words: &str) -> Option<String> {
    let from = words.find('{')?;
    let number = &words[from..from + words[from..].find('}')? + 1];
    (number.len() == 38 && number[1..37].chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then(|| number.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_files_are_understood() {
        let size = |files: &[&str]| page_size(&files.iter().map(|file| file.to_string()).collect::<Vec<_>>());
        assert_eq!(size(&[r"?:\pagefile.sys"]).as_deref(), Some(""));
        assert_eq!(size(&[r"c:\pagefile.sys 0 0"]).as_deref(), Some(""));
        assert_eq!(size(&[r"c:\pagefile.sys 49152 49152"]).as_deref(), Some("48"));
        assert_eq!(size(&[]).as_deref(), Some("none"));
        assert_eq!((size(&[r"c:\pagefile.sys 800 4096"]), size(&[r"c:\pagefile.sys 1024 1024", r"d:\pagefile.sys 1024 1024"])), (None, None));
    }

    #[test]
    fn the_new_entry_is_read_in_every_language() {
        assert_eq!(entry("Der Eintrag wurde erfolgreich in {0ce4991b-e6b3-4b16-b23c-5e0d9250e5d9} kopiert.\r\n").as_deref(), Some("{0ce4991b-e6b3-4b16-b23c-5e0d9250e5d9}"));
        assert!(entry("{current}").is_none() && entry("Access is denied.").is_none() && entry("{").is_none());
    }

    #[test]
    fn only_what_is_listed_is_done() {
        assert!(!set_page_file("0") && !set_page_file("all") && !set_permission("9") && !set_permission("") && !set_remote_desktop("maybe") && !start_safely("now"));
        assert!(list_points(r"C:\Windows\win.ini").is_err());
        assert!(time("20261229045500.000000-000") > time("20261229045459.000000-000") && time("soon").is_none());
    }
}
