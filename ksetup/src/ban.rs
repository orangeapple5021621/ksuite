//! Forbids one user to run a program of Windows. Its packaged system apps can neither be uninstalled nor
//! redirected, and this leaves the file itself and everyone else on the PC alone.

use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::SystemServices::ACCESS_DENIED_ACE_TYPE;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Memory that Windows hands out and wants back.
struct Lent(*mut std::ffi::c_void);

impl Drop for Lent {
    fn drop(&mut self) {
        let _ = unsafe { LocalFree(Some(HLOCAL(self.0))) };
    }
}

unsafe fn id_of(user: &str) -> Result<(PSID, Lent)> {
    let mut id = PSID::default();
    ConvertStringSidToSidW(&HSTRING::from(user), &mut id)?;
    Ok((id, Lent(id.0)))
}

/// The user this program runs for.
pub fn own_user() -> Result<String> {
    unsafe {
        let mut token = Owned::new(HANDLE::default());
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut *token)?;
        let (mut buffer, mut size) = ([0u64; 32], 0);
        GetTokenInformation(*token, TokenUser, Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32, &mut size)?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text)?;
        let _lent = Lent(text.0.cast());
        Ok(text.to_string()?)
    }
}

/// Switches on a right that administrators have but do not use by default.
unsafe fn claim(right: PCWSTR) -> Result<()> {
    let mut token = Owned::new(HANDLE::default());
    OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut *token)?;
    let mut wanted = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
    wanted.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
    LookupPrivilegeValueW(None, right, &mut wanted.Privileges[0].Luid)?;
    AdjustTokenPrivileges(*token, false, Some(&wanted), 0, None, None)?;
    GetLastError().ok()
}

/// Lets administrators change what belongs to Windows, without taking it over.
pub fn claim_backup_rights() -> Result<()> {
    unsafe { claim(SE_RESTORE_NAME).and_then(|()| claim(SE_BACKUP_NAME)) }
}

/// The rules of a file, and the memory they live in.
unsafe fn rules(file: &Path) -> Result<(*mut ACL, Lent)> {
    let (mut rules, mut all) = (std::ptr::null_mut(), PSECURITY_DESCRIPTOR::default());
    let status = GetNamedSecurityInfoW(&HSTRING::from(file.as_os_str()), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, None, None, Some(&mut rules), None, &mut all);
    status.ok()?;
    Ok((rules, Lent(all.0)))
}

/// The numbers of the rules that forbid this user to run the file.
unsafe fn bans(rules: *mut ACL, id: PSID) -> Vec<u32> {
    let is_ban = |at: &u32| {
        let mut rule = std::ptr::null_mut();
        if GetAce(rules, *at, &mut rule).is_err() || (*rule.cast::<ACE_HEADER>()).AceType != ACCESS_DENIED_ACE_TYPE as u8 {
            return false;
        }
        let rule = rule.cast::<ACCESS_DENIED_ACE>();
        (*rule).Mask & FILE_EXECUTE.0 != 0 && EqualSid(PSID((&raw mut (*rule).SidStart).cast()), id).is_ok()
    };
    if rules.is_null() { Vec::new() } else { (0..(*rules).AceCount as u32).filter(is_ban).collect() }
}

pub fn is_set(file: &Path, user: &str) -> bool {
    unsafe {
        let (Ok((id, _id)), Ok((rules, _rules))) = (id_of(user), rules(file)) else { return false };
        !bans(rules, id).is_empty()
    }
}

pub fn set(file: &Path, user: &str, on: bool) -> Result<()> {
    unsafe {
        claim_backup_rights()?;
        let (id, _id) = id_of(user)?;
        let (old, _old) = rules(file)?;
        bans(old, id).iter().rev().for_each(|at| _ = DeleteAce(old, *at));
        let mut new = old;
        let mut _new = None;
        if on {
            let rule = EXPLICIT_ACCESS_W {
                grfAccessPermissions: FILE_EXECUTE.0,
                grfAccessMode: DENY_ACCESS,
                grfInheritance: NO_INHERITANCE,
                Trustee: TRUSTEE_W { TrusteeForm: TRUSTEE_IS_SID, TrusteeType: TRUSTEE_IS_UNKNOWN, ptstrName: PWSTR(id.0.cast()), ..Default::default() },
            };
            SetEntriesInAclW(Some(&[rule]), Some(old), &mut new).ok()?;
            _new = Some(Lent(new.cast()));
        }
        let rights = READ_CONTROL.0 | WRITE_DAC.0;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let open = Owned::new(CreateFileW(&HSTRING::from(file.as_os_str()), rights, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None)?);
        // The file goes on taking over the rules of its folder, or not doing that.
        let (mut control, mut revision) = (0, 0);
        GetSecurityDescriptorControl(PSECURITY_DESCRIPTOR(_old.0), &mut control, &mut revision)?;
        let inherits = if control & SE_DACL_PROTECTED.0 != 0 { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
        SetSecurityInfo(*open, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | inherits, None, None, Some(new), None).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_banned_program_does_not_start() {
        let file = std::env::temp_dir().join(format!("ksetup ban {}.exe", std::process::id()));
        std::fs::copy(r"C:\Windows\System32\hostname.exe", &file).unwrap();
        let (user, runs) = (own_user().unwrap(), || std::process::Command::new(&file).output().is_ok());
        assert!(runs() && !is_set(&file, &user));
        // Without administrator rights the first step fails, so there is nothing more to see.
        if set(&file, &user, true).is_ok() {
            assert!(!runs() && is_set(&file, &user));
            set(&file, &user, false).unwrap();
            assert!(runs() && !is_set(&file, &user));
        }
        std::fs::remove_file(file).unwrap();
    }
}
