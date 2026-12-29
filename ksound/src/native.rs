//! Small pieces of Windows the window needs: menus, shortcuts, dropped files and choosing files.

use crate::board::Key;
use kit::popup;
use kit::window::key_down;
use kit::Win;
use kpick::files::Wish;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;

pub enum Item {
    /// Number, text and whether it carries a tick.
    Row(usize, String, bool),
    More(&'static str, Vec<Item>),
    Line,
}

/// Opens a website or a program the way Start does.
pub fn open(target: &Path) {
    if let Some(bar) = kit::sibling("kshell.exe") {
        let _ = Command::new(bar).arg("--open").arg(target).arg("open").spawn();
    }
}

/// Shows a menu and returns the number picked, or 0.
pub fn menu(win: Win, items: &[Item], x: f32, y: f32) -> usize {
    popup::show(win, win.screen(x, y), items.iter().map(entry).collect()).unwrap_or(0) as usize
}

fn entry(item: &Item) -> popup::Item {
    match item {
        Item::Row(number, text, on) => popup::Item::new(*number as u32, text.as_str()).mark(popup::Mark::Tick, *on),
        Item::More(text, items) => popup::Item::new(0, *text).with(items.iter().map(entry).collect()),
        Item::Line => popup::Item::line(),
    }
}

/// The keys held together with `code` right now, or None for a key that only modifies others.
pub fn pressed(code: u16) -> Option<Key> {
    let modifies = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_CAPITAL, VK_NUMLOCK].iter().any(|key| key.0 == code);
    let held = [(VK_CONTROL, MOD_CONTROL), (VK_MENU, MOD_ALT), (VK_SHIFT, MOD_SHIFT)];
    let with = held.iter().filter(|(key, _)| key_down(*key)).fold(0, |all, (_, with)| all | with.0);
    (!modifies).then_some(Key { code, with })
}

/// A shortcut takes its key away from every other program, so plain typing keys are refused.
pub fn blocks_typing(key: Key) -> bool {
    let alone = key.with & (MOD_CONTROL | MOD_ALT).0 == 0;
    let types = matches!(key.code, 0x30..=0x5A | 0xBA..=0xE2) || [VK_SPACE, VK_RETURN, VK_TAB, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN].iter().any(|k| k.0 == key.code);
    alone && types
}

pub fn key_name(key: Key) -> String {
    let mut name = String::new();
    for (with, text) in [(MOD_CONTROL, "Ctrl "), (MOD_ALT, "Alt "), (MOD_SHIFT, "Shift ")] {
        if key.with & with.0 != 0 {
            name += text;
        }
    }
    unsafe {
        let scan = MapVirtualKeyW(key.code as u32, MAPVK_VK_TO_VSC_EX);
        // Keys left of the number pad share its codes and are told apart by one bit.
        let beside = matches!(key.code, 0x21..=0x2E | 0x6F | 0x90) || scan >> 8 == 0xE0;
        let mut text = [0u16; 40];
        let length = GetKeyNameTextW(((scan & 0xFF) << 16 | (beside as u32) << 24) as i32, &mut text);
        name + &String::from_utf16_lossy(&text[..length.max(0) as usize])
    }
}

/// Shortcuts are numbered by their place; the spare ones of place 3 are `SPARE + 3` and so on.
const SPARE: usize = 4096;

/// Takes `keys` away from other programs. Returns the first that another one already holds.
pub fn listen(win: Win, before: usize, keys: &[Option<Key>]) -> Option<Key> {
    let register = |id: usize, key: Key, extra: HOT_KEY_MODIFIERS| unsafe {
        RegisterHotKey(Some(win.hwnd), id as i32, HOT_KEY_MODIFIERS(key.with) | extra | MOD_NOREPEAT, key.code as u32).is_ok()
    };
    let held = [HOT_KEY_MODIFIERS(0), MOD_SHIFT, MOD_CONTROL];
    for id in (0..before.max(keys.len())).flat_map(|id| (0..held.len()).map(move |n| n * SPARE + id)) {
        let _ = unsafe { UnregisterHotKey(Some(win.hwnd), id as i32) };
    }
    let keys = || keys.iter().enumerate().filter_map(|(id, key)| Some((id, (*key)?)));
    let taken = keys().filter(|(id, key)| !register(*id, *key, held[0])).map(|(_, key)| key).collect::<Vec<_>>();
    // A key on its own also works for someone who is sprinting or crouching in a game.
    for (id, key) in keys().filter(|(_, key)| key.with == 0) {
        (1..held.len()).for_each(|n| _ = register(n * SPARE + id, key, held[n]));
    }
    taken.first().copied()
}

/// Which of the keys given to `listen` a WM_HOTKEY number stands for.
pub fn heard(id: usize) -> usize {
    id % SPARE
}

pub fn accept_files(win: Win) {
    unsafe { DragAcceptFiles(win.hwnd, true) };
}

pub fn dropped(handle: usize) -> Vec<PathBuf> {
    let drop = HDROP(handle as *mut _);
    unsafe {
        let paths = (0..DragQueryFileW(drop, u32::MAX, None)).map(|i| {
            let mut text = vec![0; DragQueryFileW(drop, i, None) as usize + 1];
            let length = DragQueryFileW(drop, i, Some(&mut text)) as usize;
            std::ffi::OsString::from_wide(&text[..length]).into()
        });
        let paths = paths.collect();
        DragFinish(drop);
        paths
    }
}

const SOUNDS: &str = "*.mp3;*.wav;*.ogg;*.oga;*.opus;*.flac;*.m4a;*.m4b;*.aac;*.wma;*.aif;*.aiff;*.caf;*.mka;*.webm;*.mp2;*.mp4";

/// Lets the user choose sounds in Files.
pub fn choose(owner: usize) -> Vec<PathBuf> {
    let types = [("Sounds", SOUNDS), ("Every file", "*.*")];
    Wish { mode: "many", title: "Add sounds", near: None, name: "", types: &types, kind: 0 }.ask(HWND(owner as *mut _))
}

/// Starts the process that gives an app its volume back if this one ends without doing so.
pub fn start_guard() -> bool {
    let start = |program| Command::new(program).args(["--guard", &std::process::id().to_string()]).creation_flags(CREATE_NO_WINDOW.0).spawn();
    std::env::current_exe().and_then(start).is_ok()
}

pub fn show_in_folder(path: &Path) {
    if let Some(files) = kit::sibling("kfiles.exe") {
        let _ = Command::new(files).arg("--select").arg(path).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_read_the_way_they_are_printed() {
        let name = |code: VIRTUAL_KEY, with: u32| key_name(Key { code: code.0, with });
        assert_eq!(name(VK_F5, 0), "F5");
        assert_eq!(name(VK_G, (MOD_CONTROL | MOD_SHIFT).0), "Ctrl Shift G");
        assert_ne!(name(VK_NUMPAD7, 0), name(VK_HOME, 0));
        assert!(!name(VK_NUMPAD7, 0).is_empty());
    }

    #[test]
    fn single_keys_also_work_with_shift_or_ctrl_held() {
        let thread = Win { hwnd: HWND::default() };
        let key = |code: VIRTUAL_KEY, with: u32| Some(Key { code: code.0, with });
        let free = |with: HOT_KEY_MODIFIERS, code: VIRTUAL_KEY| unsafe {
            let free = RegisterHotKey(None, 1, with, code.0 as u32).is_ok();
            let _ = UnregisterHotKey(None, 1);
            free
        };
        assert_eq!(listen(thread, 0, &[None, None, key(VK_F23, 0), key(VK_F23, MOD_SHIFT.0), key(VK_F24, MOD_CONTROL.0)]), None);
        assert!(!free(HOT_KEY_MODIFIERS(0), VK_F23) && !free(MOD_SHIFT, VK_F23) && !free(MOD_CONTROL, VK_F23));
        assert!(!free(MOD_CONTROL, VK_F24) && free(MOD_CONTROL | MOD_SHIFT, VK_F24));
        assert_eq!([2, SPARE + 2, 2 * SPARE + 2].map(heard), [2, 2, 2]);
        listen(thread, 5, &[]);
        assert!(free(HOT_KEY_MODIFIERS(0), VK_F23) && free(MOD_SHIFT, VK_F23) && free(MOD_CONTROL, VK_F23) && free(MOD_CONTROL, VK_F24));
    }

    #[test]
    fn typing_keys_need_ctrl_or_alt() {
        let blocks = |code: VIRTUAL_KEY, with: u32| blocks_typing(Key { code: code.0, with });
        assert!(blocks(VK_G, 0) && blocks(VK_G, MOD_SHIFT.0) && blocks(VK_1, 0) && blocks(VK_SPACE, 0) && blocks(VK_OEM_COMMA, 0));
        assert!(!blocks(VK_G, MOD_CONTROL.0) && !blocks(VK_F5, 0) && !blocks(VK_NUMPAD1, 0) && !blocks(VK_INSERT, 0));
    }
}
