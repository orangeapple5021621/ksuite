//! Files that only their owner can open, and the key to them, instead of `rekeywiz.exe`.

use super::certificates::{self, Outcome};
use super::complain;
use crate::admin::quietly;
use crate::pages::Page;
use crate::rows::{Group, Row};
use crate::{dates, picker, worker};
use kit::registry::{bytes, USER};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::{DecryptFileW, EncryptFileW, FILE_ATTRIBUTE_ENCRYPTED};

const KEYS: &str = r"Software\Microsoft\Windows NT\CurrentVersion\EFS\CurrentKeys";
const LOCK: &str = "\u{E72E}";
const KEY: &str = "\u{E8D7}";

/// Something that takes a while, and what came out of it.
#[derive(Clone)]
enum Work {
    None,
    Runs(&'static str),
    Done(String),
}

static WORK: Mutex<Work> = Mutex::new(Work::None);
/// The folder that a copy of the key goes to, while its password is asked for.
static COPY: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn group() -> Group {
    let state = WORK.lock().unwrap().clone();
    let mut rows = Vec::new();
    match state {
        Work::Runs(what) => return Group::new("Single folders", vec![Row::value(LOCK, what, "")]),
        Work::Done(result) => rows.push(Row::value(LOCK, result, "")),
        Work::None => {}
    }
    rows.push(Row::button(LOCK, "Encrypt a folder", "Choose\u{2026}", || turn(true)).note("Only you can open what is in it, not even another administrator"));
    rows.push(Row::button("\u{E785}", "Open a folder for everybody again", "Choose\u{2026}", || turn(false)));
    if let Some(print) = current() {
        rows.extend(key(&print));
    }
    Group::new("Single folders", rows)
}

fn key(print: &str) -> Vec<Row> {
    let until = certificates::until(print).map_or("It is not on this PC anymore".into(), |until| format!("Until {}", dates::date(&dates::here(until), None)));
    let copy = match &*COPY.lock().unwrap() {
        Some(_) => Row::secret(KEY, "A password for the copy", "Whoever has both can open your files", save).note("The copy is useless without it"),
        None => Row::button(KEY, "Keep a copy of the key", "Save\u{2026}", || *COPY.lock().unwrap() = picker::folder().map(PathBuf::from)).note("Without the key nobody can open these files, not even after Windows was set up anew"),
    };
    vec![
        Row::value(KEY, "Your key", until),
        copy,
        Row::lead(KEY, "Take a key from a copy", Page::Certificates, "Add one").note("Afterwards the files open again"),
        Row::careful(KEY, "Make a new key", "Make", || {
            if !quietly("cipher.exe", &["/k"]) {
                complain("Windows did not make a new key");
            }
        }).note("New files use it. The old key is still needed for the files from before"),
        Row::button(KEY, "Let all files use the newest key", "Begin", || {
            work("Goes through all drives\u{2026}", || if quietly("cipher.exe", &["/u"]) { "All files use the newest key".into() } else { "Some files still use an older key".into() });
        }).note("Goes through all drives, which can take a while"),
    ]
}

/// The fingerprint of the key that new files get.
fn current() -> Option<String> {
    Some(bytes(USER, KEYS, "CertificateHash")?.iter().map(|byte| format!("{byte:02X}")).collect())
}

fn save(password: &str) {
    let Some(folder) = COPY.lock().unwrap().take() else { return };
    let Some(print) = current().filter(|_| !password.is_empty()) else { return };
    match certificates::pack(&print, password, &folder.join("Key to my encrypted files.pfx")) {
        Outcome::Done => *WORK.lock().unwrap() = Work::Done("The copy of the key was saved. Keep it away from this PC".into()),
        Outcome::Locked => complain("This key was made so that it cannot be copied"),
        Outcome::Failed => complain("The copy could not be written there"),
    }
}

fn turn(to_encrypt: bool) {
    let Some(folder) = picker::folder().map(PathBuf::from) else { return };
    if to_encrypt && !may_be_encrypted(&folder) {
        return complain("That folder belongs to Windows or to programs, which could not open it anymore");
    }
    work(if to_encrypt { "Encrypts the folder\u{2026}" } else { "Opens the folder again\u{2026}" }, move || {
        let (done, left) = each(&folder, to_encrypt);
        match (done, left, to_encrypt) {
            (0, 1.., true) => "Nothing was encrypted. Windows Home cannot do that, and neither can sticks without NTFS".into(),
            (_, 0, true) => format!("Encrypted, with {done} files and folders. Keep a copy of the key"),
            (_, 0, false) => format!("Open again, with {done} files and folders"),
            _ => format!("Done with {done} files and folders, but not with {left} that were in use or belong to somebody else"),
        }
    });
}

/// Folders without which Windows or its programs do not start.
pub fn may_be_encrypted(folder: &Path) -> bool {
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let of = |name: &str| std::env::var_os(name).map(|path| lower(Path::new(&path)));
    let folder = &lower(folder);
    let forbidden = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData", "APPDATA", "LOCALAPPDATA"];
    let is_home = of("USERPROFILE").is_some_and(|home| home.starts_with(folder));
    folder.parent().is_some() && !is_home && !forbidden.iter().filter_map(|name| of(name)).any(|other| folder.starts_with(&other) || other.starts_with(folder))
}

/// How many files and folders were turned, and how many were not. Leaves alone what is right already.
pub fn each(place: &Path, to_encrypt: bool) -> (usize, usize) {
    use std::os::windows::fs::MetadataExt;
    let Ok(about) = std::fs::symlink_metadata(place) else { return (0, 1) };
    if about.file_type().is_symlink() {
        return (0, 0);
    }
    let name = HSTRING::from(place.as_os_str());
    let is_right = (about.file_attributes() & FILE_ATTRIBUTE_ENCRYPTED.0 != 0) == to_encrypt;
    let worked = is_right || unsafe { if to_encrypt { EncryptFileW(&name) } else { DecryptFileW(&name, None) } }.is_ok();
    let mut count = (worked as usize, !worked as usize);
    if about.is_dir() {
        for inside in std::fs::read_dir(place).into_iter().flatten().flatten() {
            let (done, left) = each(&inside.path(), to_encrypt);
            count = (count.0 + done, count.1 + left);
        }
    }
    count
}

fn work(what: &'static str, act: impl FnOnce() -> String + Send + 'static) {
    *WORK.lock().unwrap() = Work::Runs(what);
    std::thread::spawn(move || {
        let result = act();
        *WORK.lock().unwrap() = Work::Done(result);
        worker::load(Page::Encryption);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_itself_is_never_encrypted() {
        for folder in [r"C:\", r"C:\Windows", r"C:\Windows\System32", r"C:\Program Files\X", r"C:\Users"] {
            assert!(!may_be_encrypted(Path::new(folder)), "{folder}");
        }
        assert!(!may_be_encrypted(&PathBuf::from(std::env::var_os("USERPROFILE").unwrap())));
        assert!(may_be_encrypted(&PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join("Documents")) && may_be_encrypted(Path::new(r"C:\Games")));
    }

    /// Makes a key if there is none yet, and encrypts a folder of its own.
    #[test]
    #[ignore]
    fn a_folder_is_encrypted_and_opened_again() {
        use std::os::windows::fs::MetadataExt;
        let folder = std::env::temp_dir().join("k encrypted");
        std::fs::create_dir_all(folder.join("in")).unwrap();
        std::fs::write(folder.join(r"in\a.txt"), "hello").unwrap();
        let is_encrypted = || std::fs::metadata(folder.join(r"in\a.txt")).unwrap().file_attributes() & FILE_ATTRIBUTE_ENCRYPTED.0 != 0;
        assert_eq!((each(&folder, true), is_encrypted()), ((3, 0), true));
        let print = current().unwrap();
        let copy = folder.join("key.pfx");
        assert!(matches!(certificates::pack(&print, "a b\u{e4}c", &copy), Outcome::Done) && std::fs::metadata(&copy).unwrap().len() > 1000);
        assert!(quietly("cipher.exe", &["/k"]) && current().unwrap() != print);
        assert_eq!((each(&folder, false).1, is_encrypted()), (0, false));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
