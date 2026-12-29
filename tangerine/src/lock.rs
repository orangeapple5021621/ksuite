//! Every page runs in a process that may do nothing by itself. With this it is locked in twice: Windows then also
//! treats it like an app from its store, without network and without files. Such an app may not even read the program
//! it is made of unless that is allowed, and would end at once, so the second lock is only used where that is certain.

use crate::program_folder;
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;

/// Every program that is locked in this way.
const ALL: PCWSTR = w!("S-1-15-2-1");
/// Only pages. The engine always calls them so.
const PAGES: PCWSTR = w!("S-1-15-2-3251537155-1984446955-2931258699-841473695-1938553385-924012148-129201922");
const READ_AND_RUN: u32 = 0x0012_00a9;
const READ: u32 = 0x0012_0089;
/// Whether pages can be locked in twice.
pub fn is_ready() -> bool {
    let folder = program_folder();
    // No page starts without one of these.
    let closed = || [folder.clone(), folder.join("locales")].into_iter().flat_map(everything_in).filter(|path| !may(path, ALL, READ_AND_RUN));
    if closed().next().is_none() {
        return folder.join("libcef.dll").is_file();
    }
    allow(&folder, ALL, READ_AND_RUN);
    // Some files don't follow their folder.
    closed().for_each(|path| _ = allow(&path, ALL, READ_AND_RUN));
    closed().next().is_none()
}

/// Lets pages read what the shield knows.
pub fn open_to_pages(folder: &Path) {
    if !may(folder, PAGES, READ) {
        allow(folder, PAGES, READ);
    }
}

fn everything_in(folder: PathBuf) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path())
}

struct Who(PSID);

impl Who {
    fn new(name: PCWSTR) -> Option<Self> {
        let mut who = PSID::default();
        unsafe { ConvertStringSidToSidW(name, &mut who) }.ok().map(|()| Self(who))
    }
}

impl Drop for Who {
    fn drop(&mut self) {
        unsafe { LocalFree(Some(HLOCAL(self.0 .0))) };
    }
}

/// Calls `act` with who may do what with `path`.
fn with_rights<T>(path: &Path, act: impl FnOnce(*mut ACL) -> Option<T>) -> Option<T> {
    let (mut rights, mut whole) = (std::ptr::null_mut(), PSECURITY_DESCRIPTOR::default());
    let found = unsafe { GetNamedSecurityInfoW(&HSTRING::from(path), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, None, None, Some(&mut rights), None, &mut whole) };
    let result = found.is_ok().then(|| act(rights)).flatten();
    unsafe { LocalFree(Some(HLOCAL(whole.0))) };
    result
}

fn may(path: &Path, who: PCWSTR, what: u32) -> bool {
    const ALLOWS: u8 = 0;
    let Some(who) = Who::new(who) else { return false };
    let is_named = with_rights(path, |rights| unsafe {
        let count = rights.as_ref()?.AceCount as u32;
        Some((0..count).any(|at| {
            let mut entry = std::ptr::null_mut();
            if GetAce(rights, at, &mut entry).is_err() {
                return false;
            }
            let entry = &*(entry as *const ACCESS_ALLOWED_ACE);
            entry.Header.AceType == ALLOWS && entry.Mask & what == what && EqualSid(PSID(&entry.SidStart as *const u32 as *mut _), who.0).is_ok()
        }))
    });
    is_named == Some(true)
}

/// Everything that lies in a folder follows, now and later.
fn allow(path: &Path, who: PCWSTR, what: u32) -> bool {
    let Some(who) = Who::new(who) else { return false };
    let done = with_rights(path, |rights| unsafe {
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: what,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: if path.is_dir() { SUB_CONTAINERS_AND_OBJECTS_INHERIT } else { NO_INHERITANCE },
            Trustee: TRUSTEE_W { TrusteeForm: TRUSTEE_IS_SID, ptstrName: windows::core::PWSTR(who.0 .0.cast()), ..Default::default() },
        };
        let mut new = std::ptr::null_mut();
        SetEntriesInAclW(Some(&[entry]), Some(rights), &mut new).ok().ok()?;
        let set = SetNamedSecurityInfoW(&HSTRING::from(path), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, None, None, Some(new), None);
        LocalFree(Some(HLOCAL(new.cast())));
        set.ok().ok()
    });
    done.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_in_an_opened_folder_can_be_read_by_pages_only() {
        let folder = std::env::temp_dir().join(format!("tangerine lock {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (early, late) = (folder.join("early"), folder.join("late"));
        std::fs::write(&early, "a").unwrap();
        assert!(!may(&early, PAGES, READ));
        open_to_pages(&folder);
        std::fs::write(&late, "b").unwrap();
        for file in [&folder, &early, &late] {
            assert!(may(file, PAGES, READ) && !may(file, PAGES, READ_AND_RUN) && !may(file, ALL, READ), "{}", file.display());
        }
        assert_eq!(std::fs::read_to_string(&early).unwrap(), "a", "the owner keeps every right");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
