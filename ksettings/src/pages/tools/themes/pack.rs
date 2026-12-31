//! Themes with all that belongs to them in one file, a cabinet.

use std::ffi::c_void;
use std::io::{Error, ErrorKind, Result};
use std::path::{Component, Path, PathBuf};
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Globalization::{WideCharToMultiByte, CP_ACP};

/// A theme has no use for more, and somebody may have made the file to fill the disk.
const MOST: u64 = 2 << 30;
const MOST_FILES: usize = 2000;
/// How much of a file is in one part of a cabinet.
const PART: usize = 0x8000;
/// Says that a name is written in UTF-8.
const NAMED_IN_UTF8: u16 = 0x80;
const TAKE: u32 = 1;
const LEAVE: u32 = 2;

struct Unpacking<'a> {
    to: &'a Path,
    bytes: u64,
    files: usize,
}

pub fn unpack(file: &Path, to: &Path) -> Result<()> {
    let mut work = Unpacking { to, bytes: 0, files: 0 };
    unsafe { SetupIterateCabinetW(&HSTRING::from(file), None, Some(each), (&mut work as *mut Unpacking).cast()) }?;
    Ok(())
}

unsafe extern "system" fn each(work: *const c_void, what: u32, about: usize, _: usize) -> u32 {
    if what != SPFILENOTIFY_FILEINCABINET {
        return 0;
    }
    let (work, file) = (&mut *(work as *mut Unpacking), &mut *(about as *mut FILE_IN_CABINET_INFO_W));
    let Some(place) = named(file).and_then(|name| inside(work.to, &name)) else { return LEAVE };
    work.bytes += file.FileSize as u64;
    work.files += 1;
    let units: Vec<u16> = place.to_string_lossy().encode_utf16().collect();
    if work.bytes > MOST || work.files > MOST_FILES || units.len() >= file.FullTargetName.len() || place.parent().is_none_or(|folder| std::fs::create_dir_all(folder).is_err()) {
        return LEAVE;
    }
    file.FullTargetName[..units.len()].copy_from_slice(&units);
    file.FullTargetName[units.len()] = 0;
    TAKE
}

/// Windows takes every name for one in the old letters of this PC.
unsafe fn named(file: &FILE_IN_CABINET_INFO_W) -> Option<String> {
    let units = file.NameInCabinet.as_wide();
    if file.DosAttribs & NAMED_IN_UTF8 == 0 {
        return String::from_utf16(units).ok();
    }
    let mut bytes = vec![0; units.len() * 4];
    let long = WideCharToMultiByte(CP_ACP, 0, units, Some(&mut bytes), PCSTR::null(), None);
    bytes.truncate(long.max(0) as usize);
    String::from_utf8(bytes).ok()
}

/// Where a file goes. None for a name that would lead out of the folder.
fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    let name = PathBuf::from(name.replace('/', "\\"));
    let is_plain = name.components().all(|part| matches!(part, Component::Normal(part) if !part.to_string_lossy().contains(':')));
    (is_plain && name.file_name().is_some()).then(|| folder.join(name))
}

/// Without squeezing anything, as pictures are that already.
pub fn pack(to: &Path, files: &[(String, Vec<u8>)]) -> Result<()> {
    const HEAD: usize = 36 + 8;
    let too_much = || Error::from(ErrorKind::FileTooLarge);
    let list: usize = files.iter().map(|(name, _)| 16 + name.len() + 1).sum();
    let whole: usize = files.iter().map(|(_, bytes)| bytes.len()).sum();
    let parts = whole.div_ceil(PART);
    let size = u32::try_from(HEAD + list + whole + parts * 8).map_err(|_| too_much())?;
    let mut out = Vec::with_capacity(size as usize);
    let long = |out: &mut Vec<u8>, numbers: &[u32]| numbers.iter().for_each(|number| out.extend(number.to_le_bytes()));
    let short = |out: &mut Vec<u8>, numbers: &[u16]| numbers.iter().for_each(|number| out.extend(number.to_le_bytes()));
    let count = |many: usize| u16::try_from(many).map_err(|_| too_much());
    out.extend(b"MSCF");
    long(&mut out, &[0, size, 0, HEAD as u32, 0]);
    short(&mut out, &[0x0103, 1, count(files.len())?, 0, 0, 0]);
    long(&mut out, &[(HEAD + list) as u32]);
    short(&mut out, &[count(parts)?, 0]);
    let mut at = 0;
    for (name, bytes) in files {
        long(&mut out, &[bytes.len() as u32, at]);
        // The first day that a cabinet knows.
        short(&mut out, &[0, 0x0021, 0, 0x20 | if name.is_ascii() { 0 } else { NAMED_IN_UTF8 }]);
        out.extend(name.bytes().chain([0]));
        at += bytes.len() as u32;
    }
    let all: Vec<u8> = files.iter().flat_map(|(_, bytes)| bytes.iter().copied()).collect();
    for part in all.chunks(PART) {
        // Without a checksum.
        long(&mut out, &[0]);
        short(&mut out, &[part.len() as u16; 2]);
        out.extend(part);
    }
    std::fs::write(to, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_packed_can_be_unpacked() {
        let folder = std::env::temp_dir().join(format!("ksuite pack {}", std::process::id()));
        let _ = std::fs::create_dir_all(&folder);
        let picture: Vec<u8> = (0..200_000u32).map(|i| (i.wrapping_mul(i) >> 7) as u8).collect();
        let files = [("a.theme".to_string(), b"[Theme]".to_vec()), ("DesktopBackground\\S\u{e9}a.jpg".to_string(), picture), ("empty.txt".into(), Vec::new())];
        pack(&folder.join("a.themepack"), &files).unwrap();
        unpack(&folder.join("a.themepack"), &folder.join("out")).unwrap();
        let other: Vec<_> = files.iter().filter(|(name, bytes)| !std::fs::read(folder.join("out").join(name)).is_ok_and(|read| read == *bytes)).map(|(name, _)| name).collect();
        let there: Vec<_> = kit::folder::all_in(&folder.join("out"), |_| true).into_iter().map(|(_, file)| file).collect();
        let _ = std::fs::remove_dir_all(&folder);
        assert!(other.is_empty(), "{other:?} {there:?}");
    }

    #[test]
    fn nothing_leaves_the_folder() {
        let folder = Path::new(r"C:\x");
        assert_eq!(inside(folder, "DesktopBackground/a.jpg"), Some(r"C:\x\DesktopBackground\a.jpg".into()));
        assert!([r"..\a", r"C:\a", r"\a", "", r"a\..\..\b", "a:b"].iter().all(|name| inside(folder, name).is_none()));
    }
}
