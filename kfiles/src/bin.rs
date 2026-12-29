//! The Recycle Bin: what is in it, putting it back and throwing it away.

use crate::folder::Entry;
use crate::shell::{place_of, run_verb};
use kit::Win;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;

/// Stands for the bin wherever a folder is expected.
pub const PLACE: &str = "shell:RecycleBinFolder";

const ABOUT: GUID = GUID::from_u128(0x9b174b33_40ff_11d2_a27e_00c04fc30871);
const CAME_FROM: PROPERTYKEY = PROPERTYKEY { fmtid: ABOUT, pid: 2 };
const THROWN_AWAY: PROPERTYKEY = PROPERTYKEY { fmtid: ABOUT, pid: 3 };

pub fn is(folder: &Path) -> bool {
    folder.as_os_str() == PLACE
}

fn itself() -> Result<IShellItem> {
    unsafe { SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None) }
}

fn items() -> Result<Vec<IShellItem2>> {
    let mut all = Vec::new();
    unsafe {
        let list: IEnumShellItems = itself()?.BindToHandler(None, &BHID_EnumItems)?;
        let mut next = [None];
        while list.Next(&mut next, None).is_ok() {
            let Some(item) = next[0].take() else { break };
            all.push(item.cast()?);
        }
    }
    Ok(all)
}

/// For a thread of its own.
pub fn read() -> std::io::Result<Vec<Entry>> {
    unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let entries = items().map(|all| all.iter().filter_map(|item| entry(item)).collect());
        if ready {
            CoUninitialize();
        }
        entries.map_err(|e| std::io::Error::other(e.message()))
    }
}

unsafe fn entry(item: &IShellItem2) -> Option<Entry> {
    let path = place_of(&item.cast().ok()?)?;
    let about = std::fs::symlink_metadata(&path).ok()?;
    let shown = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
    let whole = shown.to_string().ok()?;
    CoTaskMemFree(Some(shown.0 as *const _));
    // Things that were deleted together with others carry their whole path.
    let mut name = whole.rsplit('\\').next()?.to_string();
    let folder = about.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
    // Windows leaves the ending out if it is set to hide endings.
    if let Some(ending) = path.extension().map(|e| format!(".{}", e.to_string_lossy())).filter(|_| !folder) {
        if !name.to_lowercase().ends_with(&ending.to_lowercase()) {
            name += &ending;
        }
    }
    let when = item.GetFileTime(&THROWN_AWAY).map_or(0, |t| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64);
    let from = item.GetString(&CAME_FROM).ok().and_then(|text| {
        let from = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        let from = PathBuf::from(from?);
        Some(from.file_name().unwrap_or(from.as_os_str()).to_string_lossy().into_owned())
    });
    Some(Entry { name, path, folder, size: about.file_size(), modified: when, attributes: 0, within: from })
}

/// Runs "undelete", "delete", "cut" and the like on what is in the bin under these paths.
pub fn command(win: Win, paths: &[PathBuf], verb: &str) -> Result<()> {
    unsafe {
        let folder: IShellFolder = itself()?.BindToHandler(None, &BHID_SFObject)?;
        let wanted = items()?.into_iter().filter(|item| item.cast().ok().and_then(|item| place_of(&item)).is_some_and(|p| paths.contains(&p)));
        let lists = wanted.map(|item| SHGetIDListFromObject(&item)).collect::<Result<Vec<_>>>()?;
        let children: Vec<*const ITEMIDLIST> = lists.iter().map(|list| ILFindLastID(*list) as *const _).collect();
        let menu: Result<IContextMenu> = folder.GetUIObjectOf(win.hwnd, &children, None);
        if let (Ok(menu), false) = (&menu, children.is_empty()) {
            run_verb(win, menu, Path::new("C:\\"), verb, false);
        }
        lists.into_iter().for_each(|list| CoTaskMemFree(Some(list as *const _)));
        menu.map(|_| ())
    }
}

/// Windows asks before it does this.
pub fn empty(win: Win) {
    let _ = unsafe { SHEmptyRecycleBinW(Some(win.hwnd), None, 0) };
}

/// Posts a message to the window whenever the bin changes.
pub struct News(u32);

impl News {
    pub fn new(win: Win, message: u32) -> Option<Self> {
        unsafe {
            let bin = SHGetIDListFromObject(&itself().ok()?).ok()?;
            let watched = SHChangeNotifyEntry { pidl: bin, fRecursive: true.into() };
            let id = SHChangeNotifyRegister(win.hwnd, SHCNRF_ShellLevel, SHCNE_ALLEVENTS.0 as i32, message, 1, &watched);
            CoTaskMemFree(Some(bin as *const _));
            (id != 0).then_some(Self(id))
        }
    }
}

impl Drop for News {
    fn drop(&mut self) {
        let _ = unsafe { SHChangeNotifyDeregister(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Ole::OleInitialize;

    /// `cargo test -p kfiles put_back -- --ignored`: throws a file of its own away and gets it back.
    #[test]
    #[ignore = "uses the Recycle Bin"]
    fn deleted_files_can_be_put_back() {
        let nowhere = Win { hwnd: HWND::default() };
        let file = std::env::temp_dir().join(format!("kfiles bin {}.txt", std::process::id()));
        std::fs::write(&file, "text").unwrap();
        unsafe { OleInitialize(None).unwrap() };
        crate::shell::command(nowhere, &[file.clone()], "delete", false);
        let wait = |done: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !done() && start.elapsed().as_secs() < 8 {
                std::thread::sleep(Duration::from_millis(20));
            }
            done()
        };
        assert!(wait(&|| !file.exists()));
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let mine = || read().unwrap().into_iter().find(|e| e.name == name);
        assert!(wait(&|| mine().is_some()));
        let entry = mine().unwrap();
        assert!(entry.size == 4 && entry.modified > 0 && entry.within.is_some(), "{entry:?}");
        command(nowhere, &[entry.path], "undelete").unwrap();
        assert!(wait(&|| file.exists()) && mine().is_none());
        std::fs::remove_file(&file).unwrap();
    }
}
