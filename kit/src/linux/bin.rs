//! The bin that all desktops of Linux share, as freedesktop.org describes it.

use super::{places, uri};
use crate::clock;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Result, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

/// Something in a bin.
#[derive(Clone, PartialEq, Debug)]
pub struct Gone {
    /// Where it lies now, and the note about it.
    pub file: PathBuf,
    note: PathBuf,
    /// Where it was.
    pub was: PathBuf,
    /// Local time: "2027-01-01T20:15:00".
    pub when: String,
}

struct Bin {
    folder: PathBuf,
    /// The drive that it is for. Without one it is that of the user's own folder.
    top: Option<PathBuf>,
}

fn own() -> Bin {
    Bin { folder: places::own_data().join("Trash"), top: None }
}

/// The drive that a file is on, by the last folder above it that is still on the same one.
fn top_of(path: &Path) -> Option<PathBuf> {
    let drive = fs::symlink_metadata(path).ok()?.dev();
    path.ancestors().skip(1).take_while(|above| fs::metadata(above).is_ok_and(|about| about.dev() == drive)).last().map(Path::to_path_buf)
}

/// The one whose bin it is, also while an administrator does something for them.
fn user() -> u32 {
    std::env::var("PKEXEC_UID").ok().and_then(|user| user.parse().ok()).unwrap_or_else(|| rustix::process::getuid().as_raw())
}

/// The bins of a drive: one that an administrator made for everybody, and one of the user's own.
fn bins_of(top: &Path) -> impl Iterator<Item = PathBuf> {
    const STICKY: u32 = 0o1000;
    let (user, shared) = (user(), top.join(".Trash"));
    let is_safe = fs::symlink_metadata(&shared).is_ok_and(|about| about.is_dir() && about.mode() & STICKY != 0);
    let shared = is_safe.then(|| shared.join(user.to_string()));
    shared.into_iter().chain([top.join(format!(".Trash-{user}"))])
}

fn bin_for(path: &Path) -> Bin {
    let drive = |path: &Path| fs::metadata(path).map(|about| about.dev()).ok();
    let home = own();
    let at_home = home.folder.ancestors().find_map(drive);
    let Some(top) = top_of(path).filter(|_| fs::symlink_metadata(path).map(|about| about.dev()).ok() != at_home) else { return home };
    match bins_of(&top).find(|folder| make(folder).is_ok()) {
        Some(folder) => Bin { folder, top: Some(top) },
        None => home,
    }
}

fn make(folder: &Path) -> Result<()> {
    ["files", "info"].iter().try_for_each(|part| fs::DirBuilder::new().recursive(true).mode(0o700).create(folder.join(part)))
}

/// Moves something into the bin. It stays where it is if that fails.
pub fn put(path: &Path) -> Result<Gone> {
    let path = std::path::absolute(path)?;
    let bin = bin_for(&path);
    make(&bin.folder)?;
    let now = clock::local(clock::now());
    let when = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond);
    let inside = bin.top.as_ref().and_then(|top| path.strip_prefix(top).ok()).unwrap_or(&path);
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={when}\n", uri::of_path(inside).trim_start_matches("file://"));
    let name = path.file_name().ok_or(ErrorKind::InvalidInput)?.to_string_lossy().into_owned();
    for number in 1.. {
        let name = if number == 1 { name.clone() } else { numbered(&name, number) };
        let (file, note) = (bin.folder.join("files").join(&name), bin.folder.join("info").join(name + ".trashinfo"));
        let mut open = match OpenOptions::new().write(true).create_new(true).open(&note) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            open => open?,
        };
        let moved = open.write_all(text.as_bytes()).and_then(|_| if fs::symlink_metadata(&file).is_ok() { Err(ErrorKind::AlreadyExists.into()) } else { fs::rename(&path, &file) });
        if let Err(error) = moved {
            let _ = fs::remove_file(&note);
            if error.kind() == ErrorKind::AlreadyExists {
                continue;
            }
            return Err(error);
        }
        return Ok(Gone { file, note, was: path, when });
    }
    unreachable!()
}

fn numbered(name: &str, number: u32) -> String {
    match name.split_once('.').filter(|(stem, _)| !stem.is_empty()) {
        Some((stem, ending)) => format!("{stem} {number}.{ending}"),
        None => format!("{name} {number}"),
    }
}

fn every() -> Vec<Bin> {
    let places = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let tops = places.lines().filter_map(|line| line.split(' ').nth(4)).filter(|top| !["/proc", "/sys", "/dev", "/run/user"].iter().any(|own| top.starts_with(own)));
    let others = tops.flat_map(|top| {
        let top = PathBuf::from(top.replace("\\040", " "));
        bins_of(&top).map(|folder| Bin { folder, top: Some(top.clone()) }).collect::<Vec<_>>()
    });
    [own()].into_iter().chain(others).collect()
}

/// Everything in the bins, those of other drives included.
pub fn all() -> Vec<Gone> {
    every().iter().flat_map(listed).collect()
}

/// The folders with what was thrown away. That of the user is made if it is not there yet.
pub fn folders() -> Vec<PathBuf> {
    let _ = make(&own().folder);
    every().into_iter().map(|bin| bin.folder.join("files")).filter(|folder| folder.is_dir()).collect()
}

/// The note about something that lies in a bin itself.
pub fn note_of(file: &Path) -> Option<PathBuf> {
    let (name, files) = (file.file_name()?, file.parent()?);
    let mut note = name.to_os_string();
    note.push(".trashinfo");
    (files.file_name()? == "files").then(|| files.with_file_name("info").join(note))
}

fn listed(bin: &Bin) -> Vec<Gone> {
    let notes = fs::read_dir(bin.folder.join("info")).into_iter().flatten().flatten().map(|entry| entry.path());
    notes.filter_map(|note| {
        let file = bin.folder.join("files").join(note.file_stem()?);
        fs::symlink_metadata(&file).ok()?;
        let text = fs::read_to_string(&note).ok()?;
        let line = |name: &str| text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
        let was = uri::to_path(&format!("file:///{}", line("Path")?.trim_start_matches('/')))?;
        let was = match &bin.top {
            Some(top) if !line("Path")?.starts_with('/') => top.join(was.strip_prefix("/").ok()?),
            _ => was,
        };
        Some(Gone { file, note, was, when: line("DeletionDate").unwrap_or_default().into() })
    }).collect()
}

impl Gone {
    /// Puts it back where it was, or beside what is there now.
    pub fn restore(&self) -> Result<PathBuf> {
        let folder = self.was.parent().ok_or(ErrorKind::InvalidInput)?;
        fs::create_dir_all(folder)?;
        let name = self.was.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let free = (1..).map(|number| folder.join(if number == 1 { name.clone() } else { numbered(&name, number) })).find(|path| fs::symlink_metadata(path).is_err());
        let to = free.ok_or(ErrorKind::AlreadyExists)?;
        fs::rename(&self.file, &to)?;
        let _ = fs::remove_file(&self.note);
        Ok(to)
    }

    /// Deletes it for good.
    pub fn delete(&self) -> Result<()> {
        let is_folder = fs::symlink_metadata(&self.file).is_ok_and(|about| about.is_dir());
        if is_folder { fs::remove_dir_all(&self.file) } else { fs::remove_file(&self.file) }?;
        fs::remove_file(&self.note)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_thrown_away_comes_back() {
        let folder = PathBuf::from(std::env::var_os("HOME").unwrap()).join(format!("kit bin {}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("K\u{FC}che 100%.tar.gz");
        fs::write(&path, "one").unwrap();
        let first = put(&path).unwrap();
        fs::write(&path, "two").unwrap();
        let second = put(&path).unwrap();
        assert!(!path.exists() && first.file != second.file);
        let all = all();
        assert!(all.contains(&first) && all.contains(&second), "{all:?}");
        assert_eq!(second.restore().unwrap(), path);
        assert_eq!(first.restore().unwrap(), folder.join("K\u{FC}che 100% 2.tar.gz"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        fs::create_dir(folder.join("more")).unwrap();
        fs::write(folder.join("more/a"), "").unwrap();
        let more = put(&folder.join("more")).unwrap();
        more.delete().unwrap();
        assert!(!more.file.exists() && !super::all().contains(&more));
        fs::remove_dir_all(folder).unwrap();
    }

    /// Needs a drive of its own at /dev/shm, as nearly every Linux has.
    #[test]
    fn other_drives_have_their_own() {
        let path = PathBuf::from(format!("/dev/shm/kit bin {}", std::process::id()));
        fs::write(&path, "x").unwrap();
        let gone = put(&path).unwrap();
        assert!(gone.file.starts_with("/dev/shm"), "{gone:?}");
        assert_eq!(gone.restore().unwrap(), path);
        fs::remove_file(path).unwrap();
    }
}
