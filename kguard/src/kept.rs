//! Dangerous files that were put away. They lie where only administrators can change something, turned around
//! bit by bit so that nothing can start them, and can come back.

use crate::events::now;
use crate::journal::name_of;
use crate::known::{mark, Mark};
use std::fs::{self, File, OpenOptions};
use std::io::{copy, BufRead, BufReader, Error, Read, Result, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::*;

const HEAD: &str = "K Suite Guard";

#[derive(Clone, PartialEq, Debug)]
pub struct Kept {
    pub id: String,
    pub path: PathBuf,
    pub time: u64,
    pub size: u64,
    pub reason: String,
}

pub struct Store(pub PathBuf);

/// Turns every bit around on the way.
struct Turned<R>(R);

impl<R: Read> Read for Turned<R> {
    fn read(&mut self, room: &mut [u8]) -> Result<usize> {
        let size = self.0.read(room)?;
        room[..size].iter_mut().for_each(|byte| *byte = !*byte);
        Ok(size)
    }
}

fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

/// Opens something so that it stays where it is meanwhile. The guard may write and delete everywhere, so nobody may
/// lead it somewhere else with a folder that is a link.
fn hold(path: &Path, access: u32, share: FILE_SHARE_MODE) -> Result<File> {
    let file = OpenOptions::new().access_mode(access).share_mode(share.0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path)?;
    if name_of(&file).is_some_and(|real| same(&real, path)) { Ok(file) } else { Err(Error::other("It lies somewhere else.")) }
}

impl Store {
    /// Copies first and deletes then, so that nothing gets lost in between. Only takes the file that was looked at.
    pub fn put(&self, path: &Path, looked_at: &Mark, reason: &str) -> Result<Kept> {
        fs::create_dir_all(&self.0)?;
        let file = hold(path, GENERIC_READ.0 | DELETE.0, FILE_SHARE_READ | FILE_SHARE_DELETE)?;
        if mark(&file).as_ref() != Some(looked_at) {
            return Err(Error::other("It is another file by now."));
        }
        let (size, time) = (file.metadata()?.len(), now());
        let id = (0..).map(|n| format!("{time}-{n}")).find(|id| !self.file(id).exists()).unwrap_or_default();
        let clean = |text: &str| text.replace(['\r', '\n'], " ");
        let kept = Kept { id: id.clone(), path: path.into(), time, size, reason: clean(reason) };
        let write = || {
            let mut to = File::create(self.file(&id))?;
            write!(to, "{HEAD}\n{}\n{time}\n{size}\n{}\n\n", clean(&path.to_string_lossy()), kept.reason)?;
            copy(&mut Turned(&file), &mut to)?;
            to.sync_all()?;
            delete(&file)
        };
        if let Err(problem) = write() {
            let _ = fs::remove_file(self.file(&id));
            return Err(problem);
        }
        Ok(kept)
    }

    fn file(&self, id: &str) -> PathBuf {
        self.0.join(id).with_extension("kept")
    }

    pub fn list(&self) -> Vec<Kept> {
        let ids = fs::read_dir(&self.0).into_iter().flatten().flatten().filter_map(|entry| Some(Path::new(&entry.file_name()).file_stem()?.to_string_lossy().into_owned()));
        let mut all: Vec<Kept> = ids.filter_map(|id| self.open(&id).ok()).map(|(kept, _)| kept).collect();
        all.sort_by_key(|kept| std::cmp::Reverse(kept.time));
        all
    }

    /// What is known about it, and what was inside, to look at it without letting it go.
    pub fn open(&self, id: &str) -> Result<(Kept, impl Read)> {
        if !id.chars().all(|letter| letter.is_ascii_digit() || letter == '-') {
            return Err(Error::other("There is no such file."));
        }
        let mut file = BufReader::new(File::open(self.file(id))?);
        let mut next = || {
            let mut line = Vec::new();
            (&mut file).take(1 << 17).read_until(b'\n', &mut line)?;
            Ok::<_, Error>(String::from_utf8_lossy(&line).trim_end_matches('\n').to_string())
        };
        if next()? != HEAD {
            return Err(Error::other("It is broken."));
        }
        let kept = Kept { id: id.into(), path: next()?.into(), time: next()?.parse().unwrap_or(0), size: next()?.parse().unwrap_or(0), reason: next()? };
        next()?;
        Ok((kept, Turned(file)))
    }

    pub fn give_back(&self, id: &str) -> Result<PathBuf> {
        let (kept, mut content) = self.open(id)?;
        let folder = kept.path.parent().ok_or(Error::other("It came from nowhere."))?;
        let _held = make(folder)?;
        // Something else may have taken its place.
        let path = Some(kept.path.clone()).filter(|path| !path.exists()).unwrap_or(kept.path.with_extension(format!("back.{}", kept.path.extension().unwrap_or_default().to_string_lossy())));
        copy(&mut content, &mut OpenOptions::new().write(true).create_new(true).open(&path)?)?;
        self.delete(id)?;
        Ok(path)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.open(id)?;
        fs::remove_file(self.file(id))
    }
}

/// Makes the folders that are missing, and keeps all of them in their place while the answer exists.
fn make(folder: &Path) -> Result<Vec<File>> {
    let mut above: Vec<&Path> = folder.ancestors().collect();
    above.reverse();
    above.into_iter().map(|folder| {
        if !folder.exists() {
            fs::create_dir(folder)?;
        }
        hold(folder, FILE_READ_ATTRIBUTES.0 | FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE)
    }).collect()
}

/// Deletes what is open, and not what has its name by now.
fn delete(file: &File) -> Result<()> {
    let handle = HANDLE(file.as_raw_handle());
    let how = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_INFO_EX_FLAGS(FILE_DISPOSITION_FLAG_DELETE.0 | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0 | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0) };
    let usual = FILE_DISPOSITION_INFO { DeleteFile: true };
    unsafe {
        SetFileInformationByHandle(handle, FileDispositionInfoEx, (&raw const how).cast(), size_of_val(&how) as u32)
            // Not every kind of disk knows that one.
            .or_else(|_| SetFileInformationByHandle(handle, FileDispositionInfo, (&raw const usual).cast(), size_of_val(&usual) as u32))
    }.map_err(Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::known::find;

    fn place(name: &str) -> PathBuf {
        let place = std::env::temp_dir().join(format!("kguard {name} {}", std::process::id()));
        fs::create_dir_all(&place).unwrap();
        find(&place).unwrap().0
    }

    fn all_of(store: &Store, id: &str) -> Vec<u8> {
        let mut content = Vec::new();
        store.open(id).unwrap().1.read_to_end(&mut content).unwrap();
        content
    }

    #[test]
    fn files_go_away_and_come_back() {
        let place = place("kept");
        let (store, file) = (Store(place.join("store")), place.join("deep").join("bad one.exe"));
        fs::create_dir(place.join("deep")).unwrap();
        fs::write(&file, b"MZ\n\nbad").unwrap();
        let mut rights = fs::metadata(&file).unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(&file, rights).unwrap();
        let kept = store.put(&file, &find(&file).unwrap().1, "Takes\naccounts").unwrap();
        assert!(!file.exists());
        assert_eq!(store.list(), [kept.clone()]);
        assert!(!fs::read(store.0.join(&kept.id).with_extension("kept")).unwrap().windows(3).any(|part| part == b"MZ\n"));
        assert_eq!(all_of(&store, &kept.id), b"MZ\n\nbad");
        fs::remove_dir(place.join("deep")).unwrap();
        fs::create_dir(place.join("deep")).unwrap();
        fs::write(&file, b"another").unwrap();
        let back = store.give_back(&kept.id).unwrap();
        assert_eq!((fs::read(back).unwrap(), fs::read(&file).unwrap()), (b"MZ\n\nbad".to_vec(), b"another".to_vec()));
        assert!(store.list().is_empty() && store.delete("..\\..\\x").is_err());
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn nobody_leads_it_to_another_file() {
        let place = place("led");
        let (store, bad, dear) = (Store(place.join("store")), place.join("bad"), place.join("dear"));
        for (folder, content) in [(&bad, "evil"), (&dear, "mine")] {
            fs::create_dir(folder).unwrap();
            fs::write(folder.join("a.exe"), content).unwrap();
        }
        let (path, seen) = find(&bad.join("a.exe")).unwrap();
        fs::remove_dir_all(&bad).unwrap();
        let link = |from: &Path, to: &Path| assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/j"]).args([from, to]).output().unwrap().status.success());
        link(&bad, &dear);
        assert!(store.put(&path, &seen, "x").is_err());
        assert_eq!(fs::read(dear.join("a.exe")).unwrap(), b"mine");

        fs::remove_dir(&bad).unwrap();
        fs::create_dir(&bad).unwrap();
        fs::write(&path, "evil").unwrap();
        let kept = store.put(&path, &find(&path).unwrap().1, "x").unwrap();
        fs::remove_dir(&bad).unwrap();
        fs::remove_file(dear.join("a.exe")).unwrap();
        link(&bad, &dear);
        assert!(store.give_back(&kept.id).is_err() && !dear.join("a.exe").exists());
        assert_eq!(all_of(&store, &kept.id), b"evil", "still there");
        fs::remove_dir(&bad).unwrap();
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_file_that_changed_meanwhile_stays() {
        let place = place("changed");
        let (store, file) = (Store(place.join("store")), place.join("a.exe"));
        fs::write(&file, "evil").unwrap();
        let (_, seen) = find(&file).unwrap();
        fs::write(&file, "good").unwrap();
        assert!(store.put(&file, &seen, "x").is_err());
        assert_eq!((fs::read(&file).unwrap(), store.list().len()), (b"good".to_vec(), 0));
        fs::remove_dir_all(place).unwrap();
    }
}
