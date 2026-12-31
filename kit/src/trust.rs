//! Whether a file is what it should be: its fingerprint, and who signed it.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Security::WinTrust::*;

/// A SHA-256 that grows with what it is given.
pub struct Sum(Owned<BCRYPT_HASH_HANDLE>);

impl Sum {
    pub fn new() -> Option<Self> {
        let mut hash = BCRYPT_HASH_HANDLE::default();
        unsafe {
            BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0).ok().ok()?;
            Some(Self(Owned::new(hash)))
        }
    }

    pub fn add(&mut self, part: &[u8]) -> bool {
        unsafe { BCryptHashData(*self.0, part, 0) }.is_ok()
    }

    /// In small letters and numbers.
    pub fn end(self) -> Option<String> {
        let mut sum = [0; 32];
        unsafe { BCryptFinishHash(*self.0, &mut sum, 0) }.ok().ok()?;
        Some(sum.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

pub fn sum(bytes: &[u8]) -> Option<String> {
    let mut sum = Sum::new()?;
    sum.add(bytes).then(|| sum.end())?
}

pub fn sum_of(path: &Path) -> Option<String> {
    let (mut file, mut sum) = (File::open(path).ok()?, Sum::new()?);
    let mut part = vec![0; 1 << 20];
    loop {
        match file.read(&mut part).ok()? {
            0 => return sum.end(),
            read if !sum.add(&part[..read]) => return None,
            _ => {}
        }
    }
}

/// Has Windows check a file: its answer, and the name of whoever signed it. `list` is a catalogue and the name that
/// the file has in it.
pub fn signed(path: &Path, list: Option<(&PCWSTR, &PCWSTR)>) -> (HRESULT, String) {
    let name = HSTRING::from(path);
    let mut file = WINTRUST_FILE_INFO { cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(name.as_ptr()), ..Default::default() };
    let mut catalogue = WINTRUST_CATALOG_INFO { cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32, pcwszMemberFilePath: PCWSTR(name.as_ptr()), ..Default::default() };
    let mut wanted = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    if let Some((catalogue_file, tag)) = list {
        (catalogue.pcwszCatalogFilePath, catalogue.pcwszMemberTag) = (*catalogue_file, *tag);
        (wanted.dwUnionChoice, wanted.Anonymous) = (WTD_CHOICE_CATALOG, WINTRUST_DATA_0 { pCatalog: &mut catalogue });
    }
    let mut how = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    unsafe {
        let result = WinVerifyTrust(HWND::default(), &mut how, (&raw mut wanted).cast());
        let signer = signer_of(wanted.hWVTStateData).unwrap_or_default();
        wanted.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(HWND::default(), &mut how, (&raw mut wanted).cast());
        (HRESULT(result), signer)
    }
}

unsafe fn signer_of(state: HANDLE) -> Option<String> {
    let all = WTHelperProvDataFromStateData(state);
    let signer = (!all.is_null()).then(|| WTHelperGetProvSignerFromChain(all, 0, false, 0)).filter(|signer| !signer.is_null())?;
    let certificate = WTHelperGetProvCertFromChain(signer, 0).as_ref()?.pCert;
    let mut name = [0; 256];
    let long = CertGetNameStringW(certificate, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut name));
    Some(String::from_utf16_lossy(&name[..(long as usize).saturating_sub(1)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_the_known_one() {
        assert_eq!(sum(b"abc").as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        let file = std::env::temp_dir().join(format!("kit sum {}", std::process::id()));
        std::fs::write(&file, "abc").unwrap();
        assert_eq!(sum_of(&file), sum(b"abc"));
        std::fs::remove_file(&file).unwrap();
        assert_eq!(sum_of(&file), None);
    }
}
