//! Everything Windows itself does with files: opening, menus, clipboard, moving and drags.

use crate::entries::{self, Found, FIRST, LAST, NEW_FOLDER, NEW_TEXT};
use kit::popup::{self, Item, Mark};
use kit::Win;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_CONTROL, MODIFIERKEYS_FLAGS};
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
    if let Ok(menu) = helper::<IContextMenu>(win, paths) {
        run_verb(win, &menu, folder, verb, forever);
    }
}

/// The same for the open folder itself, which is where "paste" goes.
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
    if paths.is_empty() {
        let has_files = unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32) }.is_ok();
        own.push(Item::new(PASTE, "Paste").glyph("\u{E77F}").keys("Ctrl+V").off(!has_files));
    }
    entries::arranged(found, own)
}

/// Shows the menu and carries out what is picked, unless that is for the window to do. `before` runs in between.
/// With Shift held it has everything in it, in the order of Windows.
pub fn menu(win: Win, folder: &Path, paths: &[PathBuf], at: POINT, own: Vec<Item>, before: &dyn Fn()) -> Picked {
    let everything = kit::window::key_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT);
    let Ok((menu, list)) = windows_menu(win, folder, paths, everything) else {
        before();
        return Picked::Nothing;
    };
    let found = unsafe { entries::read(&menu, list, 0) };
    let items = if everything { found.into_iter().map(entries::dressed).collect() } else { entries_for(found, folder, paths, own) };
    let picked = popup::show(win, at, items);
    before();
    let result = match picked {
        None => Picked::Nothing,
        Some(TERMINAL) => {
            open_terminal(paths.first().map_or(folder, PathBuf::as_path));
            Picked::Nothing
        }
        Some(PASTE) => {
            folder_command(win, folder, "paste");
            Picked::Nothing
        }
        Some(NEW_FOLDER) => new_folder(folder).map_or(Picked::Nothing, Picked::Made),
        Some(NEW_TEXT) => new_text(folder).map_or(Picked::Nothing, Picked::Made),
        Some(id) if id < FIRST => Picked::Own(id as usize - 1),
        Some(id) => match unsafe { verb_of(&menu, id - FIRST) }.as_str() {
            "rename" => Picked::Rename,
            "open" | "kfiles" if !paths.is_empty() => Picked::Open,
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

/// Prints several pictures in one go. Returns false if it is something else.
fn print(paths: &[PathBuf]) -> bool {
    let is_picture = |path: &PathBuf| path.extension().is_some_and(|kind| PRINTED.iter().any(|known| kind.eq_ignore_ascii_case(known)));
    paths.iter().all(is_picture) && kit::sibling("kprint.exe").is_some_and(|program| std::process::Command::new(program).args(paths).spawn().is_ok())
}

const PRINTED: [&str; 11] = ["png", "jpg", "jpeg", "jfif", "bmp", "gif", "tif", "tiff", "webp", "heic", "avif"];

pub fn open_terminal(folder: &Path) {
    if let Some(terminal) = kit::sibling("kterm.exe") {
        let _ = std::process::Command::new(terminal).arg("-d").arg(folder).spawn();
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

/// A folder gets a window of ours, a file its program.
pub fn show_or_open(win: Win, path: &Path) {
    let is_place = path.is_dir() || path.to_string_lossy().starts_with("::");
    match std::env::current_exe() {
        Ok(own) if is_place => _ = std::process::Command::new(own).arg(path).spawn(),
        _ => open(win, path),
    }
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
        if kit::sibling("ksettings.exe").is_some_and(|settings| std::process::Command::new(settings).arg("registry").arg(path).spawn().is_ok()) {
            return;
        }
    }
    let (file, folder) = (HSTRING::from(path.as_os_str()), HSTRING::from(path.parent().unwrap_or(path).as_os_str()));
    let owner = win.hwnd.0 as isize;
    let work = std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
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

pub fn tar_program() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32\\tar.exe")
}

/// Unpacks with the program that comes with Windows, which knows most kinds of archives.
pub fn tar(archive: &Path, into: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut tar = std::process::Command::new(tar_program());
    tar.arg("-xf").arg(archive).arg("-C").arg(into).creation_flags(NO_WINDOW).status().is_ok_and(|status| status.success())
}

pub fn say(title: &str, text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(title), MB_OK | MB_SETFOREGROUND) };
}

/// Lets files that are still being opened get there before the program ends.
pub fn finish_opening() {
    let opening = std::mem::take(&mut *OPENING.lock().unwrap());
    opening.into_iter().for_each(|work| _ = work.join());
}

/// Renames through Windows, which asks before it would ever replace another file.
pub fn rename(win: Win, path: &Path, name: &str) -> Result<()> {
    unsafe {
        let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        work.SetOwnerWindow(win.hwnd)?;
        work.SetOperationFlags(FOF_ALLOWUNDO)?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
        work.RenameItem(&item, &HSTRING::from(name), None)?;
        work.PerformOperations()
    }
}

/// Makes "New folder", or "New folder 2" and so on if that name is taken.
pub fn new_folder(within: &Path) -> std::io::Result<PathBuf> {
    first_free(within, "New folder", "", |path| std::fs::create_dir(path))
}

pub fn new_text(within: &Path) -> std::io::Result<PathBuf> {
    first_free(within, "New text document", ".txt", |path| std::fs::File::create_new(path).map(drop))
}

/// The file that `run` leaves in the folder, if it is just one. The assistant for shortcuts asks for the name itself.
pub fn made_by(folder: &Path, run: impl FnOnce()) -> Option<PathBuf> {
    let names = || -> HashSet<PathBuf> { std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect() };
    let before = names();
    run();
    let mut new = names().into_iter().filter(|path| !before.contains(path));
    let only = new.next().filter(|path| path.extension().is_none_or(|kind| kind != "lnk"));
    only.filter(|_| new.next().is_none())
}

fn first_free(within: &Path, name: &str, kind: &str, make: impl Fn(&Path) -> std::io::Result<()>) -> std::io::Result<PathBuf> {
    for number in 1.. {
        let count = if number == 1 { String::new() } else { format!(" {number}") };
        let path = within.join(format!("{name}{count}{kind}"));
        match make(&path) {
            Err(problem) if problem.kind() == std::io::ErrorKind::AlreadyExists => continue,
            result => return result.map(|_| path),
        }
    }
    unreachable!()
}

/// Lets the user drag files out of the window; returns when they are dropped.
pub fn drag(win: Win, paths: &[PathBuf]) {
    if let Ok(files) = helper::<IDataObject>(win, paths) {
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
    /// Since when it is held at an end of the list.
    at_end: Cell<Option<Instant>>,
}

/// Accepts drops from anywhere and hands them to the folder they land on.
pub fn accept_drops(win: Win, drops: SharedDrops) {
    let _ = unsafe { RegisterDragDrop(win.hwnd, &target(win, drops)) };
}

fn target(win: Win, drops: SharedDrops) -> IDropTarget {
    let picture = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
    Target { win, drops, files: RefCell::new(None), folder: RefCell::new(None), dragged: RefCell::default(), picture, at_end: Cell::default() }.into()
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
        let moves = drops.moves().is_some();
        drop(drops);
        let mut current = self.folder.borrow_mut();
        if moves {
            if let Some((_, before)) = current.take() {
                let _ = unsafe { before.DragLeave() };
            }
            unsafe { *effect = DROPEFFECT_MOVE };
            return Ok(());
        }
        let copies = keys & MK_CONTROL == MK_CONTROL;
        let stays = self.dragged.borrow().iter().any(|p| *p == place || !copies && p.parent() == Some(&place));
        match current.as_ref() {
            Some((path, folder)) if *path == place && !stays => return unsafe { folder.DragOver(keys, *at, effect) },
            _ => {}
        }
        if let Some((_, before)) = current.take() {
            let _ = unsafe { before.DragLeave() };
        }
        if stays {
            return Err(E_ABORT.into());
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
        if let Some(message) = drops.moves() {
            self.win.post(message, 0, 0);
            // The files stay where they are, so whoever dragged them must not take them away.
            unsafe { *effect = DROPEFFECT_NONE };
        }
        drop(drops);
        let result = folder.map_or(Ok(()), |(_, folder)| unsafe { folder.Drop(files.as_ref(), keys, *at, effect) });
        self.done();
        result
    }
}

fn paths_in(files: &IDataObject) -> Vec<PathBuf> {
    unsafe {
        let Ok(items) = SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(files) else { return Vec::new() };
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
    pub total: u64,
}

pub fn drives() -> Vec<Drive> {
    let letters = unsafe { GetLogicalDrives() };
    (0..26).filter(|i| letters >> i & 1 == 1).filter_map(|i| {
        let root = format!("{}:\\", (b'A' + i as u8) as char);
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
    }).collect()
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

        rename(NOWHERE, &first, "kfiles test b.txt").unwrap();
        assert!(second.exists() && !first.exists(), "renaming");

        command(NOWHERE, &[second.clone()], "copy", false);
        folder_command(NOWHERE, &inner, "paste");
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
