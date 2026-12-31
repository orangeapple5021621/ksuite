//! Finding the files that a program shows, one after the other as Files shows them or all of the user's.

use crate::Win;
use std::cmp::Ordering;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::core::{GUID, HSTRING};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::*;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Folder {
    pub files: Vec<PathBuf>,
    pub at: usize,
}

fn by_name(a: &Path, b: &Path) -> Ordering {
    let name = |path: &Path| HSTRING::from(path.file_name().unwrap_or_default());
    unsafe { StrCmpLogicalW(&name(a), &name(b)) }.cmp(&0)
}

impl Folder {
    /// Several files are only shown themselves, a single one with all beside it.
    pub fn of(paths: &[PathBuf], is_ours: fn(&Path) -> bool) -> Self {
        match paths {
            [one] if one.is_dir() => Self::beside(one, None, is_ours),
            [one] => Self::beside(one.parent().unwrap_or(one), Some(one), is_ours),
            _ => Self { files: paths.iter().filter(|path| path.is_file()).cloned().collect(), at: 0 },
        }
    }

    fn beside(folder: &Path, shown: Option<&PathBuf>, is_ours: fn(&Path) -> bool) -> Self {
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path())
            .filter(|path| is_ours(path) || Some(path) == shown).collect();
        // Somebody may have asked for it by another way of writing its name.
        files.extend(shown.filter(|shown| shown.is_file() && !files.iter().any(|file| is_same(file, shown))).cloned());
        files.sort_by(|a, b| by_name(a, b));
        let at = shown.and_then(|shown| files.iter().position(|file| is_same(file, shown))).unwrap_or(0);
        Self { files, at }
    }

    pub fn now(&self) -> Option<&PathBuf> {
        self.files.get(self.at)
    }

    /// The one that many places on, around the end.
    pub fn next(&self, by: isize) -> Option<usize> {
        let count = self.files.len() as isize;
        (count > 0).then(|| (self.at as isize + by).rem_euclid(count) as usize)
    }

    /// Takes the current one out and goes on to what comes after it.
    pub fn lose(&mut self) {
        if self.at < self.files.len() {
            self.files.remove(self.at);
            self.at = self.at.min(self.files.len().saturating_sub(1));
        }
    }

    /// Takes over what the folder has become, but stays with the one that is shown.
    pub fn follow(&mut self, new: Folder) {
        let at = self.now().and_then(|now| new.files.iter().position(|file| is_same(file, now)));
        *self = Folder { at: at.unwrap_or(self.at.min(new.files.len().saturating_sub(1))), ..new };
    }
}

/// One of the folders that Windows keeps for the user.
pub fn known(which: &GUID) -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(which, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(path.0.cast()));
        text
    }
}

/// A name that nothing in the folder has yet: `Name.txt`, then `Name 2.txt`.
pub fn free(folder: &Path, name: &str, ending: &str) -> PathBuf {
    let named = |name: &str| folder.join(format!("{name}.{ending}"));
    let first = named(name);
    if !first.exists() {
        return first;
    }
    (2..).map(|i| named(&format!("{name} {i}"))).find(|path| !path.exists()).unwrap_or(first)
}

/// Moves a file into the bin. False if it is still there.
pub fn to_bin(owner: Option<Win>, path: &Path) -> bool {
    let bin = || unsafe {
        let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        if let Some(owner) = owner {
            work.SetOwnerWindow(owner.hwnd)?;
        }
        // Without room in the bin Windows asks before it is gone for good.
        work.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE)?;
        work.DeleteItem(&SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path), None)?, None)?;
        work.PerformOperations()
    };
    bin().is_ok() && !path.exists()
}

/// Every file of a kind in a folder and those inside it, with when it was last changed.
pub fn all_in(folder: &Path, is_ours: fn(&Path) -> bool) -> Vec<(u64, PathBuf)> {
    const MOST: usize = 50_000;
    const DEEPEST: usize = 12;
    const NOT_THERE: u32 = 0x40_0000 | 0x1000;
    const HIDDEN: u32 = 2 | 4;
    const ELSEWHERE: u32 = 0x400;
    let (mut found, mut folders) = (Vec::new(), vec![(folder.to_path_buf(), 0)]);
    while let Some((folder, deep)) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(about) = entry.metadata() else { continue };
            // What is only in the cloud would be fetched to be shown, and links can lead around in circles.
            let kind = about.file_attributes();
            if kind & (HIDDEN | NOT_THERE) != 0 {
                continue;
            }
            let path = entry.path();
            if about.is_dir() {
                if deep < DEEPEST && kind & ELSEWHERE == 0 {
                    folders.push((path, deep + 1));
                }
            } else if is_ours(&path) && found.len() < MOST {
                found.push((about.last_write_time(), path));
            }
        }
    }
    found
}

fn is_same(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_ours(path: &Path) -> bool {
        path.extension().is_some_and(|kind| ["png", "jpg", "webp"].iter().any(|ours| kind.eq_ignore_ascii_case(ours)))
    }

    #[test]
    fn a_folder_is_gone_through_in_order() {
        let folder = std::env::temp_dir().join(format!("kit folder {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["p10.png", "p9.JPG", "a.txt", "P1.webp", "odd.xyz"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let names = |all: &Folder| all.files.iter().map(|file| file.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        let mut all = Folder::of(&[folder.join("p9.jpg")], is_ours);
        assert_eq!((names(&all), all.at), (vec!["P1.webp".into(), "p9.JPG".into(), "p10.png".into()], 1));
        assert_eq!((all.next(1), all.next(2), all.next(-2)), (Some(2), Some(0), Some(2)));
        assert_eq!(names(&Folder::of(&[folder.join("odd.xyz")], is_ours)).len(), 4, "what was asked for is shown whatever it is called");
        assert_eq!(Folder::of(&[folder.join("p10.png"), folder.join("P1.webp"), folder.join("gone.png")], is_ours).files.len(), 2);
        all.lose();
        assert_eq!(all.now().unwrap().file_name().unwrap(), "p10.png");
        std::fs::remove_file(folder.join("P1.webp")).unwrap();
        all.follow(Folder::of(&[folder.clone()], is_ours));
        assert_eq!((names(&all), all.at), (vec!["p9.JPG".into(), "p10.png".into()], 1));
        (0..5).for_each(|_| all.lose());
        assert_eq!((all.now(), all.next(1)), (None, None));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
