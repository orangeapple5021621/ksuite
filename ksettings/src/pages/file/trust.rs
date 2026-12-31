//! Where a file comes from: who signed it, which website it is from, and its fingerprint.

use super::{ending, known, slowly};
use crate::rows::Row;
use kit::trust;
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Cryptography::Catalog::*;

const SHIELD: &str = "\u{EA18}";
const PRINT: &str = "\u{E928}";
const WEB: &str = "\u{E774}";

/// Kinds of files that can carry a signature.
const SIGNED: [&str; 14] = [".exe", ".dll", ".sys", ".msi", ".msix", ".appx", ".ocx", ".cpl", ".scr", ".cat", ".cab", ".ps1", ".efi", ".mui"];

pub fn rows(path: &Path, is_folder: bool) -> Vec<Row> {
    if is_folder {
        return Vec::new();
    }
    let mut rows = Vec::new();
    if let Ok(mark) = std::fs::read_to_string(mark_of(path)) {
        let from = host(&mark).map_or("Programs ask before they open it".into(), |host| format!("From {host}. Programs ask before they open it"));
        let mark = mark_of(path);
        rows.push(Row::careful(WEB, "It came from the internet", "Trust it", move || _ = std::fs::remove_file(&mark)).note(from));
    }
    if ending(path).is_some_and(|ending| SIGNED.contains(&ending.as_str())) {
        let file = path.to_path_buf();
        let signed = slowly("signature", move || signature(&file)).unwrap_or("Looking\u{2026}".into());
        rows.push(Row::value(SHIELD, "Signature", "").note(signed));
    }
    rows.push(match known("fingerprint") {
        None => {
            let file = path.to_path_buf();
            Row::button(PRINT, "Fingerprint", "Work it out", move || _ = slowly("fingerprint", { let file = file.clone(); move || fingerprint(&file) })).note("SHA-256, to compare it with what a website says")
        }
        Some(None) => Row::value(PRINT, "Fingerprint", "Reading it\u{2026}"),
        Some(Some(sum)) => {
            let parts: Vec<&str> = (0..sum.len()).step_by(8).map(|at| &sum[at..(at + 8).min(sum.len())]).collect();
            let shown = parts.join(" ");
            Row::button(PRINT, "Fingerprint", "Copy", move || kit::input::copy(&sum)).note(shown)
        }
    });
    rows
}

/// Where Windows writes down that a file was downloaded.
fn mark_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(":Zone.Identifier");
    name.into()
}

/// The website in that note.
fn host(mark: &str) -> Option<&str> {
    let address = |name: &str| mark.lines().find_map(|line| line.trim().strip_prefix(name));
    let whole = address("HostUrl=").or(address("ReferrerUrl="))?;
    let (_, rest) = whole.split_once("://")?;
    rest.split(['/', '?', '#']).next().map(|host| host.rsplit('@').next().unwrap_or(host)).filter(|host| !host.is_empty())
}

fn fingerprint(path: &Path) -> String {
    trust::sum_of(path).unwrap_or("It could not be read".into())
}

/// Who signed a file, in it or in one of the lists that Windows keeps for its own files.
fn signature(path: &Path) -> String {
    let (own, signer) = trust::signed(path, None);
    if ![TRUST_E_NOSIGNATURE, TRUST_E_SUBJECT_FORM_UNKNOWN, TRUST_E_PROVIDER_UNKNOWN].contains(&own) {
        return said(own, &signer);
    }
    match listed(path) {
        Some((result, signer)) => said(result, &signer),
        None => "Nobody signed it".into(),
    }
}

fn said(result: HRESULT, signer: &str) -> String {
    let who = if signer.is_empty() { "somebody" } else { signer };
    match result {
        S_OK => format!("Signed by {who}"),
        TRUST_E_BAD_DIGEST => format!("It was changed after {who} signed it"),
        CERT_E_EXPIRED => format!("Signed by {who}, but not in the time that the signature was good for"),
        CERT_E_REVOKED | CRYPT_E_REVOKED => format!("Signed by {who}, whose signature was called back"),
        _ => format!("Signed by {who}, whom Windows does not know"),
    }
}

/// Looks for the file in Windows' lists, by its content.
fn listed(path: &Path) -> Option<(HRESULT, String)> {
    let file = File::open(path).ok()?;
    let mut lists = 0;
    unsafe {
        CryptCATAdminAcquireContext2(&mut lists, None, w!("SHA256"), None, None).ok()?;
        let found = (|| {
            let (mut sum, mut long) = ([0u8; 64], 64);
            CryptCATAdminCalcHashFromFileHandle2(lists, HANDLE(file.as_raw_handle()), &mut long, Some(sum.as_mut_ptr()), None).ok()?;
            let sum = &sum[..long as usize];
            let list = CryptCATAdminEnumCatalogFromHash(lists, sum, None, None);
            if list == 0 {
                return None;
            }
            let mut about = CATALOG_INFO { cbStruct: size_of::<CATALOG_INFO>() as u32, ..Default::default() };
            let read = CryptCATCatalogInfoFromContext(list, &mut about, 0);
            let tag = HSTRING::from(sum.iter().map(|byte| format!("{byte:02X}")).collect::<String>());
            let result = read.ok().map(|_| trust::signed(path, Some((&PCWSTR(about.wszCatalogFile.as_ptr()), &PCWSTR(tag.as_ptr())))));
            let _ = CryptCATAdminReleaseCatalogContext(lists, list, 0);
            result
        })();
        let _ = CryptCATAdminReleaseContext(lists, 0);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_website_is_named_without_its_path() {
        let mark = |line: &str| format!("[ZoneTransfer]\r\nZoneId=3\r\n{line}\r\n");
        assert_eq!(host(&mark("HostUrl=https://example.com/a/b.zip?c=d")), Some("example.com"));
        assert_eq!(host(&mark("ReferrerUrl=https://me@example.org")), Some("example.org"));
        assert_eq!((host(&mark("HostUrl=about:internet")), host(&mark(""))), (None, None));
    }

    #[test]
    fn signatures_are_told_apart() {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        // The first one carries its signature, the other one is in a list.
        assert!(signature(&system.join("ntdll.dll")).starts_with("Signed by Microsoft"));
        assert!(signature(&system.join("where.exe")).starts_with("Signed by Microsoft"));
        assert_eq!(signature(&std::env::current_exe().unwrap()), "Nobody signed it");
        let changed = std::env::temp_dir().join(format!("ksettings changed {}.dll", std::process::id()));
        let mut bytes = std::fs::read(system.join("ntdll.dll")).unwrap();
        bytes[0x2000] ^= 1;
        std::fs::write(&changed, bytes).unwrap();
        assert!(signature(&changed).starts_with("It was changed after Microsoft"), "{}", signature(&changed));
        std::fs::remove_file(&changed).unwrap();
    }

    #[test]
    fn a_fingerprint_is_the_known_one() {
        let file = std::env::temp_dir().join(format!("ksettings print {}", std::process::id()));
        std::fs::write(&file, "abc").unwrap();
        assert_eq!(fingerprint(&file), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        std::fs::remove_file(&file).unwrap();
    }
}
