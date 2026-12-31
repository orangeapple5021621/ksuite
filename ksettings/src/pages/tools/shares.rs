//! Folders that other PCs in the network can open, instead of `fsmgmt.msc`.

use super::{ask, services, List};
use crate::picker;
use crate::rows::{Group, Row};
use crate::wmi::Directory;
use std::path::Path;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::PSECURITY_DESCRIPTOR;
use windows::Win32::Storage::FileSystem::{NetShareAdd, NetShareDel, SHARE_INFO_502, STYPE_DISKTREE};

const SERVICE: &str = "LanmanServer";
/// What Windows does not allow in a name.
const FORBIDDEN: &str = "\\/[]:|<>+=;,*?\"";
/// Everybody who has a name and password on this PC may read, or also write. What a file allows still counts.
const READS: &str = "D:(A;;0x1200a9;;;AU)";
const WRITES: &str = "D:(A;;0x1301bf;;;AU)";

static LIST: List = List::new();
/// The folder that is to be shared, until its name is settled.
static CHOSEN: Mutex<String> = Mutex::new(String::new());

/// Offers to share this folder.
pub fn choose(folder: &str) {
    folder.clone_into(&mut CHOSEN.lock().unwrap());
}

pub fn read() -> Vec<Group> {
    if !services::is_running(SERVICE) {
        return vec![Group::new("", vec![Row::button("\u{E8F7}", "Sharing is switched off", "Switch on", || ask(&["service", SERVICE, "on"])).note("Nobody else can open anything on this PC")])];
    }
    let all = Directory::open(r"root\cimv2").and_then(|directory| directory.find("SELECT Name, Path, Description, Type FROM Win32_Share")).unwrap_or_default();
    let (own, hidden): (Vec<_>, Vec<_>) = all.iter().partition(|share| !share.text("Name").ends_with('$'));
    let pc = std::env::var("COMPUTERNAME").unwrap_or_default();
    let mut rows: Vec<Row> = own.iter().flat_map(|share| {
        let (name, path) = (share.text("Name"), share.text("Path"));
        LIST.entry(&name, "\u{E8F7}", name.clone(), path.clone(), || {
            let (address, gone) = (format!(r"\\{pc}\{name}"), name.clone());
            let mut rows = vec![
                Row::button("", "Its address in the network", "Copy", { let address = address.clone(); move || kit::input::copy(&address) }).note(address.clone()),
                Row::link("", "Open the folder", path.clone()),
            ];
            if share.number("Type") == 0 {
                rows.push(Row::careful("", "Share it no longer", "Stop", move || ask(&["share", "stop", &gone, ""])).note("The folder and its files stay"));
            }
            rows
        })
    }).collect();
    if rows.is_empty() {
        rows.push(Row::value("\u{E8F7}", "Nothing is shared", ""));
    }
    vec![
        Group::new("Shared", rows),
        Group::new("One more", draft()),
        Group::new("Shared by Windows with administrators", hidden.iter().map(|share| Row::value("\u{E72E}", share.text("Name"), share.text("Path"))).collect()),
    ]
}

fn draft() -> Vec<Row> {
    let folder = CHOSEN.lock().unwrap().clone();
    let choose = |label| Row::button("\u{E8B7}", "Folder", label, || if let Some(folder) = picker::folder() {
        *CHOSEN.lock().unwrap() = folder;
    });
    if folder.is_empty() {
        return vec![choose("Choose")];
    }
    let name: String = Path::new(&folder).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let share = |how: &'static str, folder: String, name: String| move || {
        ask(&["share", how, &name, &folder]);
        CHOSEN.lock().unwrap().clear();
    };
    vec![
        choose("Another").note(folder.clone()),
        Row::button("\u{E7B3}", "Others can open what is in it", "Share", share("read", folder.clone(), name.clone())).note(format!("It is called {name} there")),
        Row::button("\u{E70F}", "Others can also change what is in it", "Share", share("write", folder, name)).note("They need a name and a password that this PC knows"),
    ]
}

fn is_name(name: &str) -> bool {
    (1..=80).contains(&name.chars().count()) && !name.ends_with('$') && !name.chars().any(|c| c.is_control() || FORBIDDEN.contains(c))
}

/// This runs with administrator rights.
pub fn set(how: &str, name: &str, folder: &str) -> Result<()> {
    if !is_name(name) {
        return Err(Error::empty());
    }
    let mut name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let done = |code: u32| if code == 0 { Ok(()) } else { Err(Error::from_hresult(HRESULT::from_win32(code))) };
    let who = match how {
        "stop" => return done(unsafe { NetShareDel(None, PCWSTR(name.as_ptr()), None) }),
        "read" => READS,
        "write" => WRITES,
        _ => return Err(Error::empty()),
    };
    // The way here takes the last stroke of "D:\\" away.
    let folder = &if folder.ends_with(':') { format!("{folder}\\") } else { folder.to_string() };
    if !Path::new(folder).is_dir() || !Path::new(folder).is_absolute() {
        return Err(Error::empty());
    }
    let mut folder: Vec<u16> = folder.encode_utf16().chain([0]).collect();
    let mut rules = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(who), SDDL_REVISION_1, &mut rules, None)?;
        let rules = Owned::new(windows::Win32::Foundation::HLOCAL(rules.0));
        let share = SHARE_INFO_502 {
            shi502_netname: PWSTR(name.as_mut_ptr()),
            shi502_type: STYPE_DISKTREE,
            shi502_max_uses: u32::MAX,
            shi502_path: PWSTR(folder.as_mut_ptr()),
            shi502_security_descriptor: PSECURITY_DESCRIPTOR(rules.0),
            ..Default::default()
        };
        done(NetShareAdd(None, 502, (&raw const share).cast(), None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_folders_are_shared_under_usable_names() {
        assert!(is_name("My music") && !is_name("") && !is_name("C$") && !is_name("a/b") && !is_name(&"a".repeat(81)));
        assert!(set("read", "test", r"C:\no such folder").is_err() && set("read", "test", "Windows").is_err() && set("erase", "test", r"C:\Windows").is_err());
    }
}
