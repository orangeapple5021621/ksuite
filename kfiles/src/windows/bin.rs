//! The Recycle Bin: what is in it, putting it back and throwing it away.

use crate::folder::Entry;
use crate::native::shell::{self, place_of, run_verb, Drive};
use crate::native::watch::Watch;
use crate::progress::Progress;
use crate::work;
use kit::{registry, Dialog, Win};
use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, FILE_ATTRIBUTE_DIRECTORY};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;

/// What it is called.
pub const NAME: &str = "Recycle Bin";

pub const NOTHING: &str = "The Recycle Bin is empty";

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

/// Whether something lies in the bin of any drive.
pub fn holds(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str().eq_ignore_ascii_case("$Recycle.Bin"))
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

/// Everything that lies in the bin, by the path it has there.
pub fn by_place() -> HashMap<PathBuf, IShellItem> {
    let all = items().unwrap_or_default().into_iter().filter_map(|item| item.cast::<IShellItem>().ok());
    all.filter_map(|item| Some((unsafe { place_of(&item) }?, item))).collect()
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
    let from = came_from(item).map(|from| from.file_name().unwrap_or(from.as_os_str()).to_string_lossy().into_owned());
    Some(Entry { name, path, folder, size: about.file_size(), modified: when, attributes: 0, within: from })
}

/// The folder that something in the bin was in.
unsafe fn came_from(item: &IShellItem2) -> Option<PathBuf> {
    let text = item.GetString(&CAME_FROM).ok()?;
    let from = text.to_string().ok();
    CoTaskMemFree(Some(text.0 as *const _));
    from.map(PathBuf::from)
}

/// Puts things back, throws them away for good, or runs a verb of Windows on what is in the bin under these paths.
pub fn command(win: Win, paths: &[PathBuf], verb: &str) -> Result<()> {
    let wanted = items()?.into_iter().filter(|item| item.cast().ok().and_then(|item| unsafe { place_of(&item) }).is_some_and(|place| paths.contains(&place)));
    if let "undelete" | "delete" = verb {
        let known: Vec<(PathBuf, PathBuf)> = wanted.filter_map(|item| unsafe {
            let entry = entry(&item)?;
            Some((entry.path, came_from(&item)?.join(entry.name)))
        }).collect();
        if verb == "undelete" {
            work::restore(win, known);
        } else {
            let (paths, names) = known.into_iter().unzip();
            work::erase(win, paths, names);
        }
        return Ok(());
    }
    unsafe {
        let folder: IShellFolder = itself()?.BindToHandler(None, &BHID_SFObject)?;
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

/// Asks, and then throws everything in it away for good.
pub fn empty() {
    let about = about();
    if about.i64NumItems <= 0 {
        return;
    }
    let much = if about.i64NumItems == 1 { "One item".into() } else { format!("{} items", about.i64NumItems) };
    let text = format!("{much} with {} go away. Nobody can bring them back after that.", kit::amount(about.i64Size as u64));
    if Dialog::new("Empty the Recycle Bin?", text).buttons(&["Empty", "Cancel"]).warns().ask(None).button == 0 {
        work::aside(move || {
            let progress = Progress::start("Emptying the Recycle Bin");
            progress.name(&kit::amount(about.i64Size as u64));
            let _ = unsafe { SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) };
        });
    }
}

fn about() -> SHQUERYRBINFO {
    let mut about = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    let _ = unsafe { SHQueryRecycleBinW(None, &mut about) };
    about
}

/// Whether anything is in it, on any disk.
pub fn is_filled() -> bool {
    about().i64NumItems > 0
}

/// How many bytes the bin of the drive with this file holds, or None if the drive has none.
fn capacity(path: &Path) -> Option<u64> {
    const VOLUMES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume";
    const MEGABYTE: u64 = 1 << 20;
    const LARGE: u64 = 40 << 30;
    let (mut root, mut volume, mut total) = ([0u16; 261], [0u16; 64], 0);
    unsafe {
        GetVolumePathNameW(&HSTRING::from(path.as_os_str()), &mut root).ok()?;
        GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut volume).ok()?;
        GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&mut total), None).ok()?;
    }
    let volume = String::from_utf16_lossy(&volume);
    let key = format!(r"{VOLUMES}\{}", &volume[volume.find('{')?..=volume.find('}')?]);
    let setting = |name| registry::number(registry::USER, &key, name);
    if setting("NukeOnDelete") == Some(1) {
        return None;
    }
    // Unless the user chose something, it is a tenth of the first 40 GB and a twentieth of the rest.
    Some(setting("MaxCapacity").map_or(total.min(LARGE) / 10 + total.saturating_sub(LARGE) / 20, |megabytes| megabytes as u64 * MEGABYTE))
}

/// Whether this can go into the bin. Where there is none at all, Windows says so itself.
pub fn has_room(path: &Path) -> bool {
    capacity(path).is_none_or(|most| is_at_most(path, &mut { most }))
}

/// Takes everything in it off what is left, and stops as soon as that is not enough.
fn is_at_most(path: &Path, left: &mut u64) -> bool {
    let Ok(about) = path.symlink_metadata() else { return true };
    if about.is_dir() {
        return std::fs::read_dir(path).into_iter().flatten().flatten().all(|child| is_at_most(&child.path(), left));
    }
    let rest = left.checked_sub(about.len());
    *left = rest.unwrap_or(0);
    rest.is_some()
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
    shell::drives().into_iter().filter(|drive| drive.total > 0).filter_map(own).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Ole::OleInitialize;

    #[test]
    fn what_is_too_large_is_known_beforehand() {
        let folder = std::env::temp_dir().join(format!("kfiles room {}", std::process::id()));
        std::fs::create_dir_all(folder.join("in")).unwrap();
        std::fs::write(folder.join("a"), [0; 100]).unwrap();
        std::fs::write(folder.join("in/b"), [0; 50]).unwrap();
        assert!(is_at_most(&folder, &mut 150) && !is_at_most(&folder, &mut 149) && is_at_most(&folder.join("in"), &mut 50));
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(capacity(&std::env::temp_dir()).is_none_or(|bytes| bytes > 0) && capacity(Path::new(r"\\no such pc\share\file")).is_none());
    }

    /// `cargo test -p kfiles put_back -- --ignored`: throws a file of its own away and gets it back.
    #[test]
    #[ignore = "uses the Recycle Bin"]
    fn deleted_files_can_be_put_back() {
        let nowhere = Win { hwnd: HWND::default() };
        let file = std::env::temp_dir().join(format!("kfiles bin {}.txt", std::process::id()));
        std::fs::write(&file, "text").unwrap();
        unsafe { OleInitialize(None).unwrap() };
        crate::native::shell::command(nowhere, &[file.clone()], "delete", false);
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
