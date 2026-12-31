//! The drives, and what on them can go.

use super::Page;
use crate::admin;
use crate::rows::{Group, Row};
use crate::worker;
use kit::registry::{number, set_number, USER};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use windows::core::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::UI::Shell::*;

const SENSE: &str = r"Software\Microsoft\Windows\CurrentVersion\StorageSense\Parameters\StoragePolicy";
const GIGA: f64 = (1u64 << 30) as f64;
pub const ABOUT: &str = "Temporary files, the Recycle Bin, and what newer updates have replaced";
/// Programs that run may still need what they put aside lately.
const OLD: Duration = Duration::from_secs(24 * 60 * 60);

/// What the Recycle Bin of each drive may do, by the name that Windows has for the drive.
const BINS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume";
/// How many hundredths of a drive the bin may fill.
const SHARES: [u32; 5] = [1, 3, 5, 10, 20];

/// How much of the temporary files is old, once it was counted.
static SPARE: Mutex<Option<u64>> = Mutex::new(None);
static CLEANING: Mutex<bool> = Mutex::new(false);

pub fn read() -> Vec<Group> {
    let spare = *SPARE.lock().unwrap();
    if spare.is_none() {
        count();
    }
    let temporary = Row::careful("\u{E74D}", "Temporary files", "Delete", || {
        let _ = old_files(&std::env::temp_dir(), &mut |file, _| _ = std::fs::remove_file(file));
        *SPARE.lock().unwrap() = None;
    });
    let mut bin = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    let _ = unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut bin) };
    let recycled = Row::careful("\u{E74D}", "Recycle Bin", "Empty", || {
        let _ = unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) };
    });
    let leftovers = if *CLEANING.lock().unwrap() {
        Row::value("\u{E895}", "Leftovers of Windows updates", "Cleaning\u{2026}").note("Takes a few minutes")
    } else {
        Row::button("\u{E895}", "Leftovers of Windows updates", "Clean", clean_updates).note("Files that newer updates have replaced")
    };
    vec![
        Group::new("Drives", drives()),
        Group::new("What can go", vec![
            temporary.note(spare.map_or("Counting\u{2026}".into(), |bytes| format!("{} that no program has touched since yesterday", size(bytes)))),
            recycled.note(match bin.i64NumItems {
                0 => "Empty".into(),
                1 => format!("1 thing, {}", size(bin.i64Size as u64)),
                things => format!("{things} things, {}", size(bin.i64Size as u64)),
            }),
            leftovers,
        ]),
        Group::new("Recycle Bin", bin_rows()),
        Group::new("By itself", vec![
            Row::switch("\u{E823}", "Clean up when space runs low", number(USER, SENSE, "01") == Some(1), |on| {
                set_number(SENSE, "01", on as u32);
                set_number(SENSE, "04", on as u32);
            }).note("Temporary files and what lay in the Recycle Bin for a month"),
        ]),
    ]
}

/// Counting can take seconds, so the page is shown before it is done.
fn count() {
    std::thread::spawn(|| {
        let mut bytes = 0;
        let _ = old_files(&std::env::temp_dir(), &mut |_, size| bytes += size);
        *SPARE.lock().unwrap() = Some(bytes);
        worker::load(Page::Storage);
    });
}

fn clean_updates() {
    *CLEANING.lock().unwrap() = true;
    std::thread::spawn(|| {
        admin::ask(&["clean updates"]);
        *CLEANING.lock().unwrap() = false;
        worker::load(Page::Storage);
    });
}

/// Calls `found` with every old file and its size, without following links to other places.
fn old_files(folder: &Path, found: &mut impl FnMut(&Path, u64)) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)?.flatten() {
        let Ok(about) = entry.metadata() else { continue };
        if about.is_dir() {
            let _ = old_files(&entry.path(), found);
        } else if about.is_file() && about.modified().is_ok_and(|then| SystemTime::now().duration_since(then).is_ok_and(|age| age > OLD)) {
            found(&entry.path(), about.len());
        }
    }
    Ok(())
}

fn drives() -> Vec<Row> {
    let present = unsafe { GetLogicalDrives() };
    let drive = |i: u8| {
        let letter = (b'A' + i) as char;
        let root = format!(r"{letter}:\");
        let place = HSTRING::from(root.as_str());
        let (mut free, mut total, mut label) = (0u64, 0u64, [0u16; 64]);
        unsafe {
            // Discs and network drives can take seconds to answer.
            if GetDriveTypeW(&place) != 3 {
                return None;
            }
            GetDiskFreeSpaceExW(&place, None, Some(&mut total), Some(&mut free)).ok()?;
            let _ = GetVolumeInformationW(&place, Some(&mut label), None, None, None, None);
        }
        let label = String::from_utf16_lossy(&label).trim_end_matches('\0').to_string();
        let name = if label.is_empty() { format!("Drive {letter}") } else { format!("{label} ({letter})") };
        let full = 1.0 - free as f32 / total.max(1) as f32;
        Some(Row::meter("\u{EDA2}", name, full, format!("{} free of {}", size(free), size(total))))
    };
    (0..26).filter(|i| present >> i & 1 == 1).filter_map(drive).collect()
}

/// The settings for each drive that has a bin, and how many megabytes the drive has.
fn bins() -> Vec<(String, u32)> {
    let present = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| present >> i & 1 == 1).filter_map(|i| {
        let place = HSTRING::from(format!(r"{}:\", (b'A' + i) as char));
        let (mut name, mut total) = ([0u16; 64], 0u64);
        unsafe {
            if GetDriveTypeW(&place) != 3 {
                return None;
            }
            GetVolumeNameForVolumeMountPointW(&place, &mut name).ok()?;
            GetDiskFreeSpaceExW(&place, None, Some(&mut total), None).ok()?;
        }
        let name = String::from_utf16_lossy(&name);
        let id = &name[name.find('{')?..=name.find('}')?];
        Some((format!(r"{BINS}\{id}"), (total >> 20) as u32))
    }).collect()
}

fn bin_rows() -> Vec<Row> {
    let bins = bins();
    let is_used = bins.iter().all(|(key, _)| number(USER, key, "NukeOnDelete") != Some(1));
    let mut rows = vec![Row::switch("\u{E74D}", "Deleted files go to the bin first", is_used, {
        let bins = bins.clone();
        move |on| bins.iter().for_each(|(key, _)| set_number(key, "NukeOnDelete", !on as u32))
    }).note("Otherwise they are gone at once")];
    if is_used {
        let shares = bins.iter().filter_map(|(key, total)| Some(number(USER, key, "MaxCapacity")? as f32 * 100.0 / (*total).max(1) as f32));
        let most = shares.fold(0.0, f32::max);
        let distance = |share: &u32| (*share as f32 - most).abs();
        let chosen = (0..SHARES.len()).min_by(|a, b| distance(&SHARES[*a]).total_cmp(&distance(&SHARES[*b]))).filter(|_| most > 0.0).unwrap_or(2);
        let names = SHARES.map(|share| format!("{share}% of each drive")).to_vec();
        rows.push(Row::pick("\u{EDA2}", "Room for the bin", names, chosen, move |i| {
            bins.iter().for_each(|(key, total)| set_number(key, "MaxCapacity", (*total as u64 * SHARES[i] as u64 / 100) as u32));
        }).note("When it is full, what was deleted first goes for good"));
    }
    rows
}

fn size(bytes: u64) -> String {
    match bytes as f64 / GIGA {
        giga if giga >= 1000.0 => format!("{:.1} TB", giga / 1024.0),
        giga if giga >= 10.0 => format!("{giga:.0} GB"),
        giga if giga >= 1.0 => format!("{giga:.1} GB"),
        giga => format!("{:.0} MB", giga * 1024.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_well() {
        assert_eq!([2_000_398_934_016, 42 << 30, 3 << 29, 5 << 20, 0].map(size), ["1.8 TB", "42 GB", "1.5 GB", "5 MB", "0 MB"]);
    }

    #[test]
    fn only_old_files_go() {
        let folder = std::env::temp_dir().join(format!("ksettings spare {}", std::process::id()));
        std::fs::create_dir_all(folder.join("inside")).unwrap();
        let (old, new) = (folder.join(r"inside\old.txt"), folder.join("new.txt"));
        std::fs::write(&new, "new").unwrap();
        std::fs::write(&old, "old!").unwrap();
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(SystemTime::now() - OLD * 2).unwrap();
        let mut found = Vec::new();
        old_files(&folder, &mut |file, size| found.push((file.to_path_buf(), size))).unwrap();
        assert_eq!(found, [(old, 4)]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
