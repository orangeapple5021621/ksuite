//! Everything Windows itself does with files: opening, menus, clipboard, moving and drags.

use crate::entries::{self, Found, FIRST, LAST, NEW_DOCUMENT, NEW_FOLDER, NEW_TEXT, UNDO};
use crate::history::{self, Step};
use crate::phone::{self, Meets};
use crate::{archive, bin, board, openers, unpack, work};
use kit::popup::{self, Item, Mark};
use kit::Win;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_RBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CMIC_MASK_UNICODE: u32 = 0x4000;

/// A path in the form the shell keeps it.
pub struct Entry(pub *mut ITEMIDLIST);

impl Entry {
    pub fn new(path: &Path) -> Result<Self> {
        let mut item = std::ptr::null_mut();
        unsafe { SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut item, 0, None)? };
        Ok(Self(item))
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.0)) };
    }
}

/// Files in the form in which they are dragged and copied.
pub fn data_of(win: Win, paths: &[PathBuf]) -> Result<IDataObject> {
    helper(win, paths)
}

/// Asks the folder that holds `paths` for one of its helpers, such as a menu or a drag.
fn helper<T: Interface>(win: Win, paths: &[PathBuf]) -> Result<T> {
    let items = paths.iter().map(|path| Entry::new(path)).collect::<Result<Vec<_>>>()?;
    // The desktop shows two folders as one.
    if paths.iter().any(|path| path.parent() != paths[0].parent()) {
        let list: Vec<*const ITEMIDLIST> = items.iter().map(|item| item.0 as *const _).collect();
        return unsafe { SHCreateShellItemArrayFromIDLists(&list)?.BindToHandler(None, &BHID_SFUIObject) };
    }
    let mut parent: Option<IShellFolder> = None;
    let mut children = Vec::with_capacity(items.len());
    for item in &items {
        let mut child = std::ptr::null_mut();
        let folder: IShellFolder = unsafe { SHBindToParent(item.0, Some(&mut child))? };
        parent.get_or_insert(folder);
        children.push(child as *const ITEMIDLIST);
    }
    unsafe { parent.ok_or(E_INVALIDARG)?.GetUIObjectOf(win.hwnd, &children, None) }
}

fn background(win: Win, folder: &Path) -> Result<IContextMenu> {
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(folder.as_os_str()), None)? };
    let folder: IShellFolder = unsafe { item.BindToHandler(None, &BHID_SFObject)? };
    unsafe { folder.CreateViewObject(win.hwnd) }
}

pub fn invoke(win: Win, menu: &IContextMenu, verb: PCSTR, at: POINT, folder: &Path, forever: bool) -> Result<()> {
    let folder = HSTRING::from(folder.as_os_str());
    let info = CMINVOKECOMMANDINFOEX {
        cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
        fMask: CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE | if forever { CMIC_MASK_SHIFT_DOWN } else { 0 },
        hwnd: win.hwnd,
        lpVerb: verb,
        lpVerbW: PCWSTR(verb.0 as *const u16),
        lpDirectoryW: PCWSTR(folder.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ptInvoke: at,
        ..Default::default()
    };
    unsafe { menu.InvokeCommand(&info as *const _ as *const CMINVOKECOMMANDINFO) }
}

/// Runs a standard command such as "copy", "cut", "delete" or "properties" on files.
pub fn command(win: Win, paths: &[PathBuf], verb: &str, forever: bool) {
    let Some(folder) = paths.first().map(|p| p.parent().unwrap_or(p)) else { return };
    // The Recycle Bin and its like on the desktop are no files.
    if verb == "delete" && paths.iter().all(|path| path.is_absolute()) {
        return work::delete(win, paths.to_vec(), forever);
    }
    if verb == "properties" && about(paths) {
        return;
    }
    if let Ok(menu) = helper::<IContextMenu>(win, paths) {
        run_verb(win, &menu, folder, verb, forever);
    }
}

/// Has Settings show what there is to say about files. Returns false for what only Windows knows, such as phones.
fn about(paths: &[PathBuf]) -> bool {
    let Some(settings) = kit::sibling("ksettings.exe") else { return false };
    let mut start = Command::new(settings);
    match paths {
        [one] if board::is_special(one) && one.to_string_lossy().ends_with(board::THIS_PC) => start.arg("about"),
        [one] if bin::is(one) => start.arg("storage"),
        [one] if board::is_special(one) => start.arg("--file").arg(board::place_behind(one)),
        all if !all.iter().all(|path| is_plain(path) && path.symlink_metadata().is_ok()) => return false,
        [one] => start.arg("--file").arg(one),
        _ => start.args(["--file", "-"]).stdin(Stdio::piped()),
    };
    let Ok(mut window) = start.spawn() else { return false };
    // Hundreds of files are too many for a command line.
    if let Some(mut list) = window.stdin.take() {
        let all: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
        let _ = list.write_all(all.join("\n").as_bytes());
    }
    true
}

/// Brings what was copied or cut into a folder.
pub fn paste(win: Win, folder: &Path) {
    if phone::has_copied() {
        let Some(files) = phone::copied(win).filter(|_| is_plain_folder(folder)) else { return };
        let folder = folder.to_path_buf();
        return work::aside(move || _ = phone::fetch(&files, &folder, Meets::Number));
    }
    let files = unsafe { OleGetClipboard() }.ok();
    if phone::is(folder) {
        let paths = files.as_ref().and_then(plain_files);
        return paths.into_iter().for_each(|paths| put_aside(win, paths, folder));
    }
    let Some((files, paths)) = files.filter(|_| is_plain_folder(folder)).and_then(|files| plain_files(&files).map(|paths| (files, paths))) else {
        return folder_command(win, folder, "paste");
    };
    let moves = wished_effect(&files) == Some(DROPEFFECT_MOVE);
    work::bring_aside(paths, folder.into(), moves);
    if moves {
        let _ = unsafe { OleSetClipboard(None) };
    }
}

fn put_aside(win: Win, files: Vec<PathBuf>, folder: &Path) {
    let (window, folder) = (win.hwnd.0 as isize, folder.to_path_buf());
    work::aside(move || {
        phone::put(&files, &folder);
        Win { hwnd: HWND(window as *mut _) }.post(crate::view::CHANGED, 0, 0);
    });
}

pub fn can_paste() -> bool {
    phone::has_copied() || unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32) }.is_ok()
}

fn is_plain(path: &Path) -> bool {
    path.is_absolute() && !history::is_in_bin(path)
}

fn is_plain_folder(folder: &Path) -> bool {
    is_plain(folder) && folder.is_dir()
}

/// The files in it, if all of them are files already. What is in an archive, a phone or the Recycle Bin only becomes
/// one through Windows.
fn plain_files(files: &IDataObject) -> Option<Vec<PathBuf>> {
    let count = unsafe { SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(files).and_then(|items| items.GetCount()) }.unwrap_or(0) as usize;
    let paths = paths_in(files);
    // Programs that only give a list of paths have no items for Windows.
    let all = !paths.is_empty() && (count == 0 || paths.len() == count) && paths.iter().all(|path| is_plain(path) && path.symlink_metadata().is_ok());
    all.then_some(paths)
}

/// The plain list of paths that some programs give instead of what Windows' own have.
fn listed(files: &IDataObject) -> Vec<PathBuf> {
    let format = FORMATETC { cfFormat: CF_HDROP.0, dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() };
    unsafe {
        let Ok(mut data) = files.GetData(&format) else { return Vec::new() };
        let list = HDROP(data.u.hGlobal.0);
        let paths = (0..DragQueryFileW(list, u32::MAX, None)).map(|at| {
            let mut path = vec![0; DragQueryFileW(list, at, None) as usize + 1];
            let length = DragQueryFileW(list, at, Some(&mut path)) as usize;
            PathBuf::from(String::from_utf16_lossy(&path[..length]))
        });
        let paths = paths.collect();
        ReleaseStgMedium(&mut data);
        paths
    }
}

/// Whether the files were copied or cut.
fn wished_effect(files: &IDataObject) -> Option<DROPEFFECT> {
    unsafe {
        let format = FORMATETC { cfFormat: RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT) as u16, dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() };
        let mut data = files.GetData(&format).ok()?;
        let memory = data.u.hGlobal;
        let effect = (GlobalSize(memory) >= 4).then(|| (GlobalLock(memory) as *const u32).read_unaligned());
        let _ = GlobalUnlock(memory);
        ReleaseStgMedium(&mut data);
        effect.map(|effect| DROPEFFECT(effect & (DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0)))
    }
}

/// Runs a standard command on the open folder itself, such as "pastelink".
pub fn folder_command(win: Win, folder: &Path, verb: &str) {
    if let Ok(menu) = background(win, folder) {
        run_verb(win, &menu, folder, verb, false);
    }
}

pub fn run_verb(win: Win, menu: &IContextMenu, folder: &Path, verb: &str, forever: bool) {
    // Commands named by text need the wide and the narrow form of the same word.
    let (narrow, wide) = (format!("{verb}\0"), HSTRING::from(verb));
    let place = HSTRING::from(folder.as_os_str());
    unsafe {
        let Ok(list) = CreatePopupMenu() else { return };
        let _ = menu.QueryContextMenu(list, 0, 1, 0x7FFF, CMF_OPTIMIZEFORINVOKE | CMF_CANRENAME);
        let info = CMINVOKECOMMANDINFOEX {
            cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: CMIC_MASK_UNICODE | if forever { CMIC_MASK_SHIFT_DOWN } else { 0 },
            hwnd: win.hwnd,
            lpVerb: PCSTR(narrow.as_ptr()),
            lpVerbW: PCWSTR(wide.as_ptr()),
            lpDirectoryW: PCWSTR(place.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        let _ = menu.InvokeCommand(&info as *const _ as *const CMINVOKECOMMANDINFO);
        let _ = DestroyMenu(list);
    }
}

/// A menu of our own; returns the number of the entry that was picked.
pub fn choice(win: Win, at: POINT, labels: &[String], marked: Option<usize>) -> Option<usize> {
    let items = labels.iter().zip(1..).map(|(label, id)| Item::new(id, label.as_str()).mark(Mark::Dot, marked == Some(id as usize - 1)));
    popup::show(win, at, items.collect()).map(|id| id as usize - 1)
}

/// What was picked in a right-click menu and is ours to do.
#[derive(Debug, PartialEq)]
pub enum Picked {
    Nothing,
    /// The number of one of our own entries.
    Own(usize),
    Open,
    Rename,
    /// Something new, which still needs its name.
    Made(PathBuf),
}

const TERMINAL: u32 = 90;
const PASTE: u32 = 91;
const SEND: u32 = 96;
const CHECK: u32 = 97;

/// The entry that hands files to a phone or another PC nearby.
fn sends(paths: &[PathBuf]) -> Option<Item> {
    let can_be = !paths.is_empty() && paths.iter().all(|path| path.is_file()) && kit::sibling(SENDER).is_some();
    can_be.then(|| Item::new(SEND, "Send to a phone").glyph("\u{E8EA}"))
}

const SENDER: &str = "ksend.exe";

/// The entry that has the guard look at a file or a folder, if there is one.
fn checks(paths: &[PathBuf]) -> Option<Item> {
    (paths.len() == 1 && kguard::talk::is_there()).then(|| Item::new(CHECK, "Check for danger").glyph("\u{EA18}"))
}

/// Windows' menu for `paths`, or for the folder when empty.
fn windows_menu(win: Win, folder: &Path, paths: &[PathBuf], everything: bool) -> Result<(IContextMenu, HMENU)> {
    let menu: IContextMenu = if paths.is_empty() { background(win, folder)? } else { helper(win, paths)? };
    let list = unsafe { CreatePopupMenu()? };
    let more = if everything { CMF_EXTENDEDVERBS } else { 0 };
    let _ = unsafe { menu.QueryContextMenu(list, 0, FIRST, LAST, CMF_NORMAL | CMF_CANRENAME | more) };
    Ok((menu, list))
}

/// The same in our order, together with entries of our own.
fn entries_for(found: Vec<Found>, folder: &Path, paths: &[PathBuf], mut own: Vec<Item>) -> Vec<Item> {
    let place = match paths {
        [] => Some(folder),
        [only] => Some(only.as_path()).filter(|path| path.is_dir()),
        _ => None,
    };
    if place.is_some() && kit::sibling("kterm.exe").is_some() {
        own.push(Item::new(TERMINAL, "Open in Terminal").glyph("\u{E756}"));
    }
    own.extend(unpack::entries(paths));
    if paths.is_empty() {
        own.push(Item::new(PASTE, "Paste").glyph("\u{E77F}").keys("Ctrl+V").off(!can_paste()));
        own.extend(entries::undo());
    }
    // Windows shares single files as well, by sharing everything around them.
    let mut found: Vec<Found> = found.into_iter().filter(|found| place.is_some() || !found.verb.eq_ignore_ascii_case(entries::SHARES)).collect();
    found.iter_mut().filter(|found| found.verb == "openas").for_each(|found| openers::dress(&mut found.item, paths));
    entries::arranged(found, own, unpack::packs(paths).into_iter().chain(sends(paths)).chain(checks(paths)).collect())
}

/// Shows the menu and carries out what is picked, unless that is for the window to do. `before` runs in between.
/// With Shift held it has everything in it, in the order of Windows.
pub fn menu(win: Win, folder: &Path, paths: &[PathBuf], at: POINT, own: Vec<Item>, before: &dyn Fn()) -> Picked {
    let everything = kit::window::key_down(VK_SHIFT);
    let Ok((menu, list)) = windows_menu(win, folder, paths, everything) else {
        before();
        return Picked::Nothing;
    };
    let found = unsafe { entries::read(&menu, list, 0) };
    let items = if everything { found.into_iter().map(entries::dressed).collect() } else { entries_for(found, folder, paths, own) };
    let picked = popup::show(win, at, items);
    before();
    let itself = [folder.to_path_buf()];
    let result = match picked {
        None => Picked::Nothing,
        Some(TERMINAL) => {
            open_terminal(paths.first().map_or(folder, PathBuf::as_path));
            Picked::Nothing
        }
        Some(PASTE) => {
            paste(win, folder);
            Picked::Nothing
        }
        Some(UNDO) => {
            work::undo(win, false);
            Picked::Nothing
        }
        Some(SEND) => {
            let _ = kit::sibling(SENDER).map(|sender| Command::new(sender).args(paths).spawn());
            Picked::Nothing
        }
        Some(CHECK) => {
            let _ = kit::sibling("ksettings.exe").map(|settings| Command::new(settings).arg("check").args(paths).spawn());
            Picked::Nothing
        }
        Some(NEW_FOLDER) => new_folder(folder).map_or(Picked::Nothing, Picked::Made),
        Some(NEW_TEXT) => new_text(folder).map_or(Picked::Nothing, Picked::Made),
        Some(NEW_DOCUMENT) => new_document(folder).map_or(Picked::Nothing, Picked::Made),
        Some(id) if id < FIRST => if unpack::picked(id, paths) || openers::picked(win, id, paths) { Picked::Nothing } else { Picked::Own(id as usize - 1) },
        Some(id) => match unsafe { verb_of(&menu, id - FIRST) }.as_str() {
            "rename" => Picked::Rename,
            "open" | "kfiles" if !paths.is_empty() => Picked::Open,
            "delete" if !paths.is_empty() => {
                command(win, paths, "delete", kit::window::key_down(VK_SHIFT));
                Picked::Nothing
            }
            "paste" => {
                paste(win, paths.first().map_or(folder, PathBuf::as_path));
                Picked::Nothing
            }
            "empty" if paths.iter().any(|path| bin::is(path)) => {
                bin::empty();
                Picked::Nothing
            }
            "properties" if about(if paths.is_empty() { &itself } else { paths }) => Picked::Nothing,
            verb if verb.eq_ignore_ascii_case(entries::SHARES) && settings(&["shares".as_ref(), paths.first().map_or(folder, PathBuf::as_path)]) => Picked::Nothing,
            // The page asks again, and has the letter and the name of the drive beside it.
            "format" if settings(&["disks".as_ref()]) => Picked::Nothing,
            // Windows would start once for each of them.
            "print" if paths.len() > 1 && print(paths) => Picked::Nothing,
            _ => {
                let run = || _ = invoke(win, &menu, PCSTR((id - FIRST) as usize as *const u8), at, folder, false);
                if paths.is_empty() {
                    made_by(folder, run).map_or(Picked::Nothing, Picked::Made)
                } else {
                    run();
                    Picked::Nothing
                }
            }
        },
    };
    let _ = unsafe { DestroyMenu(list) };
    result
}

/// Opens a page of Settings.
fn settings(page: &[&Path]) -> bool {
    kit::sibling("ksettings.exe").is_some_and(|settings| Command::new(settings).args(page).spawn().is_ok())
}

/// Prints several pictures in one go. Returns false if it is something else.
fn print(paths: &[PathBuf]) -> bool {
    let is_picture = |path: &PathBuf| path.extension().is_some_and(|kind| PRINTED.iter().any(|known| kind.eq_ignore_ascii_case(known)));
    paths.iter().all(is_picture) && kit::sibling("kprint.exe").is_some_and(|program| Command::new(program).args(paths).spawn().is_ok())
}

const PRINTED: [&str; 11] = ["png", "jpg", "jpeg", "jfif", "bmp", "gif", "tif", "tiff", "webp", "heic", "avif"];

pub fn open_terminal(folder: &Path) {
    if let Some(terminal) = kit::sibling("kterm.exe") {
        let _ = Command::new(terminal).arg("-d").arg(folder).spawn();
    }
}

/// Where the user's desktop is kept.
pub fn desktop() -> PathBuf {
    unsafe {
        let Ok(path) = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) else { return PathBuf::new() };
        let folder = path.to_string().unwrap_or_default();
        CoTaskMemFree(Some(path.0 as *const _));
        folder.into()
    }
}

/// The name that leads to an item, also to one that is no file.
pub fn path_of(item: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let name = item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path.map(PathBuf::from)
    }
}

/// Opens a window for a folder or for what is in an archive.
pub fn show(place: &Path) {
    if let Ok(own) = std::env::current_exe() {
        let _ = Command::new(own).arg(place).spawn();
    }
}

/// Explorer and the windows of other programs go by the same.
pub fn show_hidden_everywhere(on: bool) {
    kit::registry::set_number(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "Hidden", if on { 1 } else { 2 });
    // Somebody who does not answer must not hold up this window.
    std::thread::spawn(|| unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("ShellState").as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None) });
}

/// None if what it is on does not answer, such as another PC that is switched off.
pub fn is_folder(path: &Path) -> Option<bool> {
    kit::in_time(Duration::from_secs(2), [path.to_path_buf()], |path| path.is_dir()).next().flatten()
}

/// A folder gets a window of ours, a file its program.
pub fn show_or_open(win: Win, path: &Path) {
    let is_place = path.is_dir() || path.to_string_lossy().starts_with("::") || archive::opens(path);
    if is_place { show(path) } else { open(win, path) }
}

/// The name Windows uses for a menu entry, such as "copy"; empty if it has none.
pub unsafe fn verb_of(menu: &IContextMenu, id: u32) -> String {
    let mut verb = [0u8; 64];
    let _ = menu.GetCommandString(id as usize, GCS_VERBA, None, PSTR(verb.as_mut_ptr()), verb.len() as u32);
    PCSTR(verb.as_ptr()).to_string().unwrap_or_default()
}

static OPENING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Opens a file with its program. Windows can take half a second for that, so it has a thread of its own.
pub fn open(win: Win, path: &Path) {
    // Settings says what is in it before anything of it is written.
    if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("reg")) {
        if kit::sibling("ksettings.exe").is_some_and(|settings| Command::new(settings).arg("registry").arg(path).spawn().is_ok()) {
            return;
        }
    }
    let (file, folder) = (HSTRING::from(path.as_os_str()), HSTRING::from(path.parent().unwrap_or(path).as_os_str()));
    let kind = path.extension().map(|kind| format!(".{}", kind.to_string_lossy()));
    let (owner, path) = (win.hwnd.0 as isize, path.to_path_buf());
    let work = std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if let Some(app) = kind.filter(|_| kit::sight::is_desktop_ours()).and_then(|kind| kit::app::opener(&kind)) {
            return kit::app::open_with(&app, &path);
        }
        let _ = ShellExecuteExW(&mut SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // Done when it returns, because the thread ends right after.
            fMask: SEE_MASK_NOASYNC,
            hwnd: HWND(owner as *mut _),
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: PCWSTR(folder.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        });
    });
    finish_later(work);
}

/// Work that has to be done before the program ends.
pub fn finish_later(work: JoinHandle<()>) {
    let mut opening = OPENING.lock().unwrap();
    opening.retain(|work| !work.is_finished());
    opening.push(work);
}

pub fn say(title: &str, text: &str) {
    kit::Dialog::say(title, text);
}

/// Lets files that are still being opened get there before the program ends.
pub fn finish_opening() {
    let opening = std::mem::take(&mut *OPENING.lock().unwrap());
    opening.into_iter().for_each(|work| _ = work.join());
}

/// Makes "New folder", or "New folder 2" and so on if that name is taken.
pub fn new_folder(within: &Path) -> std::io::Result<PathBuf> {
    first_free(within, "New folder", "", |path| std::fs::create_dir(path))
}

pub fn new_text(within: &Path) -> std::io::Result<PathBuf> {
    first_free(within, "New text document", ".txt", |path| std::fs::File::create_new(path).map(drop))
}

/// Without anything in it, which Write and Word take for an empty page.
pub fn new_document(within: &Path) -> std::io::Result<PathBuf> {
    first_free(within, "New document", ".docx", |path| std::fs::File::create_new(path).map(drop))
}

fn new_in(folder: &Path, run: impl FnOnce()) -> Vec<PathBuf> {
    let names = || -> HashSet<PathBuf> { std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect() };
    let before = names();
    run();
    names().into_iter().filter(|path| !before.contains(path)).collect()
}

/// The file that `run` leaves in the folder, if it is just one. The assistant for shortcuts asks for the name itself.
pub fn made_by(folder: &Path, run: impl FnOnce()) -> Option<PathBuf> {
    let [only] = <[PathBuf; 1]>::try_from(new_in(folder, run)).ok()?;
    history::keep(vec![Step::Made(only.clone())]);
    Some(only).filter(|path| path.extension().is_none_or(|kind| kind != "lnk"))
}

fn first_free(within: &Path, name: &str, kind: &str, make: impl Fn(&Path) -> std::io::Result<()>) -> std::io::Result<PathBuf> {
    for number in 1.. {
        let count = if number == 1 { String::new() } else { format!(" {number}") };
        let path = within.join(format!("{name}{count}{kind}"));
        match make(&path) {
            Err(problem) if problem.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Ok(()) => {
                history::keep(vec![Step::Made(path.clone())]);
                return Ok(path);
            }
            Err(problem) => return Err(problem),
        }
    }
    unreachable!()
}

/// Lets the user drag files out of the window; returns when they are dropped.
pub fn drag(win: Win, paths: &[PathBuf]) {
    if let Ok(files) = data_of(win, paths) {
        let _ = kit::window::modal(|| unsafe {
            SHDoDragDrop(Some(win.hwnd), &files, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK)
        });
    }
}

/// Where files can be dropped: folders on screen, and the open folder everywhere else.
#[derive(Default)]
pub struct Drops {
    pub areas: Vec<(kit::Rect, PathBuf)>,
    pub here: PathBuf,
    pub over: Option<PathBuf>,
    /// The list that scrolls while something is held at its upper or lower end, and what to post for it.
    pub list: Option<(kit::Rect, u32)>,
    /// Set where files have places of their own: what to post when some of them are moved to others.
    pub seats: Option<u32>,
    /// What is being dragged comes from this window.
    pub own: bool,
    /// Where something was dropped last on the screen, and when.
    pub landed: Option<(POINT, Instant)>,
}

impl Drops {
    /// The message for files that only get another place in the same window.
    fn moves(&self) -> Option<u32> {
        self.seats.filter(|_| self.own && self.over.is_none())
    }

    /// The message to scroll with and how far, for something held at this point.
    fn scrolls(&self, x: f32, y: f32) -> Option<(u32, f32)> {
        const END: f32 = 36.0;
        const FASTEST: f32 = 24.0;
        let (list, message) = self.list.filter(|(list, _)| list.has(x, y))?;
        let past = (y - list.bottom() + END).max(0.0) - (list.y + END - y).max(0.0);
        (past != 0.0).then_some((message, past / END * FASTEST))
    }
}

pub type SharedDrops = Rc<RefCell<Drops>>;

#[implement(IDropTarget)]
struct Target {
    win: Win,
    drops: SharedDrops,
    files: RefCell<Option<IDataObject>>,
    /// The folder under the cursor and Windows' own drop handler for it.
    folder: RefCell<Option<(PathBuf, IDropTarget)>>,
    /// What is being dragged; it cannot be dropped into itself or where it already is.
    dragged: RefCell<Vec<PathBuf>>,
    /// Draws the picture of the files beside the cursor.
    picture: Option<IDropTargetHelper>,
    /// With the right mouse button, after which Windows asks what to do.
    asks: Cell<bool>,
    /// Since when it is held at an end of the list.
    at_end: Cell<Option<Instant>>,
}

/// Accepts drops from anywhere and hands them to the folder they land on.
pub fn accept_drops(win: Win, drops: SharedDrops) {
    let _ = unsafe { RegisterDragDrop(win.hwnd, &target(win, drops)) };
}

fn target(win: Win, drops: SharedDrops) -> IDropTarget {
    let picture = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
    Target { win, drops, files: RefCell::new(None), folder: RefCell::new(None), dragged: RefCell::default(), picture, asks: Cell::default(), at_end: Cell::default() }.into()
}

impl Target {
    /// Switches to the folder at this point and passes the drag on to it.
    fn follow(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let (x, y) = self.win.inside(POINT { x: at.x, y: at.y });
        let mut drops = self.drops.borrow_mut();
        let spot = drops.areas.iter().find(|(area, _)| area.has(x, y)).map(|(_, path)| path.clone());
        let place = spot.clone().unwrap_or_else(|| drops.here.clone());
        if drops.over != spot {
            drops.over = spot;
            self.win.redraw();
            self.win.post(WM_TIMER, 0, 0);
        }
        let moves = drops.moves().is_some() && !self.asks.get();
        drop(drops);
        let mut current = self.folder.borrow_mut();
        if moves {
            if let Some((_, before)) = current.take() {
                let _ = unsafe { before.DragLeave() };
            }
            unsafe { *effect = DROPEFFECT_MOVE };
            return Ok(());
        }
        let copies = keys & MK_CONTROL == MK_CONTROL || self.asks.get();
        let stays = self.dragged.borrow().iter().any(|p| *p == place || !copies && p.parent() == Some(&place));
        match current.as_ref() {
            Some((path, folder)) if *path == place && !stays => return unsafe { folder.DragOver(keys, *at, effect) },
            _ => {}
        }
        if let Some((_, before)) = current.take() {
            let _ = unsafe { before.DragLeave() };
        }
        if stays || archive::split(&place).is_some() {
            return Err(E_ABORT.into());
        }
        if phone::is(&place) {
            let can_go = phone::takes_files(&place) && !self.drops.borrow().own && self.files.borrow().as_ref().and_then(plain_files).is_some();
            unsafe { *effect = if can_go { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
            return Ok(());
        }
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(place.as_os_str()), None)?;
            let target: IDropTarget = item.BindToHandler(None, &BHID_SFUIObject)?;
            target.DragEnter(self.files.borrow().as_ref(), keys, *at, effect)?;
            *current = Some((place, target));
        }
        Ok(())
    }

    /// The same without an error, which would keep Windows from asking this window again during the drag. Every
    /// drag begins where it cannot end: in the folder of the files.
    fn answer(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) {
        if self.follow(keys, at, effect).is_err() {
            unsafe { *effect = DROPEFFECT_NONE };
        }
    }

    /// Windows asks again and again while the mouse rests. A file that is only on its way out must not start this.
    fn scroll(&self, at: &POINTL) {
        const PAUSE: Duration = Duration::from_millis(250);
        let (x, y) = self.win.inside(POINT { x: at.x, y: at.y });
        let Some((message, by)) = self.drops.borrow().scrolls(x, y) else { return self.at_end.set(None) };
        let since = self.at_end.get().unwrap_or_else(Instant::now);
        self.at_end.set(Some(since));
        if since.elapsed() > PAUSE {
            self.win.post(message, 0, by as isize);
        }
    }

    /// Sees to plain files itself, so that it can be undone. Everything else is for Windows.
    unsafe fn hand_over(&self, files: Option<&IDataObject>, place: &Path, folder: &IDropTarget, keys: MODIFIERKEYS_FLAGS, at: POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let is_bin = bin::is(place);
        let paths = files.filter(|_| is_bin || is_plain_folder(place)).and_then(plain_files);
        let (Some(files), Some(paths), DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) = (files, paths, *effect) else {
            return folder.Drop(files, keys, at, effect);
        };
        let _ = folder.DragLeave();
        let wish = if self.asks.get() && !is_bin { kit::window::modal(|| ask_how(self.win, POINT { x: at.x, y: at.y })) } else { *effect };
        // Whoever dragged them must not take them away after that.
        *effect = if wish == DROPEFFECT_COPY { wish } else { DROPEFFECT_NONE };
        // Programs for archives delete what they unpacked for the drag as soon as it is over.
        let is_brief = paths.iter().any(|path| path.starts_with(std::env::temp_dir()));
        let seats = self.drops.borrow().moves();
        match wish {
            DROPEFFECT_NONE => {}
            DROPEFFECT_MOVE if seats.is_some() => self.win.post(seats.unwrap_or_default(), 0, 0),
            _ if is_bin => work::delete(self.win, paths, keys & MK_SHIFT == MK_SHIFT),
            DROPEFFECT_LINK => link(files, place, at),
            _ if is_brief => kit::window::modal(|| work::bring(&paths, place, wish == DROPEFFECT_MOVE)),
            _ => work::bring_aside(paths, place.into(), wish == DROPEFFECT_MOVE),
        }
        Ok(())
    }

    fn done(&self) {
        self.at_end.set(None);
        self.files.replace(None);
        self.folder.replace(None);
        self.drops.borrow_mut().over = None;
        self.win.redraw();
        self.win.post(WM_TIMER, 0, 0);
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, files: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.files.replace(files.clone());
        self.asks.set(keys & MK_RBUTTON == MK_RBUTTON);
        self.dragged.replace(files.as_ref().map(paths_in).unwrap_or_default());
        self.answer(keys, at, effect);
        if let Some(picture) = &self.picture {
            let _ = unsafe { picture.DragEnter(self.win.hwnd, files.as_ref(), &POINT { x: at.x, y: at.y }, *effect) };
        }
        Ok(())
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.scroll(at);
        self.answer(keys, at, effect);
        if let Some(picture) = &self.picture {
            let _ = unsafe { picture.DragOver(&POINT { x: at.x, y: at.y }, *effect) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(picture) = &self.picture {
            let _ = unsafe { picture.DragLeave() };
        }
        if let Some((_, folder)) = self.folder.take() {
            let _ = unsafe { folder.DragLeave() };
        }
        self.done();
        Ok(())
    }

    fn Drop(&self, files: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.answer(keys, at, effect);
        if let Some(picture) = &self.picture {
            let _ = unsafe { picture.Drop(files.as_ref(), &POINT { x: at.x, y: at.y }, *effect) };
        }
        let folder = self.folder.take();
        let mut drops = self.drops.borrow_mut();
        drops.landed = Some((POINT { x: at.x, y: at.y }, Instant::now()));
        if let Some(message) = drops.moves().filter(|_| !self.asks.get()) {
            self.win.post(message, 0, 0);
            // The files stay where they are, so whoever dragged them must not take them away.
            unsafe { *effect = DROPEFFECT_NONE };
        }
        let place = drops.over.clone().unwrap_or_else(|| drops.here.clone());
        drop(drops);
        if let (true, Some(paths)) = (phone::is(&place) && unsafe { *effect } == DROPEFFECT_COPY, files.as_ref().and_then(plain_files)) {
            put_aside(self.win, paths, &place);
        }
        let result = folder.map_or(Ok(()), |(place, folder)| unsafe { self.hand_over(files.as_ref(), &place, &folder, keys, *at, effect) });
        self.done();
        result
    }
}

/// What to do with files that were dragged with the right mouse button.
fn ask_how(win: Win, at: POINT) -> DROPEFFECT {
    let items = vec![
        Item::new(1, "Copy here").glyph("\u{E8C8}"),
        Item::new(2, "Move here").glyph("\u{E8DE}"),
        Item::new(3, "Create shortcuts here").glyph("\u{E71B}"),
        Item::line(),
        Item::new(4, "Cancel").glyph("\u{E711}"),
    ];
    match popup::show(win, at, items) {
        Some(1) => DROPEFFECT_COPY,
        Some(2) => DROPEFFECT_MOVE,
        Some(3) => DROPEFFECT_LINK,
        _ => DROPEFFECT_NONE,
    }
}

/// Has Windows make shortcuts, as if the files had been dropped with both keys for that held down.
fn link(files: &IDataObject, folder: &Path, at: POINTL) {
    let make = || unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder.as_os_str()), None)?;
        let target: IDropTarget = item.BindToHandler(None, &BHID_SFUIObject)?;
        let (keys, mut effect) = (MK_CONTROL | MK_SHIFT, DROPEFFECT_LINK);
        target.DragEnter(files, keys | MK_LBUTTON, at, &mut effect)?;
        effect = DROPEFFECT_LINK;
        target.Drop(files, keys, at, &mut effect)
    };
    let made = new_in(folder, || _ = make());
    history::keep(made.into_iter().filter(|path| path.extension().is_some_and(|kind| kind == "lnk")).map(Step::Made).collect());
}

fn paths_in(files: &IDataObject) -> Vec<PathBuf> {
    unsafe {
        let Ok(items) = SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(files) else { return listed(files) };
        let count = items.GetCount().unwrap_or(0);
        (0..count).filter_map(|i| place_of(&items.GetItemAt(i).ok()?)).collect()
    }
}

pub unsafe fn place_of(item: &IShellItem) -> Option<PathBuf> {
    let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let text = path.to_string().ok();
    CoTaskMemFree(Some(path.0 as *const _));
    text.map(PathBuf::from)
}

/// Where a shortcut leads.
pub fn target_of(shortcut: &Path) -> Option<PathBuf> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(shortcut.as_os_str()), None).ok()?;
        place_of(&item.BindToHandler(None, &BHID_LinkTargetItem).ok()?)
    }
}

pub fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from)
    }
}

pub struct Drive {
    pub path: PathBuf,
    pub name: String,
    pub free: u64,
    /// Zero for a network drive that does not answer.
    pub total: u64,
}

pub fn drives() -> Vec<Drive> {
    const PATIENCE: Duration = Duration::from_secs(1);
    let letters = unsafe { GetLogicalDrives() };
    let roots: Vec<String> = (0..26).filter(|i| letters >> i & 1 == 1).map(|i| format!("{}:\\", (b'A' + i as u8) as char)).collect();
    let silent = |root: String| Drive { path: PathBuf::from(&root), name: format!("Disk ({})", &root[..2]), free: 0, total: 0 };
    kit::in_time(PATIENCE, roots.clone(), drive_at).zip(roots).filter_map(|(drive, root)| drive.unwrap_or_else(|| Some(silent(root)))).collect()
}

fn drive_at(root: String) -> Option<Drive> {
    let (path, mut label) = (HSTRING::from(&root), [0u16; 64]);
    let (mut free, mut total) = (0, 0);
    unsafe {
        // Leaves out empty card readers and disc drives.
        GetDiskFreeSpaceExW(&path, None, Some(&mut total), Some(&mut free)).ok()?;
        let _ = GetVolumeInformationW(&path, Some(&mut label), None, None, None, None);
    }
    let label = String::from_utf16_lossy(&label).trim_end_matches('\0').to_string();
    let name = if label.is_empty() { "Disk".into() } else { label };
    Some(Drive { path: PathBuf::from(&root), name: format!("{name} ({})", &root[..2]), free, total })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOWHERE: Win = Win { hwnd: HWND(std::ptr::null_mut()) };

    /// Lets Windows work until `done`, for at most eight seconds.
    fn wait_for(done: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while !done() && start.elapsed().as_secs() < 8 {
            let mut message = MSG::default();
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        done()
    }

    #[test]
    fn folder_menus_open_in_one_way() {
        let folder = std::env::temp_dir().join(format!("kfiles-menu-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        unsafe { OleInitialize(None).unwrap() };
        let names = |paths: &[PathBuf], own: Vec<Item>| -> Vec<String> {
            let (menu, list) = windows_menu(NOWHERE, &std::env::temp_dir(), paths, false).unwrap();
            entries_for(unsafe { entries::read(&menu, list, 0) }, &std::env::temp_dir(), paths, own).into_iter().map(|item| item.name).collect()
        };
        let labels = names(&[folder.clone()], vec![Item::new(1, "Own entry")]);
        println!("{labels:?}");
        assert_eq!(labels[..2], ["Open", "Own entry"]);
        assert_eq!(labels.iter().filter(|label| *label == "Open" || label.contains("Files")).count(), 1);
        assert!(["Copy", "Delete", "Rename", "Properties", "More"].iter().all(|name| labels.iter().any(|label| label == name)));
        let labels = names(&[], vec![Item::new(1, "New folder")]);
        println!("{labels:?}");
        assert!(labels[0] == "New folder" && labels.iter().any(|label| label == "New") && labels.iter().any(|label| label == "Paste"));
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn a_list_scrolls_at_its_ends_only() {
        let drops = Drops { list: Some((kit::Rect::new(200.0, 50.0, 600.0, 400.0), 7)), ..Default::default() };
        assert_eq!(drops.scrolls(400.0, 250.0), None);
        assert_eq!(drops.scrolls(100.0, 55.0), None, "beside the list");
        assert!(drops.scrolls(400.0, 60.0).is_some_and(|(message, by)| message == 7 && by < 0.0));
        assert!(drops.scrolls(400.0, 440.0).is_some_and(|(_, by)| by > 0.0));
    }

    #[test]
    fn a_drag_that_begins_at_home_ends_in_another_folder() {
        let base = std::env::temp_dir().join(format!("kfiles-drag-{}", std::process::id()));
        let (inner, file) = (base.join("Inner"), base.join("dragged.txt"));
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(&file, "text").unwrap();
        unsafe { OleInitialize(None).unwrap() };
        let drops = SharedDrops::default();
        (drops.borrow_mut().here, drops.borrow_mut().areas) = (base.clone(), vec![(kit::Rect::new(-1.0, -1.0, 2.0, 2.0), inner.clone())]);
        let target = target(NOWHERE, drops.clone());
        let files: IDataObject = helper(NOWHERE, &[file.clone()]).unwrap();
        let (all, held, away) = (DROPEFFECT_COPY | DROPEFFECT_MOVE, MODIFIERKEYS_FLAGS(1), POINTL { x: 500, y: 500 });
        let over = |keys, at| {
            let mut effect = all;
            unsafe { target.DragOver(keys, at, &mut effect) }.unwrap();
            effect
        };
        let mut effect = all;
        unsafe { target.DragEnter(&files, held, away, &mut effect) }.expect("an error ends the drag in this window");
        assert_eq!(effect, DROPEFFECT_NONE);
        assert_eq!(over(held | MK_CONTROL, away), DROPEFFECT_COPY, "Ctrl makes a copy at home");
        assert_eq!(over(held, away), DROPEFFECT_NONE);
        assert_eq!(over(held, POINTL::default()), DROPEFFECT_MOVE);
        effect = all;
        unsafe { target.Drop(&files, MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut effect) }.unwrap();
        assert!(wait_for(|| inner.join("dragged.txt").exists() && !file.exists()));
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// `cargo test -p kfiles real_files -- --ignored`: uses the clipboard and the Recycle Bin.
    #[test]
    #[ignore = "uses the clipboard and the Recycle Bin"]
    fn real_files_are_renamed_copied_moved_and_recycled() {
        let base = std::env::temp_dir().join(format!("kfiles-real-{}", std::process::id()));
        let inner = base.join("Inner");
        std::fs::create_dir_all(&inner).unwrap();
        let (first, second) = (base.join("kfiles test a.txt"), base.join("kfiles test b.txt"));
        std::fs::write(&first, "text").unwrap();
        unsafe { OleInitialize(None).unwrap() };

        work::rename(NOWHERE, &first, "kfiles test b.txt");
        assert!(second.exists() && !first.exists(), "renaming");

        command(NOWHERE, &[second.clone()], "copy", false);
        paste(NOWHERE, &inner);
        let copy = inner.join("kfiles test b.txt");
        assert!(wait_for(|| copy.exists()) && second.exists(), "copying");
        std::fs::remove_file(&copy).unwrap();

        let files: IDataObject = helper(NOWHERE, &[second.clone()]).unwrap();
        assert_eq!(paths_in(&files), [second.clone()]);
        let folder: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(inner.as_os_str()), None) }.unwrap();
        let mut effect = DROPEFFECT_MOVE | DROPEFFECT_COPY;
        unsafe {
            let target: IDropTarget = folder.BindToHandler(None, &BHID_SFUIObject).unwrap();
            target.DragEnter(&files, MODIFIERKEYS_FLAGS(1), POINTL::default(), &mut effect).unwrap();
            effect = DROPEFFECT_MOVE | DROPEFFECT_COPY;
            target.Drop(&files, MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut effect).unwrap();
        }
        assert!(wait_for(|| copy.exists() && !second.exists()), "moving by dropping");

        command(NOWHERE, &[copy.clone()], "delete", false);
        assert!(wait_for(|| !copy.exists()), "deleting");
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// `cargo test -p kfiles everything_can_be_undone -- --ignored`: uses the Recycle Bin and the list of the windows.
    #[test]
    #[ignore = "uses the Recycle Bin"]
    fn everything_can_be_undone() {
        let base = std::env::temp_dir().join(format!("kfiles-undo-{}", std::process::id()));
        let inner = base.join("Inner");
        std::fs::create_dir_all(inner.join("Deep")).unwrap();
        let (first, second) = (base.join("first.txt"), base.join("second.txt"));
        std::fs::write(&first, "text").unwrap();
        std::fs::write(inner.join("Deep/file.txt"), "deep").unwrap();
        unsafe { OleInitialize(None).unwrap() };
        let there = |yes: &[&PathBuf], no: &[&PathBuf]| wait_for(|| yes.iter().all(|path| path.exists()) && no.iter().all(|path| !path.exists()));
        let undo = |again| {
            work::undo(NOWHERE, again);
            finish_opening();
        };

        work::rename(NOWHERE, &first, "second.txt");
        undo(false);
        assert!(there(&[&first], &[&second]), "undoing a rename");
        undo(true);
        assert!(there(&[&second], &[&first]), "doing it again");

        let moved = inner.join("second.txt");
        work::bring(&[second.clone()], &inner, true);
        assert!(there(&[&moved], &[&second]), "moving");
        undo(false);
        assert!(there(&[&second], &[&moved]), "undoing a move");

        let (copy, twin) = (base.join("Copies/Inner"), base.join("second - Copy.txt"));
        std::fs::create_dir(base.join("Copies")).unwrap();
        work::bring(&[inner.clone()], &base.join("Copies"), false);
        work::bring(&[second.clone()], &base, false);
        assert!(there(&[&copy.join("Deep/file.txt"), &twin], &[]), "copying");
        undo(false);
        undo(false);
        assert!(there(&[&inner, &second], &[&copy, &twin]), "undoing two copies");
        undo(true);
        assert!(there(&[&copy.join("Deep/file.txt")], &[&twin]), "copying again");

        command(NOWHERE, &[second.clone(), inner.clone()], "delete", false);
        finish_opening();
        assert!(there(&[], &[&second, &inner]), "deleting");
        undo(false);
        assert!(there(&[&second, &inner.join("Deep/file.txt")], &[]), "undoing a deletion");
        assert!(crate::bin::read().unwrap().iter().all(|entry| entry.name != "second.txt"), "nothing of it is left in the bin");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "text");
        undo(true);
        assert!(there(&[], &[&second, &inner]), "deleting again");
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Shows what the desktop's menu is made of here, and how long Windows takes for it.
    #[test]
    #[ignore]
    fn probe_the_desktops_menu() {
        use std::time::Instant;
        unsafe {
            let _ = OleInitialize(None);
            let start = Instant::now();
            let desk: IShellFolder = SHGetDesktopFolder().unwrap();
            let menu: IContextMenu = desk.CreateViewObject(HWND::default()).unwrap();
            println!("made after {:?}", start.elapsed());
            let list = CreatePopupMenu().unwrap();
            let _ = menu.QueryContextMenu(list, 0, FIRST, 0x7FFF, CMF_NORMAL);
            println!("asked after {:?}", start.elapsed());
            show(&menu, list, 0);
            println!("read after {:?}", start.elapsed());
            for path in std::env::var("PROBE").unwrap_or_default().split('|').filter(|path| !path.is_empty()) {
                let start = Instant::now();
                println!("---- {path}");
                let menu: IContextMenu = helper(NOWHERE, &[path.into()]).unwrap();
                let list = CreatePopupMenu().unwrap();
                let _ = menu.QueryContextMenu(list, 0, FIRST, 0x7FFF, CMF_NORMAL | CMF_CANRENAME);
                show(&menu, list, 0);
                println!("{:?}", start.elapsed());
            }
        }
    }

    unsafe fn show(menu: &IContextMenu, list: HMENU, deep: usize) {
        for at in 0..GetMenuItemCount(Some(list)) {
            let mut name = [0u16; 200];
            let mut info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_STRING | MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_BITMAP | MIIM_CHECKMARKS, dwTypeData: PWSTR(name.as_mut_ptr()), cch: 199, ..Default::default() };
            let _ = GetMenuItemInfoW(list, at as u32, true, &mut info);
            let verb = if (FIRST..=0x7FFF).contains(&info.wID) { verb_of(menu, info.wID - FIRST) } else { String::new() };
            println!("{}{:?} id {} type {:x} state {:x} picture {:x} verb {verb}", "    ".repeat(deep), String::from_utf16_lossy(&name[..info.cch as usize]), info.wID, info.fType.0, info.fState.0, info.hbmpItem.0 as usize);
            if !info.hSubMenu.is_invalid() && deep < 2 {
                if let Ok(three) = menu.cast::<IContextMenu3>() {
                    let _ = three.HandleMenuMsg2(WM_INITMENUPOPUP, WPARAM(info.hSubMenu.0 as usize), LPARAM(at as isize), None);
                }
                show(menu, info.hSubMenu, deep + 1);
            }
        }
    }

    /// `DRAW=FILE|FOLDER|...` and `OUT=picture` show what the menus look like.
    #[test]
    #[ignore]
    fn draws_menus() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        kit::settings::Settings::load();
        let out = std::env::var("OUT").unwrap();
        for (at, path) in std::env::var("DRAW").unwrap().split('|').enumerate() {
            let paths: Vec<PathBuf> = if path.is_empty() { Vec::new() } else { vec![path.into()] };
            let start = std::time::Instant::now();
            let (menu, list) = windows_menu(NOWHERE, &std::env::temp_dir(), &paths, false).unwrap();
            let items = || entries_for(unsafe { entries::read(&menu, list, 0) }, &std::env::temp_dir(), &paths, Vec::new());
            let all = items();
            println!("{path}: {} entries in {:?}", all.len(), start.elapsed());
            let _ = popup::picture(all, Some("Copy"), Some("More")).save(&format!("{out}-{at}.png"));
        }
    }
}
