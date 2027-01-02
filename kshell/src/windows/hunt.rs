//! Drives, and what nobody looks for on them.

use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
use windows::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};

pub fn is_hidden(about: &Metadata) -> bool {
    about.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0
}

/// Nobody looks for a part of Windows, and the suite keeps those that it has replaced.
pub fn left_out() -> Vec<PathBuf> {
    let place = |name| std::env::var_os(name).map(PathBuf::from);
    place("SystemRoot").into_iter().chain(place("ProgramFiles").map(|programs| programs.join("K Suite"))).collect()
}

/// All drives, and last the programs. Each with how far away it counts as.
pub fn farther() -> Vec<(PathBuf, u8)> {
    let programs = ["ProgramFiles", "ProgramFiles(x86)"].into_iter().filter_map(std::env::var_os).map(PathBuf::from);
    let letters = unsafe { GetLogicalDrives() };
    let drives = (0..26).filter(|at| letters >> at & 1 == 1).map(|at| format!("{}:\\", (b'A' + at) as char));
    let here = drives.filter(|drive| [DRIVE_FIXED, DRIVE_REMOVABLE].contains(&unsafe { GetDriveTypeW(&HSTRING::from(drive)) }));
    here.map(|drive| (drive.into(), 3)).chain(programs.map(|root| (root, 9))).collect()
}
