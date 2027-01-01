//! Remembers which files were looked at and have not changed since, because most of them never do.

use crate::journal::name_of;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Result;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::FSCTL_READ_FILE_USN_DATA;
use windows::Win32::System::IO::DeviceIoControl;

/// Which file it is, and in which state.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Mark {
    disk: u32,
    id: u64,
    size: u64,
    changed: u64,
}

const LENGTH: usize = 29;
const MOST: usize = 1_000_000;

/// The files that were fine, or odd. Bad ones are looked at each time.
pub struct Known {
    file: PathBuf,
    all: Mutex<HashMap<Mark, bool>>,
}

/// Where a file really lies, whatever led there, and its mark.
pub fn find(path: &Path) -> Option<(PathBuf, Mark)> {
    let file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES.0).share_mode(7).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path).ok()?;
    Some((name_of(&file)?, mark(&file)?))
}

pub fn mark(file: &File) -> Option<Mark> {
    let mut about = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut about) }.ok()?;
    let both = |high: u32, low: u32| (high as u64) << 32 | low as u64;
    let changed = change(file).unwrap_or(both(about.ftLastWriteTime.dwHighDateTime, about.ftLastWriteTime.dwLowDateTime));
    Some(Mark { disk: about.dwVolumeSerialNumber, id: both(about.nFileIndexHigh, about.nFileIndexLow), size: both(about.nFileSizeHigh, about.nFileSizeLow), changed })
}

/// The number of the last change in the journal of the disk. A program can set back the time of a file, but not this.
fn change(file: &File) -> Option<u64> {
    let (mut line, mut size) = ([0u64; 128], 0);
    unsafe { DeviceIoControl(HANDLE(file.as_raw_handle()), FSCTL_READ_FILE_USN_DATA, None, 0, Some(line.as_mut_ptr().cast()), size_of_val(&line) as u32, Some(&mut size), None) }.ok()?;
    // Only the second kind of line has the number in this place.
    (line[0] >> 32 & 0xFFFF == 2).then_some(line[3]).filter(|number| *number > 0)
}

impl Mark {
    fn bytes(&self) -> [u8; LENGTH - 1] {
        let mut bytes = [0; LENGTH - 1];
        bytes[..4].copy_from_slice(&self.disk.to_le_bytes());
        [self.id, self.size, self.changed].iter().zip(bytes[4..].chunks_mut(8)).for_each(|(value, place)| place.copy_from_slice(&value.to_le_bytes()));
        bytes
    }

    fn read(bytes: &[u8]) -> Self {
        let number = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        Self { disk: u32::from_le_bytes(bytes[..4].try_into().unwrap()), id: number(4), size: number(12), changed: number(20) }
    }
}

impl Known {
    /// What was written by `save` for other rules does not count.
    pub fn open(file: PathBuf, rules: &str) -> Self {
        let bytes = std::fs::read(&file).unwrap_or_default();
        let all = match bytes.strip_prefix(rules.as_bytes()).and_then(|rest| rest.strip_prefix(b"\n")) {
            Some(marks) => marks.chunks_exact(LENGTH).map(|bytes| (Mark::read(bytes), bytes[LENGTH - 1] == 1)).collect(),
            None => HashMap::new(),
        };
        Self { file, all: Mutex::new(all) }
    }

    /// Whether it is odd, if it was looked at before.
    pub fn get(&self, mark: &Mark) -> Option<bool> {
        self.all.lock().unwrap().get(mark).copied()
    }

    pub fn add(&self, mark: Mark, is_odd: bool) {
        let mut all = self.all.lock().unwrap();
        if all.len() >= MOST {
            all.clear();
        }
        all.insert(mark, is_odd);
    }

    pub fn save(&self, rules: &str) -> Result<()> {
        let mut bytes = format!("{rules}\n").into_bytes();
        for (mark, is_odd) in self.all.lock().unwrap().iter() {
            bytes.extend(mark.bytes());
            bytes.push(*is_odd as u8);
        }
        std::fs::write(&self.file, bytes)
    }

    pub fn forget(&self) {
        self.all.lock().unwrap().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_file_is_another_one() {
        let place = std::env::temp_dir().join(format!("kguard known {}", std::process::id()));
        std::fs::create_dir_all(&place).unwrap();
        let file = place.join("a.exe");
        std::fs::write(&file, b"one").unwrap();
        let known = Known::open(place.join("known"), "rules 1");
        let (_, first) = find(&file).unwrap();
        known.add(first, true);
        known.save("rules 1").unwrap();
        std::fs::write(&file, b"another").unwrap();
        assert_ne!(find(&file).unwrap().1, first);
        assert_eq!(Known::open(place.join("known"), "rules 1").get(&first), Some(true));
        assert_eq!(Known::open(place.join("known"), "rules 2").get(&first), None);
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn setting_back_the_time_does_not_help() {
        let file = std::env::temp_dir().join(format!("kguard back {}.exe", std::process::id()));
        std::fs::write(&file, b"good").unwrap();
        let (time, (_, first)) = (std::fs::metadata(&file).unwrap().modified().unwrap(), find(&file).unwrap());
        std::fs::write(&file, b"evil").unwrap();
        OpenOptions::new().write(true).open(&file).unwrap().set_modified(time).unwrap();
        let (_, second) = find(&file).unwrap();
        assert_eq!((first.id, first.size), (second.id, second.size));
        assert_ne!(first, second);
        std::fs::remove_file(file).unwrap();
    }
}
