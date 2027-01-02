//! The entries of a right-click menu: read from what Windows and other programs put there, and set in order.

use crate::native::shell::verb_of;
use kit::popup::{self, Item, Mark};
use kit::Sprite;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The numbers that Windows gives its entries begin here; those below are our own.
pub const FIRST: u32 = 100;
pub const LAST: u32 = 0x7FFF;
pub const NEW_FOLDER: u32 = 92;
pub const NEW_TEXT: u32 = 93;
pub const UNDO: u32 = 94;
pub const NEW_DOCUMENT: u32 = 95;
/// The class that the suite gives to documents where no other program has them (`kshell/src/claims.rs`).
const DOCUMENT: &str = "ksuite.document";
const PICTURE: i32 = 16;
/// The Terminal of Windows adds itself under this name.
pub const THEIR_TERMINAL: &str = "{9F156763-7844-4DC4-B2B1-901F640F5155}";

/// Leads to the page for shared folders in Settings.
pub const SHARES: &str = "windows.share";

/// An entry and the word that programs know it by.
pub struct Found {
    pub item: Item,
    pub verb: String,
}

#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
enum Group {
    Open,
    Clipboard,
    Programs,
    Change,
    More,
    About,
    /// Has a better version of our own, or belongs to a part of Windows that nobody sees any more.
    Gone,
}

use Group::*;

const KNOWN: [(&str, Group, &str, &str); 37] = [
    ("open", Open, "\u{E8A7}", "Enter"),
    ("kfiles", Open, "\u{E838}", "Enter"),
    ("play", Open, "\u{E768}", "Enter"),
    ("openas", Open, "\u{E7AC}", ""),
    ("edit", Open, "\u{E70F}", ""),
    ("enqueue", Open, "\u{E90B}", ""),
    ("runas", Open, "\u{E7EF}", ""),
    ("print", Open, "\u{E749}", ""),
    ("setdesktopwallpaper", Open, "\u{E91B}", ""),
    ("rotate90", Open, "\u{E7A6}", ""),
    ("rotate270", Open, "\u{E7A7}", ""),
    ("cut", Clipboard, "\u{E8C6}", "Ctrl+X"),
    ("copy", Clipboard, "\u{E8C8}", "Ctrl+C"),
    ("paste", Clipboard, "\u{E77F}", "Ctrl+V"),
    ("pastelink", Clipboard, "\u{E71B}", ""),
    ("copyaspath", Clipboard, "\u{E943}", ""),
    ("rename", Change, "\u{E8AC}", "F2"),
    ("delete", Change, "\u{E74D}", "Del"),
    ("empty", Change, "\u{E74D}", ""),
    ("eject", Change, "\u{F847}", ""),
    ("link", More, "\u{E71B}", ""),
    ("windows.modernshare", More, "\u{E72D}", ""),
    (SHARES, More, "\u{E8F7}", ""),
    ("previousversions", More, "\u{E81C}", ""),
    ("troubleshoot", More, "\u{E90F}", ""),
    ("new", Open, "\u{E710}", ""),
    ("newfolder", Open, "\u{E8F4}", ""),
    ("newlink", Open, "\u{E71B}", ""),
    ("properties", About, "\u{E946}", "Alt+Enter"),
    ("pintostartscreen", Gone, "", ""),
    ("pintohome", Gone, "", ""),
    ("pintohomefile", Gone, "", ""),
    ("explore", Gone, "", ""),
    ("extract", Gone, "", ""),
    ("display", Gone, "", ""),
    ("personalize", Gone, "", ""),
    (THEIR_TERMINAL, Gone, "", ""),
];

fn known(verb: &str) -> Option<&'static (&'static str, Group, &'static str, &'static str)> {
    KNOWN.iter().find(|(name, ..)| name.eq_ignore_ascii_case(verb))
}

/// Lets the programs behind a menu work on it, as the window it belongs to would.
unsafe fn tell(menu: &IContextMenu, message: u32, w: WPARAM, l: LPARAM) {
    if let Ok(menu) = menu.cast::<IContextMenu3>() {
        let _ = menu.HandleMenuMsg2(message, w, l, None);
    } else if let Ok(menu) = menu.cast::<IContextMenu2>() {
        let _ = menu.HandleMenuMsg(message, w, l);
    }
}

/// Reads a menu of Windows. What is in its entries is only read when it is opened.
pub unsafe fn read(menu: &IContextMenu, list: HMENU, at: usize) -> Vec<Found> {
    tell(menu, WM_INITMENUPOPUP, WPARAM(list.0 as usize), LPARAM(at as isize));
    (0..GetMenuItemCount(Some(list)).max(0) as u32).filter_map(|at| one(menu, list, at)).collect()
}

unsafe fn one(menu: &IContextMenu, list: HMENU, at: u32) -> Option<Found> {
    let mut name = [0u16; 260];
    let mut info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_STRING | MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_BITMAP | MIIM_CHECKMARKS | MIIM_DATA,
        dwTypeData: PWSTR(name.as_mut_ptr()),
        cch: name.len() as u32 - 1,
        ..Default::default()
    };
    GetMenuItemInfoW(list, at, true, &mut info).ok()?;
    if info.fType.contains(MFT_SEPARATOR) {
        return Some(Found { item: Item::line(), verb: String::new() });
    }
    let is_theirs = (FIRST..=LAST).contains(&info.wID);
    let verb = if is_theirs { verb_of(menu, info.wID - FIRST) } else { String::new() };
    let mut item = Item::read(info.wID, &String::from_utf16_lossy(&name[..info.cch as usize]));
    if item.is_line() {
        // One that its program would have painted itself.
        item.name = help_of(menu, info.wID.checked_sub(FIRST)?)?;
    }
    item.off = info.fState.0 & (MFS_DISABLED.0 | MFS_GRAYED.0) != 0;
    let mark = if info.fType.contains(MFT_RADIOCHECK) { Mark::Dot } else { Mark::Tick };
    item = item.mark(mark, info.fState.contains(MFS_CHECKED));
    item.picture = picture(menu, &info);
    if !info.hSubMenu.is_invalid() {
        let (menu, inside) = (menu.clone(), info.hSubMenu);
        item.more = popup::More::Later(Box::new(move || read(&menu, inside, at as usize).into_iter().map(dressed).collect()));
    }
    Some(Found { item, verb })
}

unsafe fn help_of(menu: &IContextMenu, id: u32) -> Option<String> {
    let mut words = [0u16; 200];
    let narrow = PSTR(words.as_mut_ptr() as *mut u8);
    menu.GetCommandString(id as usize, GCS_HELPTEXTW, None, narrow, words.len() as u32).ok()?;
    PCWSTR(words.as_ptr()).to_string().ok().filter(|words| !words.is_empty())
}

unsafe fn picture(menu: &IContextMenu, info: &MENUITEMINFOW) -> Option<Sprite> {
    let handle = [info.hbmpItem, info.hbmpUnchecked].into_iter().find(|handle| !handle.is_invalid())?;
    if handle.0 as isize == HBMMENU_CALLBACK.0 as isize {
        return painted(menu, info);
    }
    // The first few numbers stand for signs of Windows' own.
    (handle.0 as usize > 32).then(|| kit::icon::read(handle)).flatten()
}

/// Asks a program to paint the picture of its entry.
unsafe fn painted(menu: &IContextMenu, info: &MENUITEMINFOW) -> Option<Sprite> {
    let mut size = MEASUREITEMSTRUCT { CtlType: ODT_MENU, itemID: info.wID, itemData: info.dwItemData, ..Default::default() };
    tell(menu, WM_MEASUREITEM, WPARAM(0), LPARAM(&mut size as *mut _ as isize));
    let (w, h) = ((size.itemWidth as i32).clamp(PICTURE, 48), (size.itemHeight as i32).clamp(PICTURE, 48));
    let c = kit::Canvas::exact(w, h);
    let draw = DRAWITEMSTRUCT { CtlType: ODT_MENU, itemID: info.wID, itemAction: ODA_DRAWENTIRE, hDC: c.dc, rcItem: RECT { left: 0, top: 0, right: w, bottom: h }, itemData: info.dwItemData, ..Default::default() };
    tell(menu, WM_DRAWITEM, WPARAM(0), LPARAM(&draw as *const _ as isize));
    let _ = GdiFlush();
    let px = c.pixels();
    if px.iter().all(|p| *p == 0) {
        return None;
    }
    let side = w.max(h) as usize;
    let mut square = vec![0; side * side];
    px.chunks_exact(w as usize).enumerate().for_each(|(y, row)| square[y * side..][..row.len()].copy_from_slice(row));
    Some(Sprite::new(side, square))
}

/// Gives an entry that everybody knows its sign and its keys.
pub fn dressed(found: Found) -> Item {
    let mut item = found.item;
    if let Some((_, _, glyph, keys)) = known(&found.verb).filter(|(_, _, glyph, _)| !glyph.is_empty()) {
        item.glyph = Some(glyph);
        item.picture = None;
        if item.keys.is_empty() {
            item.keys = keys.to_string();
        }
    }
    item
}

/// Takes back what was done last, if anything was.
pub fn undo() -> Option<Item> {
    crate::history::name().map(|name| Item::new(UNDO, name).glyph("\u{E7A7}").keys("Ctrl+Z"))
}

fn group_of(found: &Found) -> Group {
    match known(&found.verb) {
        Some((_, group, ..)) => *group,
        // Programs show who they are; what is left are odds and ends of Windows.
        None if found.verb.is_empty() && found.item.picture.is_none() => More,
        None => Programs,
    }
}

/// "New", with what we make ourselves in front of what programs offer.
pub fn new(found: Found, folder: bool) -> Item {
    let mut item = dressed(found);
    // Notepad offers them itself where it is still installed.
    let has_text = kit::registry::subkeys(kit::registry::CLASSES, ".txt").iter().any(|key| key.eq_ignore_ascii_case("ShellNew"));
    let is_document_ours = kit::registry::text(kit::registry::CLASSES, ".docx", "").as_deref() == Some(DOCUMENT);
    let ours = move |theirs: Vec<Item>| {
        let mut all = Vec::new();
        if folder {
            all.push(Item::new(NEW_FOLDER, "Folder").glyph("\u{E8F4}"));
        }
        if !has_text {
            all.push(Item::new(NEW_TEXT, "Text document").glyph("\u{E8A5}"));
        }
        if is_document_ours {
            all.push(Item::new(NEW_DOCUMENT, "Document").glyph("\u{E8A5}"));
        }
        // Windows puts folders first and shortcuts next, in every language.
        for (at, mut item) in theirs.into_iter().enumerate().skip(1) {
            if at == 1 {
                item.glyph = Some("\u{E71B}");
            }
            all.push(item);
        }
        all
    };
    item.more = match std::mem::take(&mut item.more) {
        popup::More::Later(find) => popup::More::Later(Box::new(move || ours(find()))),
        popup::More::Items(items) => popup::More::Items(ours(items)),
        popup::More::None => popup::More::None,
    };
    item
}

/// Only what other programs have added.
pub fn of_programs(found: Vec<Found>) -> Vec<Item> {
    let theirs = |found: &Found| !found.item.is_line() && matches!(group_of(found), Programs | More);
    found.into_iter().filter(theirs).map(dressed).collect()
}

/// The sign that is written like this, if it is one of ours.
pub fn sign(glyph: &str) -> Option<&'static str> {
    KNOWN.iter().map(|(_, _, known, _)| *known).find(|known| !known.is_empty() && *known == glyph)
}

/// The menu in our order. `own` entries follow the way to open what it is for, and `last` comes after all of those;
/// what is seldom used goes into a menu of its own.
pub fn arranged(mut found: Vec<Found>, own: Vec<Item>, last: Vec<Item>) -> Vec<Item> {
    let mut groups = [Open, Clipboard, Programs, Change, More, About, Gone].map(|group| (group, Vec::new()));
    // Windows' own way to share is a part of Explorer's desktop, and without that nothing happens.
    if kit::sight::is_desktop_ours() {
        found.retain(|found| !found.verb.eq_ignore_ascii_case("windows.modernshare"));
    }
    // Folders have two ways to open: in Files, and in Explorer. One is enough.
    if found.iter().any(|found| found.verb == "kfiles") {
        found.retain(|found| found.verb != "open");
    }
    // Songs and films are played when they are opened.
    if found.iter().any(|found| found.verb.eq_ignore_ascii_case("open")) {
        found.retain(|found| !found.verb.eq_ignore_ascii_case("play"));
    }
    found.sort_by_key(|found| KNOWN.iter().position(|(name, ..)| name.eq_ignore_ascii_case(&found.verb)).unwrap_or(KNOWN.len()));
    for mut found in found.into_iter().filter(|found| !found.item.is_line()) {
        if found.verb == "kfiles" {
            found.item.name = "Open".into();
        }
        if found.verb.eq_ignore_ascii_case(SHARES) {
            (found.item.name, found.item.more) = ("Share in the network".into(), popup::More::None);
        }
        let group = group_of(&found);
        let entry = if found.verb.eq_ignore_ascii_case("new") { new(found, false) } else { dressed(found) };
        if let Some((_, items)) = groups.iter_mut().find(|(known, _)| *known == group) {
            items.push(entry);
        }
    }
    let opens = groups[0].1.first().is_some_and(|first| first.keys == "Enter");
    groups[0].1.splice(opens as usize..opens as usize, own);
    groups[0].1.extend(last);
    let mut all = Vec::new();
    for (group, items) in groups {
        match group {
            Gone => {}
            More if items.is_empty() => {}
            More => all.push(Item::new(0, "More").glyph("\u{E712}").with(items)),
            About => all.extend(items),
            _ => {
                all.extend(items);
                all.push(Item::line());
            }
        }
    }
    all
}
