//! The Recycle Bin: what is in it, putting it back and throwing it away.

use crate::folder::{Entry, Watch};
use crate::shell::{self, place_of, run_verb, Drive};
use kit::Win;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{E_INVALIDARG, PROPERTYKEY};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;

/// Stands for the bin wherever a folder is expected.
pub const PLACE: &str = "shell:RecycleBinFolder";

const ABOUT: GUID = GUID::from_u128(0x9b174b33_40ff_11d2_a27e_00c04fc30871);
const CAME_FROM: PROPERTYKEY = PROPERTYKEY { fmtid: ABOUT, pid: 2 };
const THROWN_AWAY: PROPERTYKEY = PROPERTYKEY { fmtid: ABOUT, pid: 3 };

/// The name of its icon on the desktop.
pub const ID: &str = "{645FF040-5081-101B-9F08-00AA002F954E}";

pub fn is(folder: &Path) -> bool {
    folder.as_os_str() == PLACE || folder.to_string_lossy().strip_prefix("::") == Some(ID)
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

/// What lies in the bin under this path.
pub fn item(path: &Path) -> Result<IShellItem> {
    let all = items()?.into_iter().filter_map(|item| item.cast::<IShellItem>().ok());
    all.into_iter().find(|item| unsafe { place_of(item) }.is_some_and(|place| place == path)).ok_or(E_INVALIDARG.into())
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

/// Whether anything is in it, on any disk.
pub fn is_filled() -> bool {
    let mut about = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(None, &mut about) }.is_ok() && about.i64NumItems > 0
}

/// Posts a message to the window whenever the bin changes. What Windows itself tells about it comes from Explorer,
/// which may not be there.
pub fn watch(win: Win, message: u32) -> Vec<Watch> {
    let user = kit::program::own_user().unwrap_or_default();
    let own = |drive: Drive| {
        let all = drive.path.join("$Recycle.Bin");
        // It appears with the first file that is thrown away on that disk.
        Watch::new(&all.join(&user), win, message).or_else(|| Watch::new(&all, win, message))
    };
    shell::drives().into_iter().filter_map(own).collect()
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
