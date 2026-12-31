//! Certificates: whom this PC believes, and with what its user is believed.

use super::{ask, List};
use crate::picker;
use crate::rows::{Group, Row};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Security::Cryptography::*;

const KINDS: (PCWSTR, PCWSTR) = (w!("Certificates"), w!("*.cer;*.crt;*.der;*.pem;*.p7b;*.pfx;*.p12"));

static LIST: List = List::new();
/// A file that waits for its password, and where it goes.
static LOCKED: Mutex<Option<(PathBuf, usize)>> = Mutex::new(None);

/// A file that was opened, whose certificates are shown before anything is done with them.
static SHOWN: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Its name for people, its name in Windows, and whether it is this user's own.
const PLACES: [(&str, &str, bool); 6] = [
    ("Yours", "MY", true),
    ("Believed by you", "Root", true),
    ("Believed by everybody on this PC", "Root", false),
    ("In between", "CA", false),
    ("Never believed", "Disallowed", false),
    ("Makers whose apps can be installed", "TrustedPeople", false),
];

struct Certificate {
    name: String,
    issuer: String,
    /// Its fingerprint, which nothing else has.
    print: String,
    until: u64,
    has_key: bool,
    /// Whether it is meant for signing apps and programs.
    signs_apps: bool,
    /// Windows keeps it up to date itself.
    is_known: bool,
}

pub fn look_at(file: &str) {
    *SHOWN.lock().unwrap() = Some(PathBuf::from(file));
}

pub fn read() -> Vec<Group> {
    let mut groups: Vec<Group> = shown().into_iter().collect();
    groups.push(Group::new("", vec![LIST.search("A name or who vouches for it")]));
    let known: Vec<String> = Store::open("AuthRoot", false, false).map(|store| store.all()).unwrap_or_default().into_iter().map(|one| one.print).collect();
    for (at, (title, ..)) in PLACES.iter().enumerate() {
        let Ok(store) = place(at, false) else { continue };
        let mut all = store.all();
        for one in &mut all {
            one.is_known = known.contains(&one.print) || OLD.contains(&one.print.as_str()) || is_from_microsoft(one);
        }
        // What somebody added stands first, as it matters most.
        all.sort_by_key(|one| (one.is_known, one.name.to_lowercase()));
        let mut rows: Vec<Row> = all.iter().filter(|one| LIST.fits(&format!("{} {}", one.name, one.issuer))).flat_map(|one| rows(at, one)).collect();
        if at == 0 || at == 2 {
            rows.push(Row::button("\u{E710}", "Add one", "Choose\u{2026}", move || if let Some(file) = picker::ask(KINDS) { take(at, Path::new(&file)) }));
        }
        if LOCKED.lock().unwrap().as_ref().is_some_and(|(_, to)| *to == at) {
            rows.push(Row::secret(KEY, "Its password", "The file is locked", move |password| {
                if let Some((file, _)) = LOCKED.lock().unwrap().take() {
                    let _ = unsafe { unlock(&file, password, at) };
                }
            }));
        }
        if !rows.is_empty() {
            groups.push(Group::new(*title, rows));
        }
    }
    groups
}

/// What is in the file that was opened, and where it can go.
fn shown() -> Option<Group> {
    let file = SHOWN.lock().unwrap().clone()?;
    let name = file.file_name()?.to_string_lossy().into_owned();
    let put = |at| {
        let file = file.clone();
        move || {
            *SHOWN.lock().unwrap() = None;
            take(at, &file);
        }
    };
    let mut rows = Vec::new();
    if is_locked(&file) {
        rows.push(Row::button(KEY, "It proves who somebody is", "Add to yours", put(0)).note("It holds a key, so only take one that was meant for you"));
        return Some(Group::new(name, rows));
    }
    let all = inside(&file).map(|store| store.all()).unwrap_or_default();
    if all.is_empty() {
        return Some(Group::new(name, vec![Row::value("\u{E7BA}", "This file cannot be read", "")]));
    }
    for one in &all {
        rows.push(Row::value(SEAL, if one.name.is_empty() { "Without a name" } else { &one.name }, "").note(told(one, false)));
        rows.push(Row::value("", "Valid until", crate::dates::date(&crate::dates::here(one.until), None)));
        rows.push(Row::value("", "Fingerprint", grouped(&one.print)));
    }
    rows.push(Row::button("\u{E710}", "Keep it, without believing everything it says", "Add to yours", put(0)));
    if all.iter().any(|one| one.signs_apps) {
        rows.push(Row::button("\u{E7B8}", "Let its apps be installed", "Allow", put(5)).note("Only what was signed with exactly this one. Take it only from somebody you know"));
    }
    rows.push(Row::button("\u{EA18}", "Believe it", "Only you", put(1)).note(DANGER));
    rows.push(Row::button("\u{EA18}", "Believe it on the whole PC", "Everybody", put(2)).note(DANGER));
    Some(Group::new(name, rows))
}

const SEAL: &str = "\u{EB95}";
const KEY: &str = "\u{E8D7}";
const DANGER: &str = "Whoever made it could then pass off any site or program as real";

/// Who vouches for it, and whether it still counts.
fn told(one: &Certificate, is_added: bool) -> String {
    let who = if one.issuer == one.name { "Vouches for itself".to_string() } else { format!("Vouched for by {}", one.issuer) };
    let is_over = one.until < crate::dates::now();
    format!("{}{who}{}", if is_added { "Added on this PC. " } else { "" }, if is_over { ". Has expired" } else { "" })
}

/// What every Windows comes with, though it does not say so.
const OLD: [&str; 5] = [
    "18F7C1FCC3090203FD5BAA2F861A754976C8DD25",
    "245C97DF7514E7CF2DF8BE72AE957B9E04741E85",
    "7F88CD7223F3C813818C994614A89C99FA3B5247",
    "92B46C76E13054E104F230517E6E504D43AB10B5",
    "BE36A4562FB2EE05DBB3D32323ADF445084ED656",
];

fn is_from_microsoft(one: &Certificate) -> bool {
    one.name.starts_with("Microsoft ") && one.issuer.starts_with("Microsoft ")
}

fn rows(at: usize, one: &Certificate) -> Vec<Row> {
    let note = told(one, (1..3).contains(&at) && !one.is_known);
    LIST.entry(&format!("{at} {}", one.print), SEAL, if one.name.is_empty() { "Without a name" } else { &one.name }, note, || {
        let (print, name) = (one.print.clone(), one.name.clone());
        let gone = one.print.clone();
        let mut rows = vec![Row::value("", "Valid until", crate::dates::date(&crate::dates::here(one.until), None)), Row::value("", "Fingerprint", grouped(&one.print))];
        if one.has_key {
            rows.push(Row::value("", "Its key is on this PC", "It can sign"));
        }
        rows.push(Row::button("", "Save a copy", "Save\u{2026}", move || if let Some(folder) = picker::folder() { _ = save(at, &print, &Path::new(&folder).join(format!("{}.cer", plain(&name)))) }));
        rows.push(Row::careful("", "Take it out", "Remove", move || if PLACES[at].2 { _ = remove(at, &gone) } else { ask(&["remove certificate", &at.to_string(), &gone]) })
            .note(if at == 3 || at == 2 { "Sites and programs that rely on it are no longer believed" } else { "" }));
        rows
    })
}

fn grouped(print: &str) -> String {
    print.as_bytes().chunks(8).take(3).map(|part| std::str::from_utf8(part).unwrap_or_default()).collect::<Vec<_>>().join(" ") + "\u{2026}"
}

/// What may stand in the name of a file.
fn plain(name: &str) -> String {
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || " -_.".contains(*c)).take(60).collect();
    if name.trim().is_empty() { "Certificate".into() } else { name.trim().into() }
}

struct Store(HCERTSTORE);

impl Drop for Store {
    fn drop(&mut self) {
        let _ = unsafe { CertCloseStore(Some(self.0), 0) };
    }
}

fn place(at: usize, to_change: bool) -> Result<Store> {
    let (_, name, is_own) = PLACES[at];
    Store::open(name, is_own, to_change)
}

impl Store {
    fn open(name: &str, is_own: bool, to_change: bool) -> Result<Self> {
        let whose = if is_own { CERT_SYSTEM_STORE_CURRENT_USER } else { CERT_SYSTEM_STORE_LOCAL_MACHINE };
        let how = CERT_OPEN_STORE_FLAGS(whose) | if to_change { CERT_OPEN_STORE_FLAGS(0) } else { CERT_STORE_READONLY_FLAG };
        unsafe { CertOpenStore(CERT_STORE_PROV_SYSTEM_W, Default::default(), None, how, Some(HSTRING::from(name).as_ptr().cast())) }.map(Self)
    }

    fn each(&self, mut with: impl FnMut(*const CERT_CONTEXT)) {
        let mut one = std::ptr::null_mut();
        loop {
            one = unsafe { CertEnumCertificatesInStore(self.0, Some(one as *const _)) };
            if one.is_null() {
                return;
            }
            with(one);
        }
    }

    fn all(&self) -> Vec<Certificate> {
        let mut all = Vec::new();
        self.each(|one| all.push(unsafe { Certificate::read(one) }));
        all
    }

    fn find(&self, print: &str) -> Option<*mut CERT_CONTEXT> {
        let mut found = None;
        self.each(|one| if found.is_none() && unsafe { fingerprint(one) } == print {
            found = Some(unsafe { CertDuplicateCertificateContext(Some(one)) });
        });
        found
    }
}

impl Certificate {
    unsafe fn read(one: *const CERT_CONTEXT) -> Self {
        let name = |flags| {
            let length = CertGetNameStringW(one, CERT_NAME_SIMPLE_DISPLAY_TYPE, flags, None, None);
            let mut units = vec![0u16; length as usize];
            CertGetNameStringW(one, CERT_NAME_SIMPLE_DISPLAY_TYPE, flags, None, Some(&mut units));
            String::from_utf16_lossy(&units).trim_end_matches('\0').to_string()
        };
        let until = (*(*one).pCertInfo).NotAfter;
        let mut size = 0;
        let has_key = CertGetCertificateContextProperty(one, CERT_KEY_PROV_INFO_PROP_ID, None, &mut size).is_ok();
        Self { name: name(0), issuer: name(CERT_NAME_ISSUER_FLAG), print: fingerprint(one), until: (until.dwHighDateTime as u64) << 32 | until.dwLowDateTime as u64, has_key, signs_apps: signs_apps(one), is_known: false }
    }
}

unsafe fn signs_apps(one: *const CERT_CONTEXT) -> bool {
    let mut size = 0;
    if CertGetEnhancedKeyUsage(one, 0, None, &mut size).is_err() {
        return false;
    }
    let mut room = vec![0u64; size as usize / 8 + 1];
    let uses: *mut CTL_USAGE = room.as_mut_ptr().cast();
    if CertGetEnhancedKeyUsage(one, 0, Some(uses), &mut size).is_err() || (*uses).cUsageIdentifier == 0 {
        return false;
    }
    let all = std::slice::from_raw_parts((*uses).rgpszUsageIdentifier, (*uses).cUsageIdentifier as usize);
    all.iter().any(|name| name.as_bytes() == szOID_PKIX_KP_CODE_SIGNING.as_bytes())
}

unsafe fn fingerprint(one: *const CERT_CONTEXT) -> String {
    let (mut print, mut size) = ([0u8; 20], 20);
    let _ = CertGetCertificateContextProperty(one, CERT_HASH_PROP_ID, Some(print.as_mut_ptr().cast()), &mut size);
    print.iter().map(|byte| format!("{byte:02X}")).collect()
}

/// Until when the key with this fingerprint is good, if this person has it.
pub fn until(print: &str) -> Option<u64> {
    let own = place(0, false).ok()?;
    own.all().into_iter().find(|one| one.print == print && one.has_key).map(|one| one.until)
}

/// What came out of copying a key.
pub enum Outcome {
    Done,
    /// It was made so that nobody can take it along.
    Locked,
    Failed,
}

/// Writes a certificate and its key into a file that only opens with the password.
pub fn pack(print: &str, password: &str, to: &Path) -> Outcome {
    match unsafe { packed(print, password) } {
        Ok(bytes) => std::fs::write(to, bytes).map_or(Outcome::Failed, |()| Outcome::Done),
        Err(_) => Outcome::Locked,
    }
}

unsafe fn packed(print: &str, password: &str) -> Result<Vec<u8>> {
    let one = place(0, false)?.find(print).ok_or_else(Error::from_thread)?;
    let alone = Store(CertOpenStore(CERT_STORE_PROV_MEMORY, Default::default(), None, CERT_OPEN_STORE_FLAGS(0), None)?);
    let added = CertAddCertificateContextToStore(Some(alone.0), one, CERT_STORE_ADD_ALWAYS, None);
    let _ = CertFreeCertificateContext(Some(one));
    added?;
    let password = HSTRING::from(password);
    let flags = EXPORT_PRIVATE_KEYS | REPORT_NO_PRIVATE_KEY | REPORT_NOT_ABLE_TO_EXPORT_PRIVATE_KEY;
    let mut file = CRYPT_INTEGER_BLOB::default();
    PFXExportCertStoreEx(alone.0, &mut file, &password, std::ptr::null(), flags)?;
    let mut bytes = vec![0; file.cbData as usize];
    file.pbData = bytes.as_mut_ptr();
    PFXExportCertStoreEx(alone.0, &mut file, &password, std::ptr::null(), flags)?;
    Ok(bytes)
}

fn save(at: usize, print: &str, to: &Path) -> Option<()> {
    let store = place(at, false).ok()?;
    let one = store.find(print)?;
    unsafe {
        let bytes = std::slice::from_raw_parts((*one).pbCertEncoded, (*one).cbCertEncoded as usize).to_vec();
        let _ = CertFreeCertificateContext(Some(one));
        std::fs::write(to, bytes).ok()
    }
}

fn remove(at: usize, print: &str) -> Option<()> {
    let store = place(at, true).ok()?;
    // This also lets go of it.
    unsafe { CertDeleteCertificateFromStore(store.find(print)?) }.ok()
}

/// Files with a key ask for a password.
fn is_locked(file: &Path) -> bool {
    file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("pfx") || kind.eq_ignore_ascii_case("p12"))
}

fn take(at: usize, file: &Path) {
    if is_locked(file) {
        // Many have no password at all.
        if unsafe { unlock(file, "", at) }.is_err() {
            *LOCKED.lock().unwrap() = Some((file.into(), at));
        }
    } else if PLACES[at].2 {
        let _ = add(at, file);
    } else {
        ask(&["add certificate", &at.to_string(), &file.to_string_lossy()]);
    }
}

fn add(at: usize, file: &Path) -> Result<()> {
    put(&inside(file)?, at)
}

/// Everything in a file that holds no secrets.
fn inside(file: &Path) -> Result<Store> {
    let (name, mut found) = (HSTRING::from(file), HCERTSTORE::default());
    unsafe {
        let kinds = CERT_QUERY_CONTENT_TYPE_FLAGS(CERT_QUERY_CONTENT_FLAG_CERT.0 | CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED.0 | CERT_QUERY_CONTENT_FLAG_SERIALIZED_STORE.0);
        CryptQueryObject(CERT_QUERY_OBJECT_FILE, name.as_ptr().cast::<c_void>(), kinds, CERT_QUERY_FORMAT_FLAG_ALL, 0, None, None, None, Some(&mut found), None, None)?;
    }
    Ok(Store(found))
}

unsafe fn unlock(file: &Path, password: &str, at: usize) -> Result<()> {
    let mut bytes = std::fs::read(file)?;
    let blob = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_mut_ptr() };
    put(&Store(PFXImportCertStore(&blob, &HSTRING::from(password), CRYPT_USER_KEYSET)?), at)
}

fn put(from: &Store, at: usize) -> Result<()> {
    let (to, mut result) = (place(at, true)?, Ok(()));
    from.each(|one| if let Err(problem) = unsafe { CertAddCertificateContextToStore(Some(to.0), one, CERT_STORE_ADD_REPLACE_EXISTING, None) } {
        result = Err(problem);
    });
    result
}

/// These two run with administrator rights.
pub fn remove_for_all(at: &str, print: &str) -> bool {
    at.parse().is_ok_and(|at| at < PLACES.len() && remove(at, print).is_some())
}

pub fn add_for_all(at: &str, file: &str) -> bool {
    at.parse().is_ok_and(|at| at < PLACES.len() && add(at, Path::new(file)).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_brings_some_and_they_can_be_saved() {
        let store = place(2, false).unwrap();
        let all = store.all();
        let one = all.iter().find(|one| is_from_microsoft(one)).unwrap();
        assert!(all.len() > 3 && one.print.len() == 40 && one.until > 0);
        let file = std::env::temp_dir().join(format!("{} {}.cer", plain(&one.name), std::process::id()));
        save(2, &one.print, &file).unwrap();
        // A certificate begins as every list in its language does.
        assert_eq!(std::fs::read(&file).unwrap()[..2], [0x30, 0x82]);
        assert_eq!(inside(&file).unwrap().all()[0].print, one.print);
        look_at(&file.to_string_lossy());
        assert_eq!(shown().unwrap().rows.len(), 6);
        std::fs::remove_file(file).unwrap();
        assert_eq!(shown().unwrap().rows.len(), 1, "it is gone");
        assert!(save(2, "00", Path::new("nowhere")).is_none());
    }

    #[test]
    fn names_fit_files() {
        assert_eq!([plain("A/B: *C"), plain("???")], ["AB C", "Certificate"]);
    }
}
