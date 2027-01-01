//! Decides by name and first bytes whether a file can do harm at all, so that nobody reads the rest of all
//! the others.

use std::fs::OpenOptions;
use std::io::Read;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;

/// Always worth a look.
const RISKY: [&str; 50] = [
    "exe", "dll", "scr", "com", "pif", "cpl", "sys", "ocx", "drv", "msi", "msp", "msix", "appx", "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "sct",
    "lnk", "url", "reg", "jar", "py", "pyw", "lua", "luau", "ahk", "au3", "zip", "docm", "xlsm", "pptm", "doc", "xls", "ppt", "docx", "xlsx", "rtf", "one", "iso", "img", "vhd", "asar",
];
/// Written all the time, and never started.
const DULL: [&str; 44] = [
    "log", "etl", "evtx", "db", "db-wal", "db-shm", "db-journal", "sqlite", "sqlite-wal", "sqlite-shm", "ldb", "json", "xml", "txt", "ini", "cfg", "dat", "pf", "cache", "png", "jpg", "jpeg", "gif", "webp",
    "ico", "bmp", "svg", "mp3", "ogg", "wav", "flac", "m4a", "mp4", "mkv", "webm", "mov", "ttf", "otf", "woff2", "pdb", "rlib", "rmeta", "o", "d",
];
const STARTS: [&[u8]; 7] = [b"MZ", b"PK\x03\x04", &[0xD0, 0xCF, 0x11, 0xE0], &[0x4C, 0, 0, 0, 1, 0x14, 2, 0], b"{\\rtf", b"Rar!", b"7z\xBC\xAF"];

fn ending(name: &str) -> String {
    name.rsplit_once('.').map(|(_, ending)| ending.trim_end().to_lowercase()).unwrap_or_default()
}

pub fn is_risky(name: &str) -> bool {
    RISKY.contains(&ending(name).as_str())
}

pub fn is_dull(name: &str) -> bool {
    DULL.contains(&ending(name).as_str())
}

/// With `deep`, endings do not count as an excuse.
pub fn is_worth_it(path: &Path, deep: bool) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    is_risky(&name) || (deep || !is_dull(&name)) && starts_like_one(path)
}

/// Only its name is on this PC, and reading it would fetch the rest.
pub fn is_elsewhere(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|about| about.file_attributes() & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 != 0)
}

fn starts_like_one(path: &Path) -> bool {
    let mut start = [0; 8];
    let read = OpenOptions::new().read(true).share_mode(7).open(path).and_then(|mut file| file.read(&mut start)).unwrap_or(0);
    STARTS.iter().any(|known| start[..read].starts_with(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_found_under_any_name() {
        let file = std::env::temp_dir().join(format!("kguard sniff {}.jpg", std::process::id()));
        std::fs::write(&file, b"MZ rest").unwrap();
        assert!(is_worth_it(&file, true) && !is_worth_it(&file, false));
        let other = file.with_extension("bin");
        std::fs::rename(&file, &other).unwrap();
        assert!(is_worth_it(&other, false));
        std::fs::write(&other, b"hello").unwrap();
        assert!(!is_worth_it(&other, true));
        std::fs::remove_file(other).unwrap();
        assert!(is_risky("a.b.EXE") && !is_risky("exe") && is_dull("x.log"));
    }
}
