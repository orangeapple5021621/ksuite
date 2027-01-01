//! Hears about every file that was written or renamed. Windows keeps a journal of that for each disk anyway,
//! and waiting for its next line costs nothing.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::IO::DeviceIoControl;

/// What leaves a file with new content or a new name.
const MADE: u32 = USN_REASON_FILE_CREATE | USN_REASON_DATA_EXTEND | USN_REASON_DATA_OVERWRITE | USN_REASON_NAMED_DATA_EXTEND | USN_REASON_RENAME_NEW_NAME;

/// One line of the journal.
#[derive(Clone, PartialEq, Debug)]
pub struct Written {
    pub id: i64,
    pub name: String,
}

pub struct Journal {
    disk: File,
    number: u64,
    next: i64,
}

/// Every disk with a letter, also sticks.
pub fn disks() -> Vec<char> {
    const STICK: u32 = 2;
    const FIXED: u32 = 3;
    let there = unsafe { GetLogicalDrives() };
    let is_disk = |letter: &char| [STICK, FIXED].contains(&unsafe { GetDriveTypeW(&HSTRING::from(format!("{letter}:\\"))) });
    ('A'..='Z').enumerate().filter(|(i, _)| there >> i & 1 == 1).map(|(_, letter)| letter).filter(is_disk).collect()
}

/// Those that can have a journal and stay in the PC. Listening to one keeps it from being taken out.
pub fn built_in() -> Vec<char> {
    disks().into_iter().filter(|letter| {
        let mut system = [0u16; 16];
        let is_known = unsafe { GetVolumeInformationW(&HSTRING::from(format!("{letter}:\\")), None, None, None, None, Some(&mut system)) }.is_ok();
        is_known && String::from_utf16_lossy(&system).starts_with("NTFS") && !is_plugged_in(*letter)
    }).collect()
}

fn is_plugged_in(letter: char) -> bool {
    let Ok(disk) = OpenOptions::new().access_mode(0).share_mode(7).open(format!(r"\\.\{letter}:")) else { return true };
    let ask = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default() };
    let mut about = [0u64; 128];
    if control(&disk, IOCTL_STORAGE_QUERY_PROPERTY, Some(&ask), &mut about).is_err() {
        return false;
    }
    let about = unsafe { &*about.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>() };
    about.RemovableMedia || [BusTypeUsb, BusType1394, BusTypeSd, BusTypeMmc].contains(&about.BusType)
}

fn control<I, O>(disk: &File, code: u32, input: Option<&I>, output: &mut [O]) -> Result<usize> {
    let mut size = 0;
    unsafe {
        DeviceIoControl(HANDLE(disk.as_raw_handle()), code, input.map(|input| (input as *const I).cast()), input.map_or(0, |_| size_of::<I>() as u32), Some(output.as_mut_ptr().cast()), size_of_val(output) as u32, Some(&mut size), None)?;
    }
    Ok(size as usize)
}

impl Journal {
    pub fn open(letter: char) -> Result<Self> {
        let disk = OpenOptions::new().read(true).share_mode(7).open(format!(r"\\.\{letter}:"))?;
        let mut about = [USN_JOURNAL_DATA_V0::default()];
        if control::<(), _>(&disk, FSCTL_QUERY_USN_JOURNAL, None, &mut about).is_err() {
            let size = CREATE_USN_JOURNAL_DATA { MaximumSize: 32 << 20, AllocationDelta: 4 << 20 };
            control(&disk, FSCTL_CREATE_USN_JOURNAL, Some(&size), &mut [0u8; 0])?;
            control::<(), _>(&disk, FSCTL_QUERY_USN_JOURNAL, None, &mut about)?;
        }
        Ok(Self { disk, number: about[0].UsnJournalID, next: about[0].NextUsn })
    }

    /// Waits for the next files. Each comes once, when whoever wrote it is done.
    pub fn wait(&mut self) -> Result<Vec<Written>> {
        let ask = READ_USN_JOURNAL_DATA_V0 { StartUsn: self.next, ReasonMask: MADE | USN_REASON_CLOSE, ReturnOnlyOnClose: 1, Timeout: 0, BytesToWaitFor: 1, UsnJournalID: self.number };
        let mut buffer = [0u64; 2048];
        let size = control(&self.disk, FSCTL_READ_USN_JOURNAL, Some(&ask), &mut buffer)?;
        let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size) };
        self.next = bytes.get(..8).map_or(self.next, |bytes| i64::from_le_bytes(bytes.try_into().unwrap()));
        Ok(lines(bytes.get(8..).unwrap_or_default()))
    }

    /// Where a file is by now. None if it is gone already.
    pub fn path(&self, id: i64) -> Option<PathBuf> {
        let which = FILE_ID_DESCRIPTOR { dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32, Type: FileIdType, Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: id } };
        unsafe {
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
            let file = OpenFileById(HANDLE(self.disk.as_raw_handle()), &which, FILE_READ_ATTRIBUTES.0, share, None, FILE_FLAG_BACKUP_SEMANTICS).ok()?;
            name_of(&File::from_raw_handle(file.0))
        }
    }
}

pub fn name_of(file: &File) -> Option<PathBuf> {
    let mut name = [0u16; 1024];
    let length = unsafe { GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut name, FILE_NAME_NORMALIZED) } as usize;
    let name = String::from_utf16_lossy(name.get(..length).filter(|name| !name.is_empty())?);
    Some(PathBuf::from(name.strip_prefix(r"\\?\").unwrap_or(&name)))
}

fn lines(mut bytes: &[u8]) -> Vec<Written> {
    let mut all = Vec::new();
    let number = |bytes: &[u8], at: usize, size: usize| bytes.get(at..at + size).map_or(0, |bytes| bytes.iter().rev().fold(0u64, |all, byte| all << 8 | *byte as u64));
    while bytes.len() >= 60 {
        let length = (number(bytes, 0, 4) as usize).clamp(60, bytes.len());
        let (line, rest) = bytes.split_at(length);
        bytes = rest;
        let (id, why, about) = (number(line, 8, 8) as i64, number(line, 40, 4) as u32, number(line, 52, 4) as u32);
        let (size, place) = (number(line, 56, 2) as usize, number(line, 58, 2) as usize);
        if number(line, 4, 2) != 2 || about & FILE_ATTRIBUTE_DIRECTORY.0 != 0 || why & USN_REASON_CLOSE == 0 || why & MADE == 0 {
            continue;
        }
        let name: Vec<u16> = line.get(place..place + size).unwrap_or_default().chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect();
        all.push(Written { id, name: String::from_utf16_lossy(&name) });
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: u64, why: u32, about: u32, name: &str) -> Vec<u8> {
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let length = (60 + name.len()).next_multiple_of(8);
        let mut line = vec![0; 60];
        line[..4].copy_from_slice(&(length as u32).to_le_bytes());
        line[4] = 2;
        line[8..16].copy_from_slice(&id.to_le_bytes());
        line[40..44].copy_from_slice(&why.to_le_bytes());
        line[52..56].copy_from_slice(&about.to_le_bytes());
        line[56..58].copy_from_slice(&(name.len() as u16).to_le_bytes());
        line[58] = 60;
        line.extend(name);
        line.resize(length, 0);
        line
    }

    #[test]
    fn lines_of_the_journal_are_read() {
        let closed = USN_REASON_CLOSE;
        let all = [line(7, closed | USN_REASON_FILE_CREATE, 32, "neu ü.exe"), line(8, closed, 16, "folder"), line(9, USN_REASON_FILE_CREATE, 32, "open"), line(10, closed | USN_REASON_RENAME_NEW_NAME, 32, "b.txt"), line(11, closed | USN_REASON_FILE_DELETE, 32, "gone.exe")].concat();
        assert_eq!(lines(&all), [Written { id: 7, name: "neu ü.exe".into() }, Written { id: 10, name: "b.txt".into() }]);
        for cut in 0..all.len() {
            lines(&all[..cut]);
        }
    }

    #[test]
    fn the_first_disk_is_found() {
        assert!(disks().contains(&'C') && built_in().contains(&'C'));
    }
}
