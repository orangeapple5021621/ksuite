//! Who may do what with a file or folder, and whose it is.

use super::{complain, work, MORE};
use crate::admin;
use crate::pages::tools::{hidden, people};
use crate::rows::Row;
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::{HANDLE, HLOCAL, LUID};
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const PERSON: &str = "\u{E77B}";
/// What one can be allowed, from the most to the least.
const LEVELS: [(&str, u32); 4] = [("Everything", 0x1F01FF), ("Read and change", 0x1301BF), ("Read and run", 0x1200A9), ("Only read", 0x120089)];
/// Not named here, but others may not do it for them either.
const NOTHING: usize = LEVELS.len();
/// Not even as part of a group that may.
const FORBIDDEN: usize = NOTHING + 1;

/// One entry in the list of rights, as Windows keeps it.
#[derive(Clone)]
struct Right {
    bytes: Vec<u8>,
    id: String,
    mask: u32,
    forbids: bool,
    /// It comes from the folder above.
    is_passed: bool,
    /// It counts only for what is in the folder.
    is_for_inside: bool,
}

struct Rights {
    owner: String,
    all: Vec<Right>,
    /// Nothing comes from the folder above.
    is_apart: bool,
}

/// One person or group and what they may do.
struct Person {
    id: String,
    level: Option<usize>,
    is_passed: bool,
}

pub fn rows(path: &Path) -> Vec<Row> {
    let file = path.to_path_buf();
    MORE.entry("rights", PERSON, "Who may do what", "The people on this PC and what they may do with it", move || match read(&file) {
        Ok(rights) => listed(&file, &rights),
        Err(_) => vec![owner(&file, None), Row::value("", "Only its owner can see who may do what", "")],
    })
}

fn listed(path: &Path, rights: &Rights) -> Vec<Row> {
    let mut rows = vec![owner(path, Some(&rights.owner))];
    for person in people_in(&rights.all) {
        let mut names: Vec<String> = LEVELS.iter().map(|(name, _)| name.to_string()).collect();
        names.extend(["Nothing".into(), "Forbidden".into()]);
        let chosen = person.level.unwrap_or(names.len());
        if person.level.is_none() {
            names.push("Something of its own".into());
        }
        let (path, id) = (path.to_path_buf(), person.id.clone());
        let row = Row::pick("", name_of(&person.id), names, chosen, move |level| if level <= FORBIDDEN {
            carry_out(&path, &id, level);
        });
        rows.push(if person.is_passed { row.note("As the folder above says") } else { row });
    }
    let own = path.to_path_buf();
    rows.push(Row::field("\u{E8FA}", "Somebody else", "", "A name on this PC", move |name| match unsafe { people::id_of(name) } {
        Ok(id) => carry_out(&own, &id, 2),
        Err(_) => complain("Nobody on this PC has that name"),
    }).note("They may read and run it first"));
    let own = path.to_path_buf();
    if rights.is_apart || rights.all.iter().any(|right| !right.is_passed) {
        rows.push(Row::careful("\u{E8B7}", "As the folder above says again", "Set back", move || {
            let own = own.clone();
            work("Working on it\u{2026}", move || outcome(follow(&own).is_ok() || admin::ask(&["rights follow", &own.to_string_lossy()])));
        }).note("Forgets all that was set here"));
    }
    rows
}

/// `id` is nothing where even that is hidden.
fn owner(path: &Path, id: Option<&str>) -> Row {
    const KEY: &str = "\u{E8D7}";
    let me = kit::program::own_user().unwrap_or_default();
    let name = id.map_or("Somebody else".into(), name_of);
    if id == Some(me.as_str()) {
        return Row::value(KEY, "Belongs to", name);
    }
    let own = path.to_path_buf();
    Row::careful(KEY, "Belongs to", "Make it yours", move || {
        let (own, me) = (own.clone(), me.clone());
        work("Working on it\u{2026}", move || outcome(admin::ask(&["owner", &own.to_string_lossy(), &me])));
    }).note(name)
}

fn outcome(worked: bool) -> String {
    if worked { String::new() } else { "That did not work, or it was not allowed".into() }
}

fn carry_out(path: &Path, id: &str, level: usize) {
    let (path, id) = (path.to_path_buf(), id.to_string());
    work("Working on it\u{2026}", move || outcome(set(&path, &id, level).is_ok() || admin::ask(&["rights", &path.to_string_lossy(), &id, &level.to_string()])));
}

/// This also runs with administrator rights, for files of others.
pub fn run(arguments: &[&str]) -> bool {
    match arguments {
        ["rights", path, id, level] => level.parse().is_ok_and(|level| level <= FORBIDDEN && set(Path::new(path), id, level).is_ok()),
        ["rights follow", path] => follow(Path::new(path)).is_ok(),
        ["owner", path, id] => take(Path::new(path), id).is_ok(),
        _ => false,
    }
}

fn people_in(all: &[Right]) -> Vec<Person> {
    let mut people: Vec<Person> = Vec::new();
    for right in all.iter().filter(|right| !right.is_for_inside) {
        if people.iter().any(|person| person.id == right.id) {
            continue;
        }
        let own: Vec<&Right> = all.iter().filter(|other| other.id == right.id && !other.is_for_inside).collect();
        let sum = |forbids: bool| own.iter().filter(|right| right.forbids == forbids).fold(0, |sum, right| sum | right.mask);
        let (allowed, forbidden) = (sum(false), sum(true));
        let level = match forbidden {
            0 => LEVELS.iter().position(|(_, mask)| *mask == allowed),
            _ => Some(FORBIDDEN).filter(|_| forbidden == LEVELS[0].1),
        };
        people.push(Person { id: right.id.clone(), level, is_passed: own.iter().all(|right| right.is_passed) });
    }
    // Windows moves an entry when it changes; here nobody should jump away under the hand.
    people.sort_by(|a, b| a.id.cmp(&b.id));
    people
}

fn read(path: &Path) -> Result<Rights> {
    let (mut owner, mut list, mut whole) = (PSID::default(), std::ptr::null_mut(), PSECURITY_DESCRIPTOR::default());
    unsafe {
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        GetNamedSecurityInfoW(&HSTRING::from(path), SE_FILE_OBJECT, what, Some(&mut owner), None, Some(&mut list), None, &mut whole).ok()?;
        let whole = Owned::new(HLOCAL(whole.0));
        let (mut control, mut version) = (0, 0);
        GetSecurityDescriptorControl(PSECURITY_DESCRIPTOR(whole.0), &mut control, &mut version)?;
        let count = list.as_ref().map_or(0, |list: &ACL| list.AceCount as u32);
        let all = (0..count).filter_map(|i| {
            let mut entry = std::ptr::null_mut();
            GetAce(list, i, &mut entry).ok()?;
            // Both kinds look alike. The others are for programs with rules of their own.
            let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
            let (kind, flags) = ((*entry).Header.AceType as u32, ACE_FLAGS((*entry).Header.AceFlags as u32));
            Some(Right {
                bytes: std::slice::from_raw_parts(entry.cast(), (*entry).Header.AceSize as usize).to_vec(),
                id: if kind <= ACCESS_DENIED_ACE_TYPE { text_of(PSID((&raw mut (*entry).SidStart).cast())).ok()? } else { String::new() },
                mask: plain((*entry).Mask),
                forbids: kind == ACCESS_DENIED_ACE_TYPE,
                is_passed: flags.contains(INHERITED_ACE),
                is_for_inside: flags.contains(INHERIT_ONLY_ACE) || kind > ACCESS_DENIED_ACE_TYPE,
            })
        }).collect();
        Ok(Rights { owner: text_of(owner)?, all, is_apart: control & SE_DACL_PROTECTED.0 != 0 })
    }
}

/// "Everything" may also be written in a short form.
fn plain(mask: u32) -> u32 {
    const SHORT: [(u32, u32); 4] = [(0x1000_0000, 0x1F01FF), (0x8000_0000, 0x120089), (0x4000_0000, 0x120116), (0x2000_0000, 0x1200A0)];
    SHORT.iter().fold(mask & 0x0FFF_FFFF, |sum, (short, long)| if mask & short != 0 { sum | long } else { sum })
}

/// What comes from the folder above can only be added to. To allow less, the file has to stand on its own.
fn set(path: &Path, id: &str, level: usize) -> Result<()> {
    let rights = read(path)?;
    let passed = rights.all.iter().filter(|right| right.is_passed && right.id == id).fold(0, |sum, right| sum | right.mask);
    let allowed = LEVELS.get(level).map_or(0, |(_, mask)| *mask);
    let is_apart = rights.is_apart || level != FORBIDDEN && passed & !allowed != 0;
    let mut kept: Vec<Right> = rights.all.into_iter().filter(|right| right.id != id && (is_apart || !right.is_passed)).collect();
    if level != NOTHING {
        kept.push(entry(id, if level == FORBIDDEN { LEVELS[0].1 } else { allowed }, level == FORBIDDEN, path.is_dir())?);
    }
    write(path, kept, is_apart)
}

fn follow(path: &Path) -> Result<()> {
    write(path, Vec::new(), false)
}

fn entry(id: &str, mask: u32, forbids: bool, is_folder: bool) -> Result<Right> {
    let person = Id::of(id)?;
    let long = unsafe { GetLengthSid(person.0) } as usize;
    let size = 8 + long;
    let flags = if is_folder { (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE).0 as u8 } else { 0 };
    let kind = if forbids { ACCESS_DENIED_ACE_TYPE } else { ACCESS_ALLOWED_ACE_TYPE } as u8;
    let mut bytes = vec![kind, flags, size as u8, (size >> 8) as u8];
    bytes.extend(mask.to_le_bytes());
    bytes.extend(unsafe { std::slice::from_raw_parts(person.0.0.cast::<u8>(), long) });
    Ok(Right { bytes, id: id.into(), mask, forbids, is_passed: false, is_for_inside: false })
}

/// Windows wants what is forbidden to stand first, and passes the list on to what is in a folder.
fn write(path: &Path, mut all: Vec<Right>, is_apart: bool) -> Result<()> {
    all.sort_by_key(|right| !right.forbids);
    let long: usize = all.iter().map(|right| right.bytes.len()).sum::<usize>() + size_of::<ACL>();
    let mut memory = vec![0u32; long.div_ceil(4)];
    let list = memory.as_mut_ptr().cast::<ACL>();
    let apart = if is_apart { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
    unsafe {
        InitializeAcl(list, (memory.len() * 4) as u32, ACL_REVISION)?;
        for right in &mut all {
            right.bytes[1] &= !(INHERITED_ACE.0 as u8);
            AddAce(list, ACL_REVISION, u32::MAX, right.bytes.as_ptr().cast(), right.bytes.len() as u32)?;
        }
        SetNamedSecurityInfoW(&HSTRING::from(path), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | apart, None, None, Some(list), None).ok()
    }
}

/// Makes a file or a folder with all that is in it belong to somebody. Windows and its programs keep theirs.
fn take(path: &Path, id: &str) -> Result<()> {
    if path.is_dir() && !hidden::may_be_encrypted(path) {
        return Err(Error::empty());
    }
    let person = Id::of(id)?;
    [SE_TAKE_OWNERSHIP_NAME, SE_RESTORE_NAME, SE_BACKUP_NAME].into_iter().try_for_each(use_right)?;
    fn all(path: &Path, person: PSID) -> Result<()> {
        unsafe { SetNamedSecurityInfoW(&HSTRING::from(path), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, Some(person), None, None, None) }.ok()?;
        if path.symlink_metadata().is_ok_and(|about| about.is_dir()) {
            for entry in std::fs::read_dir(path)?.flatten() {
                all(&entry.path(), person)?;
            }
        }
        Ok(())
    }
    all(path, person.0)
}

fn use_right(name: PCWSTR) -> Result<()> {
    unsafe {
        let mut token = Owned::new(HANDLE::default());
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut *token)?;
        let mut number = LUID::default();
        LookupPrivilegeValueW(None, name, &mut number)?;
        let wanted = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: number, Attributes: SE_PRIVILEGE_ENABLED }] };
        AdjustTokenPrivileges(*token, false, Some(&wanted), 0, None, None)
    }
}

/// The number of a person or group as Windows keeps it.
struct Id(PSID);

impl Id {
    fn of(text: &str) -> Result<Self> {
        let mut id = PSID::default();
        unsafe { ConvertStringSidToSidW(&HSTRING::from(text), &mut id)? };
        Ok(Self(id))
    }
}

impl Drop for Id {
    fn drop(&mut self) {
        drop(unsafe { Owned::new(HLOCAL(self.0.0)) });
    }
}

unsafe fn text_of(id: PSID) -> Result<String> {
    let mut text = PWSTR::null();
    ConvertSidToStringSidW(id, &mut text)?;
    let _memory = Owned::new(HLOCAL(text.0.cast()));
    Ok(text.to_string()?)
}

/// The name of a person or group, or their number if they are gone.
fn name_of(id: &str) -> String {
    let find = || unsafe {
        let person = Id::of(id).ok()?;
        let (mut name, mut place, mut kind) = ([0; 256], [0; 256], SID_NAME_USE::default());
        let (mut long, mut wide) = (256, 256);
        LookupAccountSidW(None, person.0, Some(PWSTR(name.as_mut_ptr())), &mut long, Some(PWSTR(place.as_mut_ptr())), &mut wide, &mut kind).ok()?;
        Some(String::from_utf16_lossy(&name[..long as usize]))
    };
    find().filter(|name| !name.is_empty()).unwrap_or(id.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERYBODY: &str = "S-1-1-0";
    const USERS: &str = "S-1-5-32-545";

    #[test]
    fn rights_are_given_and_taken_back() {
        let folder = std::env::temp_dir().join(format!("ksettings rights {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.txt");
        std::fs::write(&file, "text").unwrap();
        let level = |path: &Path, id: &str| people_in(&read(path).unwrap().all).into_iter().find(|person| person.id == id).map(|person| (person.level, person.is_passed));
        assert_eq!(level(&file, EVERYBODY), None);
        set(&folder, EVERYBODY, 2).unwrap();
        assert_eq!((level(&folder, EVERYBODY), level(&file, EVERYBODY)), (Some((Some(2), false)), Some((Some(2), true))), "what is in it gets the same");
        // More is added; for less the file has to stand on its own.
        set(&file, EVERYBODY, 1).unwrap();
        assert!(level(&file, EVERYBODY).is_some_and(|(_, is_passed)| !is_passed) && !read(&file).unwrap().is_apart);
        set(&file, EVERYBODY, 3).unwrap();
        assert!(level(&file, EVERYBODY) == Some((Some(3), false)) && read(&file).unwrap().is_apart);
        set(&file, EVERYBODY, FORBIDDEN).unwrap();
        assert_eq!(level(&file, EVERYBODY), Some((Some(FORBIDDEN), false)));
        assert!(std::fs::read(&file).is_err());
        follow(&file).unwrap();
        assert!(level(&file, EVERYBODY) == Some((Some(2), true)) && std::fs::read(&file).is_ok());
        set(&folder, EVERYBODY, NOTHING).unwrap();
        assert_eq!((level(&folder, EVERYBODY), level(&file, EVERYBODY)), (None, None));
        assert!(name_of(EVERYBODY) != EVERYBODY && name_of(USERS) != USERS && name_of("S-1-5-21-1-2-3-4") == "S-1-5-21-1-2-3-4");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_belongs_to_windows_stays_with_it() {
        let windows = std::env::var("SystemRoot").unwrap();
        assert!(!run(&["owner", &windows, EVERYBODY]) && !run(&["owner", r"C:\Program Files", EVERYBODY]));
        assert!(!run(&["rights", r"C:\nothing here", EVERYBODY, "9"]) && !run(&["owner"]));
    }
}
