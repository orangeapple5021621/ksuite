//! Older versions of a file or folder: in the restore points of Windows, and among the copies of "File History".

use super::{slowly, work};
use crate::dates;
use crate::pages::tools::backups;
use crate::rows::{Group, Row};
use std::fs::{self, Metadata};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::GetVolumeInformationW;

const SIGN: &str = "\u{E81C}";
/// How many are listed.
const LISTED: usize = 15;
/// Windows numbers its restore points anew with each start, and keeps up to 64 for a drive.
const NUMBERS: std::ops::RangeInclusive<u32> = 1..=512;

struct Version {
    when: u64,
    /// Of a file.
    size: Option<u64>,
    place: PathBuf,
    source: &'static str,
}

pub fn group(path: &Path, about: &Metadata) -> Option<Group> {
    let (drive, inside) = split(path)?;
    let mut all = Vec::new();
    for shadow in shadows(&drive) {
        let place = Path::new(&shadow).join(inside);
        let Ok(old) = fs::symlink_metadata(&place).map(|old| (old.is_dir(), old.last_write_time(), old.len())) else { continue };
        let (when, size) = if old.0 { (age(Path::new(&shadow)).max(old.1), None) } else { (old.1, Some(old.2)) };
        if old.0 == about.is_dir() {
            all.push(Version { when, size, place, source: "Restore point" });
        }
    }
    let copies = slowly("copies", || backups::all_copies().map_or(String::new(), |folder| folder.to_string_lossy().into_owned())).filter(|folder| !folder.is_empty());
    let copies = copies.map(|folder| Path::new(&folder).join(&drive[..1]).join(inside));
    if let Some(copy) = copies.as_deref().filter(|_| !about.is_dir()) {
        all.extend(kept_beside(copy).into_iter().map(|(place, when, size)| Version { when, size: Some(size), place, source: "File History" }));
    }
    all.sort_by_key(|version| (std::cmp::Reverse(version.when), version.size));
    all.dedup_by_key(|version| (version.when, version.size));
    all.retain(|version| version.size.is_none_or(|size| (version.when, size) != (about.last_write_time(), about.len())));

    let mut rows: Vec<Row> = all.into_iter().take(LISTED).map(|version| row(path, version)).collect();
    if let Some(folder) = copies.filter(|folder| about.is_dir() && folder.is_dir()) {
        rows.push(Row::link("\u{E8B7}", "What File History has of it", folder.to_string_lossy()).note("Every version has its date in its name"));
    }
    if rows.is_empty() {
        rows.push(Row::value(SIGN, "There are none", "").note("Windows keeps some with every restore point, and with File History"));
    }
    Some(Group::new("Earlier versions", rows))
}

fn row(path: &Path, version: Version) -> Row {
    let about = version.size.map(kit::amount).into_iter().chain([version.source.into()]).collect::<Vec<_>>().join("  \u{B7}  ");
    let to = beside(path, version.when);
    Row::button(SIGN, dates::moment(version.when), "Get it back", move || {
        let (from, to) = (version.place.clone(), to.clone());
        work("Gets it back\u{2026}", move || match bring(&from, &to) {
            Ok(()) => {
                kit::show_in_folder(&to);
                String::new()
            }
            Err(_) => "It could not be brought back. Is there room for it, and may you write into its folder?".into(),
        });
    }).note(about)
}

/// `C:\` and what comes after it.
fn split(path: &Path) -> Option<(String, &str)> {
    let (drive, inside) = path.to_str()?.split_at_checked(3)?;
    (drive.ends_with(":\\") && !inside.is_empty()).then(|| (drive.into(), inside))
}

/// It goes next to the one of today, so that nothing is lost: `a (2026-12-31 11.27).txt`
fn beside(path: &Path, when: u64) -> PathBuf {
    let time = dates::here(when);
    let when = format!(" ({}-{:02}-{:02} {:02}.{:02})", time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute);
    let part = |part: Option<&std::ffi::OsStr>| part.unwrap_or_default().to_string_lossy().into_owned();
    let name = match path.extension().filter(|_| !path.is_dir()) {
        Some(ending) => format!("{}{when}.{}", part(path.file_stem()), ending.to_string_lossy()),
        None => part(path.file_name()) + &when,
    };
    path.with_file_name(name)
}

/// The restore points of a drive, as folders. Everybody may read there what they may read on the drive itself.
fn shadows(drive: &str) -> Vec<String> {
    let own = number(drive);
    let all = NUMBERS.map(|number| format!(r"\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopy{number}\"));
    all.filter(|shadow| own.is_some() && number(shadow) == own).collect()
}

fn number(volume: &str) -> Option<u32> {
    let mut number = 0;
    unsafe { GetVolumeInformationW(&HSTRING::from(volume), None, Some(&mut number), None, None, None) }.ok()?;
    Some(number)
}

/// Only administrators may ask when a restore point was made, but some folders change all the time.
fn age(shadow: &Path) -> u64 {
    let busy = [r"Windows\Temp", r"Windows\Prefetch", r"Windows\System32\LogFiles\WMI", r"Windows\ServiceState\EventLog\Data", "ProgramData"];
    busy.iter().filter_map(|folder| fs::metadata(shadow.join(folder)).ok()).map(|about| about.last_write_time()).max().unwrap_or(0)
}

/// The copies of a file with the time in their name: `a (2026_12_30 09_28_45 UTC).txt`
fn kept_beside(file: &Path) -> Vec<(PathBuf, u64, u64)> {
    let is_one = |name: &str| {
        let ending = file.extension().map(|ending| format!(".{}", ending.to_string_lossy())).unwrap_or_default();
        let when = file.file_stem().and_then(|stem| name.strip_prefix(&*stem.to_string_lossy())?.strip_suffix(&ending)?.strip_prefix(" (")?.strip_suffix(" UTC)"));
        when.is_some_and(|when| when.len() == 19 && when.starts_with(|digit: char| digit.is_ascii_digit()))
    };
    let all = file.parent().and_then(|folder| fs::read_dir(folder).ok()).into_iter().flatten().flatten();
    all.filter(|entry| is_one(&entry.file_name().to_string_lossy())).filter_map(|entry| {
        let about = entry.metadata().ok()?;
        Some((entry.path(), about.last_write_time(), about.len()))
    }).collect()
}

/// Whatever is there by that name already came from here before.
fn bring(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Ok(());
    }
    if !from.symlink_metadata()?.is_dir() {
        return fs::copy(from, to).map(|_| ()).inspect_err(|_| _ = fs::remove_file(to));
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)?.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_symlink())) {
        bring(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_goes_next_to_the_file() {
        let when = dates::from_wmi("20261231112714.000000+000").unwrap();
        assert_eq!(split(Path::new(r"C:\a\b.txt")), Some((r"C:\".into(), r"a\b.txt")));
        assert!(split(Path::new(r"C:\")).is_none() && split(Path::new(r"\\pc\share\a.txt")).is_none());
        let name = beside(Path::new(r"C:\a\b.tar.gz"), when).to_string_lossy().into_owned();
        assert!(name.starts_with(r"C:\a\b.tar (2026-12-31 ") && name.ends_with(").gz") && !name[3..].contains(':'), "{name}");
    }

    #[test]
    fn copies_are_known_by_their_name_and_come_back_whole() {
        let folder = std::env::temp_dir().join(format!("earlier{}", std::process::id()));
        let inner = folder.join("from").join("inner");
        fs::create_dir_all(&inner).unwrap();
        for name in ["a (2026_12_30 09_28_45 UTC).txt", "a (2026_12_31 09_28_45 UTC).txt", "a (2).txt", "ab (2026_12_31 09_28_45 UTC).txt", "a (2026_12_31 09_28_45 UTC).png", "a.txt"] {
            fs::write(inner.join(name), name).unwrap();
        }
        assert_eq!(kept_beside(&inner.join("a.txt")).len(), 2);
        let to = folder.join("to");
        bring(&folder.join("from"), &to).unwrap();
        assert_eq!(fs::read_to_string(to.join("inner").join("a.txt")).unwrap(), "a.txt");
        assert!(bring(&folder.join("nothing"), &folder.join("b")).is_err() && bring(&folder.join("from"), &to).is_ok());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_drive_that_is_not_there_has_no_shadows() {
        assert!(number(r"\\?\GLOBALROOT\Device\Nothing1\").is_none() && shadows(r"\\?\GLOBALROOT\Device\Nothing1\").is_empty());
    }
}
