//! The desktop's own right-click menu, and what it does to the icons there. Windows draws the desktop in a
//! program of its own; all it needs from here is asked for from outside.

use crate::folder::By;
use crate::native::entries::{self, Found, FIRST, LAST, NEW_DOCUMENT, NEW_FOLDER, NEW_TEXT, UNDO};
use crate::native::shell::{self, Picked};
use crate::work;
use kit::popup::{self, Item, Mark, More};
use kit::{Canvas, Event, Sprite, View, Win};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SIZES: [(u32, &str, i32); 3] = [(1, "Large icons", 96), (2, "Medium icons", 48), (3, "Small icons", 32)];
const ARRANGE: u32 = 4;
const GRID: u32 = 5;
const ICONS: u32 = 6;
const REFRESH: u32 = 20;
const PASTE: u32 = 21;
const PASTE_LINK: u32 = 22;
const TERMINAL: u32 = 23;
const DISPLAY: u32 = 24;
const LOOK: u32 = 25;
const NEXT: u32 = 26;

const STORAGE: GUID = GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC);
const SUMMARY: GUID = GUID::from_u128(0x28636AA6_953D_11D2_B5D6_00C04FD918D0);
/// What the icons can be sorted by. Those that change over time begin with the newest.
const ORDERS: [(u32, &str, GUID, u32, SORTDIRECTION); 4] = [
    (10, "Name", STORAGE, 10, SORT_ASCENDING),
    (11, "Size", STORAGE, 12, SORT_ASCENDING),
    (12, "Type", SUMMARY, 4, SORT_ASCENDING),
    (13, "Date", STORAGE, 14, SORT_DESCENDING),
];

/// The command that shows and hides the icons, as Windows' own menu sends it.
const TOGGLE_ICONS: usize = 0x7402;
/// How Explorer has its desktop, as far as ours can do the same.
pub struct Arrangement {
    pub side: i32,
    pub arranged: bool,
    pub shown: bool,
    /// The names of what is there, as paths, and the upper left corner of each icon on the screen.
    pub places: Vec<(PathBuf, POINT)>,
}

pub fn arrangement() -> Option<Arrangement> {
    let desk = Desk::find().ok()?;
    let window = desk.window();
    let place = |at| unsafe {
        let item = desk.icons.Item(at).ok()?;
        let place = desk.icons.GetItemPosition(item);
        CoTaskMemFree(Some(item as *const _));
        let mut place = place.ok()?;
        let _ = ClientToScreen(window, &mut place);
        Some((shell::path_of(&desk.icons.GetItem(at).ok()?)?, place))
    };
    let count = unsafe { desk.icons.ItemCount(SVGIO_ALLVIEW) }.unwrap_or(0);
    let side = desk.size();
    Some(Arrangement {
        side: SIZES.iter().map(|(.., known)| *known).min_by_key(|known| (known - side).abs())?,
        arranged: desk.has(FWF_AUTOARRANGE),
        shown: unsafe { IsWindowVisible(FindWindowExW(Some(window), None, w!("SysListView32"), None).unwrap_or(window)) }.as_bool(),
        places: (0..count).filter_map(place).collect(),
    })
}

const RENAME: u32 = (SVSI_EDIT.0 | SVSI_SELECT.0 | SVSI_FOCUSED.0 | SVSI_DESELECTOTHERS.0) as u32;
/// How often to look for an icon that has to appear yet.
const PATIENCE: u32 = 75;
/// How old the kept entries of other programs may get.
const FRESH: Duration = Duration::from_secs(600);

struct Desk {
    view: IShellView,
    icons: IFolderView2,
}

impl Desk {
    fn find() -> Result<Self> {
        unsafe {
            let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
            let mut window = 0;
            let found = windows.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &VARIANT::default(), SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH)?;
            let browser: IShellBrowser = found.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
            let view = browser.QueryActiveShellView()?;
            Ok(Self { icons: view.cast()?, view })
        }
    }

    fn window(&self) -> HWND {
        unsafe { self.view.GetWindow() }.unwrap_or_default()
    }

    fn chosen(&self) -> Vec<PathBuf> {
        unsafe {
            if !self.icons.ItemCount(SVGIO_SELECTION).is_ok_and(|count| count > 0) {
                return Vec::new();
            }
            let Ok(items) = self.icons.Items::<IShellItemArray>(SVGIO_SELECTION) else { return Vec::new() };
            let count = items.GetCount().unwrap_or(0);
            (0..count).filter_map(|at| shell::path_of(&items.GetItemAt(at).ok()?)).collect()
        }
    }

    fn flags(&self) -> FOLDERFLAGS {
        FOLDERFLAGS(unsafe { self.icons.GetCurrentFolderFlags() }.unwrap_or_default() as i32)
    }

    fn has(&self, flag: FOLDERFLAGS) -> bool {
        self.flags().0 & flag.0 != 0
    }

    fn size(&self) -> i32 {
        let (mut mode, mut size) = (FOLDERVIEWMODE::default(), 0);
        let _ = unsafe { self.icons.GetViewModeAndIconSize(&mut mode, &mut size) };
        size
    }

    fn turn(&self, flag: FOLDERFLAGS) {
        let on = if self.has(flag) { 0 } else { flag.0 as u32 };
        let _ = unsafe { self.icons.SetCurrentFolderFlags(flag.0 as u32, on) };
    }

    fn sorted(&self) -> Option<u32> {
        let mut first = [SORTCOLUMN::default()];
        unsafe { self.icons.GetSortColumns(&mut first) }.ok()?;
        let PROPERTYKEY { fmtid, pid } = first[0].propkey;
        ORDERS.iter().find(|(_, _, known, number, _)| (*known, *number) == (fmtid, pid)).map(|(id, ..)| *id)
    }

    fn sort(&self, by: usize) {
        let (_, _, fmtid, pid, direction) = ORDERS[by];
        let _ = unsafe { self.icons.SetSortColumns(&[SORTCOLUMN { propkey: PROPERTYKEY { fmtid, pid }, direction }]) };
    }

    /// Lets the user write a new name under the chosen icon.
    fn rename(&self) {
        unsafe {
            if let Ok(at) = self.icons.GetFocusedItem() {
                let _ = self.icons.SelectItem(at, RENAME);
            }
        }
    }

    /// Puts what was just made at `at` and lets the user name it.
    fn name(&self, made: &Path, at: POINT) {
        let path = HSTRING::from(made.as_os_str());
        let news = if made.is_dir() { SHCNE_MKDIR } else { SHCNE_CREATE };
        unsafe {
            SHChangeNotify(news, SHCNF_PATHW | SHCNF_FLUSH, Some(path.as_ptr() as *const _), None);
            for _ in 0..PATIENCE {
                if let Some(entry) = self.find_icon(made) {
                    let mut place = at;
                    let _ = ScreenToClient(self.window(), &mut place);
                    if let Ok(item) = self.icons.Item(entry) {
                        let free = !self.has(FWF_AUTOARRANGE);
                        let place = Some(&place as *const POINT).filter(|_| free);
                        let _ = self.icons.SelectAndPositionItems(1, &(item as *const _), place, (SVSI_SELECT.0 | SVSI_DESELECTOTHERS.0) as u32);
                        CoTaskMemFree(Some(item as *const _));
                    }
                    let _ = self.icons.SelectItem(entry, RENAME);
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    unsafe fn find_icon(&self, wanted: &Path) -> Option<i32> {
        let count = self.icons.ItemCount(SVGIO_ALLVIEW).unwrap_or(0);
        // New ones come last.
        (0..count).rev().find(|at| self.icons.GetItem::<IShellItem>(*at).ok().and_then(|item| shell::path_of(&item)).is_some_and(|path| path == wanted))
    }

    /// Where a menu opens that was asked for with the keyboard: at the chosen icon.
    fn spot(&self) -> Option<POINT> {
        unsafe {
            self.icons.ItemCount(SVGIO_SELECTION).ok().filter(|count| *count > 0)?;
            let item = self.icons.Item(self.icons.GetFocusedItem().ok()?).ok()?;
            let place = self.icons.GetItemPosition(item);
            CoTaskMemFree(Some(item as *const _));
            let mut place = place.ok()?;
            let side = self.size() / 2;
            (place.x, place.y) = (place.x + side, place.y + side);
            ClientToScreen(self.window(), &mut place).as_bool().then_some(place)
        }
    }

    fn looks(&self) -> Looks {
        let has = |flag| self.has(flag);
        Looks { side: self.size(), sorted: self.sorted(), arranged: has(FWF_AUTOARRANGE), grid: Some(has(FWF_SNAPTOGRID)), shown: !has(FWF_NOICONS) }
    }

    fn act(&self, id: u32) {
        unsafe {
            match id {
                1..=3 => _ = self.icons.SetViewModeAndIconSize(FVM_ICON, SIZES[id as usize - 1].2),
                ARRANGE => self.turn(FWF_AUTOARRANGE),
                GRID => self.turn(FWF_SNAPTOGRID),
                ICONS => _ = PostMessageW(Some(self.window()), WM_COMMAND, WPARAM(TOGGLE_ICONS), LPARAM(0)),
                10..=13 => self.sort(id as usize - 10),
                REFRESH => _ = self.view.Refresh(),
                _ => {}
            }
        }
    }
}

/// How a desktop shows its icons, which is what the menu puts its marks at.
pub struct Looks {
    pub side: i32,
    pub sorted: Option<u32>,
    pub arranged: bool,
    /// None where icons are always on the grid.
    pub grid: Option<bool>,
    pub shown: bool,
}

/// What was picked and is for the desktop itself to do.
#[derive(Debug, PartialEq)]
pub enum Wish {
    Side(i32),
    Arrange,
    Icons,
    Sort(By),
    Refresh,
}

impl Wish {
    pub fn of(id: u32) -> Option<Self> {
        Some(match id {
            1..=3 => Self::Side(SIZES[id as usize - 1].2),
            ARRANGE => Self::Arrange,
            ICONS => Self::Icons,
            10 => Self::Sort(By::Name),
            11 => Self::Sort(By::Size),
            12 => Self::Sort(By::Type),
            13 => Self::Sort(By::Modified),
            REFRESH => Self::Refresh,
            _ => return None,
        })
    }
}

/// How the menu of the desktop itself ended.
pub enum Outcome {
    Nothing,
    /// The number of an entry that is about the icons.
    Act(u32),
    /// Something new, which still needs its name.
    Made(PathBuf),
}

/// Holds the keyboard while the menu is open; nothing of it is seen.
struct Holder;

impl View for Holder {
    fn event(&mut self, _: Win, _: Event) {}

    fn frame(&mut self, _: Win, _: &mut Canvas, _: f32) -> bool {
        false
    }
}

/// `--desk X Y`: the menu for what is chosen on the desktop, or for the desktop itself. -1 -1 is the keyboard.
pub fn open(at: POINT) {
    let desk = Desk::find().ok();
    let by_keys = (at.x, at.y) == (-1, -1);
    let at = if by_keys { desk.as_ref().and_then(Desk::spot).unwrap_or_else(kit::window::pointer) } else { at };
    let Ok(holder) = Win::overlay("Desktop menu", WINDOW_EX_STYLE(0), Box::new(Holder)) else { return };
    holder.place(at.x, at.y, 1, 1);
    holder.show(SW_SHOWNOACTIVATE);
    holder.focus();
    let window = desk.as_ref().map(Desk::window).unwrap_or_default();
    // Without this, whatever window comes next would be in front afterwards.
    let give_back = || unsafe {
        let _ = SetForegroundWindow(GetAncestor(window, GA_ROOT));
        holder.hide();
    };
    let folder = shell::desktop();
    let chosen = desk.as_ref().map(Desk::chosen).unwrap_or_default();
    if chosen.is_empty() {
        match background(holder, desk.as_ref().map(Desk::looks), &folder, at, &give_back) {
            Outcome::Act(id) => desk.iter().for_each(|desk| desk.act(id)),
            Outcome::Made(made) => desk.iter().for_each(|desk| desk.name(&made, at)),
            Outcome::Nothing => {}
        }
    } else {
        match shell::menu(holder, &folder, &chosen, at, Vec::new(), &give_back) {
            Picked::Open => chosen.iter().for_each(|path| shell::show_or_open(holder, path)),
            Picked::Rename => desk.iter().for_each(Desk::rename),
            Picked::Made(path) => desk.iter().for_each(|desk| desk.name(&path, at)),
            _ => {}
        }
    }
    shell::finish_opening();
    outlast(holder);
}

pub fn background(holder: Win, looks: Option<Looks>, folder: &Path, at: POINT, give_back: &dyn Fn()) -> Outcome {
    let kept = Kept::load();
    let is_old = kept.as_ref().is_none_or(|(_, age)| *age > FRESH);
    let kept = kept.map(|(kept, _)| kept).or_else(|| real(holder).map(|(_, kept)| kept)).unwrap_or_default();
    let picked = popup::show(holder, at, entries_of(looks, found(&kept)));
    give_back();
    let made = |made: Option<PathBuf>| made.map_or(Outcome::Nothing, Outcome::Made);
    let mut outcome = Outcome::Nothing;
    match picked {
        Some(PASTE) => shell::paste(holder, folder),
        Some(UNDO) => work::undo(holder, false),
        Some(PASTE_LINK) => shell::folder_command(holder, folder, "pastelink"),
        Some(TERMINAL) => shell::open_terminal(folder),
        Some(DISPLAY) => settings("display"),
        Some(LOOK) => settings("look"),
        Some(NEXT) => _ = kit::sibling("kshell.exe").map(|bar| std::process::Command::new(bar).args(["--wallpaper", "next"]).spawn()),
        Some(NEW_FOLDER) => outcome = made(shell::new_folder(folder).ok()),
        Some(NEW_TEXT) => outcome = made(shell::new_text(folder).ok()),
        Some(NEW_DOCUMENT) => outcome = made(shell::new_document(folder).ok()),
        Some(id @ FIRST..=LAST) => return made(shell::made_by(folder, || pick(holder, &kept, (id - FIRST) as usize, at, folder))),
        Some(id) => outcome = Outcome::Act(id),
        None => {}
    }
    if is_old {
        real(holder).iter().for_each(|(_, kept)| Kept::save(kept));
    }
    outcome
}

fn settings(page: &str) {
    if let Some(own) = kit::sibling("ksettings.exe") {
        let _ = std::process::Command::new(own).arg(page).spawn();
    }
}

fn can_paste() -> bool {
    unsafe {
        let shells = RegisterClipboardFormatW(w!("Shell IDList Array"));
        let virtuals = RegisterClipboardFormatW(w!("FileGroupDescriptorW"));
        shell::can_paste() || [shells, virtuals].iter().any(|format| IsClipboardFormatAvailable(*format).is_ok())
    }
}

fn entries_of(looks: Option<Looks>, found: Vec<Found>) -> Vec<Item> {
    let mut all = Vec::new();
    if let Some(looks) = looks {
        let mut view: Vec<Item> = SIZES.iter().map(|(id, name, side)| Item::new(*id, *name).mark(Mark::Dot, *side == looks.side)).collect();
        view.extend([Item::line(), Item::new(ARRANGE, "Auto arrange").mark(Mark::Tick, looks.arranged)]);
        view.extend(looks.grid.map(|on| Item::new(GRID, "Align to grid").mark(Mark::Tick, on)));
        view.extend([Item::line(), Item::new(ICONS, "Show desktop icons").mark(Mark::Tick, looks.shown)]);
        let sort = ORDERS.iter().map(|(id, name, ..)| Item::new(*id, *name).mark(Mark::Dot, looks.sorted == Some(*id))).collect();
        all.extend([
            Item::new(0, "View").glyph("\u{E8A9}").with(view),
            Item::new(0, "Sort by").glyph("\u{E8CB}").with(sort),
            Item::new(REFRESH, "Refresh").glyph("\u{E72C}"),
            Item::line(),
        ]);
    }
    let files = can_paste();
    all.push(Item::new(PASTE, "Paste").glyph("\u{E77F}").keys("Ctrl+V").off(!files));
    if files {
        all.push(Item::new(PASTE_LINK, "Paste as shortcuts").glyph("\u{E71B}"));
    }
    all.extend(entries::undo());
    all.push(Item::line());
    let (new, rest): (Vec<Found>, Vec<Found>) = found.into_iter().partition(|found| found.verb.eq_ignore_ascii_case("new"));
    all.extend(new.into_iter().map(|found| entries::new(found, true)));
    all.push(Item::line());
    if kit::sibling("kterm.exe").is_some() {
        all.push(Item::new(TERMINAL, "Open in Terminal").glyph("\u{E756}"));
    }
    all.extend(entries::of_programs(rest));
    all.push(Item::line());
    if kit::slides::wish().is_some() {
        all.push(Item::new(NEXT, "Next background").glyph("\u{E8B1}"));
    }
    all.extend([Item::new(DISPLAY, "Display settings").glyph("\u{E7F4}"), Item::new(LOOK, "Personalize").glyph("\u{E771}")]);
    all
}

/// The menu as Windows and all programs fill it, which takes them more than a tenth of a second.
fn real(holder: Win) -> Option<(IContextMenu, Vec<Kept>)> {
    unsafe {
        let desktop: IShellFolder = SHGetDesktopFolder().ok()?;
        let menu: IContextMenu = desktop.CreateViewObject(holder.hwnd).ok()?;
        let list = CreatePopupMenu().ok()?;
        let _ = menu.QueryContextMenu(list, 0, FIRST, LAST, CMF_NORMAL);
        let mut kept = Vec::new();
        entries::read(&menu, list, 0).into_iter().for_each(|found| Kept::take(found, 0, &mut kept));
        Some((menu, kept))
    }
}

/// Does what stands behind a kept entry: now the real one is needed.
fn pick(holder: Win, kept: &[Kept], at: usize, place: POINT, folder: &Path) {
    let Some((menu, now)) = real(holder) else { return };
    let wanted = Kept::names(kept, at);
    let same = |i: &usize| if kept[at].verb.is_empty() { Kept::names(&now, *i) == wanted } else { now[*i].verb == kept[at].verb };
    if let Some(entry) = (0..now.len()).find(same) {
        let _ = shell::invoke(holder, &menu, PCSTR((now[entry].id - FIRST) as usize as *const u8), place, folder, false);
    }
    Kept::save(&now);
}

/// An entry of another program, kept so that the menu can open at once the next time.
#[derive(Default)]
struct Kept {
    deep: u8,
    verb: String,
    name: String,
    keys: String,
    off: bool,
    mark: Mark,
    picture: Option<Sprite>,
    glyph: Option<&'static str>,
    /// Its number in the real menu, which is another one every time.
    id: u32,
}

impl Kept {
    fn path() -> PathBuf {
        kit::settings::folder().join("menu.idx")
    }

    fn take(found: Found, deep: u8, out: &mut Vec<Self>) {
        let Found { item, verb } = found;
        out.push(Self { deep, verb, name: item.name, keys: item.keys, off: item.off, mark: item.mark, picture: item.picture, glyph: item.glyph, id: item.id });
        let inside = match item.more {
            More::None => return,
            More::Items(items) => items,
            More::Later(find) => find(),
        };
        inside.into_iter().for_each(|item| Self::take(Found { item, verb: String::new() }, deep + 1, out));
    }

    /// The names that lead to an entry.
    fn names(all: &[Self], at: usize) -> Vec<&str> {
        let (mut names, mut deep) = (vec![all[at].name.as_str()], all[at].deep);
        for entry in all[..at].iter().rev() {
            if entry.deep < deep {
                names.push(&entry.name);
                deep = entry.deep;
            }
        }
        names
    }

    fn write(all: &[Self]) -> Vec<u8> {
        let mut out = Vec::new();
        for kept in all {
            out.extend([kept.deep, kept.off as u8, kept.mark as u8]);
            for text in [kept.verb.as_str(), &kept.name, &kept.keys, kept.glyph.unwrap_or_default()] {
                out.extend((text.len() as u16).to_le_bytes());
                out.extend(text.as_bytes());
            }
            out.extend((kept.picture.as_ref().map_or(0, |picture| picture.size) as u16).to_le_bytes());
            kept.picture.iter().flat_map(|picture| &picture.px).for_each(|p| out.extend(p.to_le_bytes()));
        }
        out
    }

    fn save(all: &[Self]) {
        let _ = std::fs::write(Self::path(), Self::write(all));
    }

    /// The entries and how old they are.
    fn load() -> Option<(Vec<Self>, Duration)> {
        let age = std::fs::metadata(Self::path()).ok()?.modified().ok()?.elapsed().unwrap_or_default();
        Some((Self::read(&std::fs::read(Self::path()).ok()?)?, age))
    }

    fn read(mut bytes: &[u8]) -> Option<Vec<Self>> {
        fn part<'a>(bytes: &mut &'a [u8], long: usize) -> Option<&'a [u8]> {
            let (first, rest) = bytes.split_at_checked(long)?;
            *bytes = rest;
            Some(first)
        }
        let number = |bytes: &mut &[u8]| Some(u16::from_le_bytes(part(bytes, 2)?.try_into().ok()?) as usize);
        let mut all = Vec::new();
        while !bytes.is_empty() {
            let head = part(&mut bytes, 3)?;
            let mut text = || {
                let long = number(&mut bytes)?;
                String::from_utf8(part(&mut bytes, long)?.to_vec()).ok()
            };
            let (verb, name, keys, glyph) = (text()?, text()?, text()?, text()?);
            let side = number(&mut bytes)?;
            let px = part(&mut bytes, side * side * 4)?.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]])).collect();
            let mark = [Mark::None, Mark::Tick, Mark::Dot].into_iter().find(|mark| *mark as u8 == head[2])?;
            all.push(Self { deep: head[0], verb, name, keys, off: head[1] != 0, mark, picture: (side > 0).then(|| Sprite::new(side, px)), glyph: entries::sign(&glyph), id: 0 });
        }
        Some(all)
    }
}

/// The kept entries as a menu again; each one has its place in the list as its number.
fn found(all: &[Kept]) -> Vec<Found> {
    fn level(all: &[Kept], at: &mut usize, deep: u8) -> Vec<Found> {
        let mut found = Vec::new();
        while let Some(kept) = all.get(*at).filter(|kept| kept.deep >= deep) {
            let mut item = Item::new(FIRST + *at as u32, kept.name.clone()).keys(kept.keys.clone()).off(kept.off).mark(kept.mark, true);
            (item.picture, item.glyph) = (kept.picture.clone(), kept.glyph);
            *at += 1;
            let inside: Vec<Item> = level(all, at, deep + 1).into_iter().map(entries::dressed).collect();
            if !inside.is_empty() {
                item = item.with(inside);
            }
            found.push(Found { item, verb: kept.verb.clone() });
        }
        found
    }
    level(all, &mut 0, 0)
}

/// Windows shows properties and questions in windows of this program, so it stays until they are closed.
fn outlast(holder: Win) {
    const GRACE: Duration = Duration::from_millis(1200);
    const LOOK: u32 = 200;
    let since = std::cell::Cell::new(Instant::now());
    holder.timer(1, LOOK, 0);
    kit::window::run_until(|| {
        if has_windows() {
            since.set(Instant::now());
        }
        since.get().elapsed() > GRACE
    });
}

fn has_windows() -> bool {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        // Input methods keep windows without a title bar here all the time.
        let has_title = GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        let is_ours = process == GetCurrentProcessId() && has_title && IsWindowVisible(window).as_bool();
        if is_ours {
            *(found.0 as *mut bool) = true;
        }
        BOOL(!is_ours as i32)
    }
    let mut found = false;
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&mut found as *mut _ as isize)) };
    found
}

/// `--desk-shot OUT`: draws the menu into pictures, as it is right now.
pub fn shot(out: &str) {
    let nowhere = Win { hwnd: HWND::default() };
    let start = Instant::now();
    let desk = Desk::find().ok();
    let kept = real(nowhere).map(|(_, kept)| kept).unwrap_or_default();
    let taken = start.elapsed();
    let items = || entries_of(desk.as_ref().map(Desk::looks), found(&kept));
    for (i, inside) in [None, Some("View"), Some("New")].into_iter().enumerate() {
        let _ = popup::picture(items(), Some("Refresh").filter(|_| inside.is_none()), inside).save(&format!("{out}-{i}.png"));
    }
    println!("{taken:?}, chosen {}", desk.map_or(0, |desk| desk.chosen().len()));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes a folder on the real desktop, starts to name it as the menu does, and takes it away again.
    #[test]
    #[ignore]
    fn names_something_new() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let desk = Desk::find().unwrap();
        let were_hidden = desk.has(FWF_NOICONS);
        if were_hidden {
            desk.act(ICONS);
            std::thread::sleep(Duration::from_millis(400));
        }
        // The icons only take a new name while they have the keyboard, which they get here without coming to the front.
        unsafe {
            use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
            use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
            let (own, theirs) = (GetCurrentThreadId(), GetWindowThreadProcessId(desk.window(), None));
            let _ = AttachThreadInput(own, theirs, true);
            let _ = SetFocus(FindWindowExW(Some(desk.window()), None, w!("SysListView32"), None).ok());
            let _ = AttachThreadInput(own, theirs, false);
        }
        let made = shell::new_folder(&shell::desktop()).unwrap();
        let start = Instant::now();
        desk.name(&made, POINT { x: 1200, y: 700 });
        let edit = || unsafe {
            let list = FindWindowExW(Some(desk.window()), None, w!("SysListView32"), None).unwrap_or_default();
            FindWindowExW(Some(list), None, w!("Edit"), None).ok().filter(|edit| IsWindowVisible(*edit).as_bool())
        };
        let patience = Instant::now();
        while edit().is_none() && patience.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("after {:?}: naming {}, chosen {:?}, at {:?}", start.elapsed(), edit().is_some(), desk.chosen() == [made.clone()], desk.spot());
        if let Some(edit) = edit() {
            let _ = unsafe { SendMessageW(edit, WM_KEYDOWN, Some(WPARAM(0x1B)), None) };
        }
        std::fs::remove_dir(&made).unwrap();
        if were_hidden && !desk.has(FWF_NOICONS) {
            desk.act(ICONS);
            std::thread::sleep(Duration::from_millis(400));
        }
        println!("still naming: {}, sorted by {:?}, size {}, flags {:x}", edit().is_some(), desk.sorted(), desk.size(), desk.flags().0);
    }

    fn kept(deep: u8, verb: &str, name: &str) -> Kept {
        Kept { deep, verb: verb.into(), name: name.into(), ..Default::default() }
    }

    #[test]
    fn kept_entries_come_back_as_they_were() {
        let mut all = vec![kept(0, "New", "New"), kept(1, "", "Folder"), kept(1, "", ""), kept(1, "", "Archive"), kept(0, "", "NVIDIA App")];
        all[4].picture = Some(Sprite::new(2, vec![1, 2, 3, 4]));
        (all[3].off, all[1].mark) = (true, Mark::Dot);
        let bytes = Kept::write(&all);
        let again = Kept::read(&bytes).unwrap();
        assert_eq!(again.len(), all.len());
        assert!(again.iter().zip(&all).all(|(a, b)| (a.deep, &a.verb, &a.name, a.off, a.mark) == (b.deep, &b.verb, &b.name, b.off, b.mark)));
        assert_eq!(again[4].picture.as_ref().unwrap().px, [1, 2, 3, 4]);
        assert!(Kept::read(&bytes[..bytes.len() - 3]).is_none(), "a file that was cut off is not used");
    }

    #[test]
    fn a_kept_entry_leads_back_to_the_real_one() {
        let all = [kept(0, "New", "New"), kept(1, "", "Folder"), kept(1, "", "Archive"), kept(0, "", "App")];
        assert_eq!(Kept::names(&all, 2), ["Archive", "New"]);
        let tree = found(&all);
        assert_eq!(tree.iter().map(|found| found.item.id).collect::<Vec<_>>(), [FIRST, FIRST + 3]);
        let More::Items(inside) = &tree[0].item.more else { panic!() };
        assert_eq!(inside.iter().map(|item| item.id).collect::<Vec<_>>(), [FIRST + 1, FIRST + 2]);
    }
}
