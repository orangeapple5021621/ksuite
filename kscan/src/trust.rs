//! Whose signature a file carries, and whether it still holds. Files of Windows are mostly signed in a list
//! of their own instead of in the file. Nothing is asked over the internet for this.

use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Cryptography::Catalog::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Security::WinTrust::*;
use windows::Win32::Storage::FileSystem::*;

#[derive(Clone, PartialEq, Debug)]
pub enum Trust {
    Signed(String),
    Unsigned,
    /// Signed, but changed since.
    Broken,
    /// Signed by somebody that nobody vouches for, or whose word does not count any more.
    Doubtful,
}

pub fn of(path: &Path) -> Trust {
    let name = HSTRING::from(path.as_os_str());
    let mut file = WINTRUST_FILE_INFO { cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(name.as_ptr()), ..Default::default() };
    match check(WTD_CHOICE_FILE, WINTRUST_DATA_0 { pFile: &mut file }) {
        Ok(who) => Trust::Signed(who),
        Err(TRUST_E_BAD_DIGEST) => Trust::Broken,
        Err(TRUST_E_NOSIGNATURE | TRUST_E_SUBJECT_FORM_UNKNOWN | TRUST_E_PROVIDER_UNKNOWN) => in_a_list(&name).map_or(Trust::Unsigned, Trust::Signed),
        Err(CRYPT_E_FILE_ERROR) => Trust::Unsigned,
        Err(_) => Trust::Doubtful,
    }
}

fn check(kind: WINTRUST_DATA_UNION_CHOICE, what: WINTRUST_DATA_0) -> std::result::Result<String, HRESULT> {
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: kind,
        Anonymous: what,
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut how = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    unsafe {
        let answer = WinVerifyTrust(HWND(INVALID_HANDLE_VALUE.0), &mut how, (&raw mut data).cast());
        let who = signer(data.hWVTStateData);
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(HWND(INVALID_HANDLE_VALUE.0), &mut how, (&raw mut data).cast());
        if answer == 0 { Ok(who.unwrap_or_default()) } else { Err(HRESULT(answer)) }
    }
}

unsafe fn signer(state: HANDLE) -> Option<String> {
    let provider = WTHelperProvDataFromStateData(state);
    let signer = (!provider.is_null()).then(|| WTHelperGetProvSignerFromChain(provider, 0, false, 0)).filter(|signer| !signer.is_null())?;
    let certificate = WTHelperGetProvCertFromChain(signer, 0);
    let context = (!certificate.is_null()).then(|| (*certificate).pCert)?;
    let mut name = [0u16; 256];
    let length = CertGetNameStringW(context, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut name)) as usize;
    Some(String::from_utf16_lossy(&name[..length.saturating_sub(1)]))
}

fn in_a_list(name: &HSTRING) -> Option<String> {
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let file = Owned::new(CreateFileW(name, GENERIC_READ.0, share, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).ok()?);
        let (mut admin, mut size, mut hash) = (0isize, 64u32, [0u8; 64]);
        CryptCATAdminAcquireContext2(&mut admin, None, w!("SHA256"), None, None).ok()?;
        let found = (|| {
            CryptCATAdminCalcHashFromFileHandle2(admin, *file, &mut size, Some(hash.as_mut_ptr()), None).ok()?;
            let hash = &hash[..size as usize];
            let list = Some(CryptCATAdminEnumCatalogFromHash(admin, hash, None, None)).filter(|list| *list != 0)?;
            let mut about = CATALOG_INFO { cbStruct: size_of::<CATALOG_INFO>() as u32, ..Default::default() };
            let is_known = CryptCATCatalogInfoFromContext(list, &mut about, 0).is_ok();
            let _ = CryptCATAdminReleaseCatalogContext(admin, list, 0);
            let tag = HSTRING::from(hash.iter().map(|byte| format!("{byte:02X}")).collect::<String>());
            let mut what = WINTRUST_CATALOG_INFO {
                cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
                pcwszCatalogFilePath: PCWSTR(about.wszCatalogFile.as_ptr()),
                pcwszMemberTag: PCWSTR(tag.as_ptr()),
                pcwszMemberFilePath: PCWSTR(name.as_ptr()),
                hMemberFile: *file,
                pbCalculatedFileHash: hash.as_ptr() as *mut u8,
                cbCalculatedFileHash: hash.len() as u32,
                hCatAdmin: admin,
                ..Default::default()
            };
            is_known.then(|| check(WTD_CHOICE_CATALOG, WINTRUST_DATA_0 { pCatalog: &mut what }).ok()).flatten()
        })();
        let _ = CryptCATAdminReleaseContext(admin, 0);
        found
    }
}

pub fn fingerprint(data: &[u8]) -> String {
    let mut print = [0u8; 32];
    let _ = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut print) };
    print.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_is_signed_and_changes_are_noticed() {
        assert!(matches!(of(Path::new(r"C:\Windows\System32\hostname.exe")), Trust::Signed(who) if who.contains("Microsoft")));
        assert!(matches!(of(Path::new(r"C:\Windows\explorer.exe")), Trust::Signed(who) if who.contains("Microsoft")));
        let own = std::env::current_exe().unwrap();
        assert_eq!(of(&own), Trust::Unsigned);
        let mut changed = std::fs::read(r"C:\Windows\System32\svchost.exe").unwrap();
        let middle = changed.len() / 2;
        changed[middle] ^= 1;
        let file = std::env::temp_dir().join(format!("kscan changed {}.exe", std::process::id()));
        std::fs::write(&file, changed).unwrap();
        assert_eq!(of(&file), Trust::Broken);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn fingerprints_are_the_usual_ones() {
        assert_eq!(fingerprint(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
