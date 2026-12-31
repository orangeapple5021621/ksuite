//! Notices a lone tap of the Windows key, that key together with some others, Print Screen, Ctrl+Esc, Ctrl+Shift+Esc
//! and Alt+Tab, and leaves every other key alone. Without Explorer it also sees to what Explorer would answer.

use crate::snap::Way;
use crate::spaces::Step;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TAPPED: u32 = WM_APP + 1;
pub const FILES: u32 = WM_APP + 2;
pub const TASKS: u32 = WM_APP + 9;
pub const SETTINGS: u32 = WM_APP + 13;
pub const NOTICES: u32 = WM_APP + 20;
pub const SCREENS: u32 = WM_APP + 23;
/// Something on the screen is to be taken; carries a `Snip`.
pub const SNIP: u32 = WM_APP + 24;
/// Win+Tab, with 0, or what a key asks of the overview, with a `Turn` and 1 added to it.
pub const OVERVIEW: u32 = WM_APP + 16;
/// Win+R.
pub const COMMAND: u32 = WM_APP + 29;
/// With 0 for emoji and 1 for what was copied before.
pub const INSERT: u32 = WM_APP + 45;
/// Win+D.
pub const DESKTOP: u32 = WM_APP + 43;
/// Another desktop; carries a `Step`.
pub const SPACE: u32 = WM_APP + 47;
/// Win with an arrow; carries a `Way`, and whether Shift was held.
pub const MOVE: u32 = WM_APP + 44;
/// Win with one of `MORE`; carries that key.
pub const WITH: u32 = WM_APP + 46;
/// Win+Ctrl+Q comes the same way too, as the key for help that no keyboard has anymore.
pub const HELP: usize = VK_HELP.0 as usize;
/// Comes the same way from the desktop, where Alt+F4 turns the PC off.
pub const LEAVE: usize = VK_F4.0 as usize;
/// Tells the window switcher what to do; carries a `Turn`.
pub const SWITCH: u32 = WM_APP + 10;

/// Keys that do something with Win and nothing else: search, the menu for the PC, accessibility, about this PC,
/// programs in the background, the next language, everything but this window, layouts, and the pinned programs.
const MORE: [VIRTUAL_KEY; 20] = [VK_S, VK_Q, VK_H, VK_G, VK_X, VK_U, VK_PAUSE, VK_B, VK_SPACE, VK_HOME, VK_Z, VK_1, VK_2, VK_3, VK_4, VK_5, VK_6, VK_7, VK_8, VK_9];
/// Those of them that Explorer answers well while it is there.
const EXPLORERS: [VIRTUAL_KEY; 6] = [VK_H, VK_G, VK_B, VK_SPACE, VK_HOME, VK_Z];

/// Marks the key we send ourselves.
const OURS: usize = 0x6B73;
/// An unassigned key. Sent before the Windows key is released, it tells Windows the
/// key was part of a combination, so the original Start menu stays shut.
const MASK: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// Windows drops a listener without a word after it was slow a few times, as in a game that takes
/// the whole PC. Listening afresh every so many milliseconds brings the shortcuts back.
const REFRESH: u32 = 30_000;

static TARGET: AtomicIsize = AtomicIsize::new(0);
/// The window switcher, or 0 while Alt+Tab is left to Windows.
static SWITCHER: AtomicIsize = AtomicIsize::new(0);
static SWITCHING: AtomicBool = AtomicBool::new(false);
/// Whether Win+Tab is ours, and whether all windows are spread out right now.
static OVERVIEWS: AtomicBool = AtomicBool::new(false);
static LOOKING: AtomicBool = AtomicBool::new(false);
static SNIPS: AtomicBool = AtomicBool::new(false);
/// Whether the keys that Explorer answers are ours as well.
static ALONE: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Snip {
    Picture,
    Film,
    Text,
    /// Everything on all screens, straight into the folder.
    Whole,
    /// Of the window in front, without asking which part.
    FrontPicture,
    FrontFilm,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    Next,
    Back,
    Up,
    Down,
    Go,
    Cancel,
    Close,
    Left,
    Right,
}

impl Turn {
    pub const ALL: [Turn; 9] = [Turn::Next, Turn::Back, Turn::Up, Turn::Down, Turn::Go, Turn::Cancel, Turn::Close, Turn::Left, Turn::Right];

    /// What a key pressed together with Alt asks of the switcher, or None if it is not for it.
    fn from_key(key: u16, open: bool, shift: bool) -> Option<Self> {
        Some(match VIRTUAL_KEY(key) {
            VK_TAB if shift => Turn::Back,
            VK_TAB => Turn::Next,
            _ if !open => return None,
            VK_RIGHT => Turn::Right,
            VK_LEFT => Turn::Left,
            VK_UP => Turn::Up,
            VK_DOWN => Turn::Down,
            VK_RETURN | VK_SPACE => Turn::Go,
            VK_ESCAPE => Turn::Cancel,
            VK_DELETE => Turn::Close,
            _ => return None,
        })
    }
}

#[derive(Debug, PartialEq)]
enum Meaning {
    Nothing,
    Tap,
    Files,
    Settings,
    Overview,
    Notices,
    Screens,
    Film,
    Snip(Snip),
    Desktop,
    Move(Way),
    Space(Step),
    Emoji,
    Clips,
    With(VIRTUAL_KEY),
}

impl Meaning {
    /// Ctrl turns what is about windows into something about desktops.
    fn with_control(self, shift: bool) -> Self {
        Meaning::Space(match (self, shift) {
            (Meaning::Desktop, false) => Step::New,
            (Meaning::Move(Way::Left), false) => Step::Left,
            (Meaning::Move(Way::Right), false) => Step::Right,
            (Meaning::Move(Way::Left), true) => Step::TakeLeft,
            (Meaning::Move(Way::Right), true) => Step::TakeRight,
            (other, _) => return other,
        })
    }
}

#[derive(Default)]
struct Watcher {
    held: bool,
    alone: bool,
    last: u16,
}

impl Watcher {
    fn key(&mut self, key: u16, down: bool) -> Meaning {
        let windows_key = key == VK_LWIN.0 || key == VK_RWIN.0;
        let repeat = std::mem::replace(&mut self.last, if down { key } else { 0 }) == key;
        match (windows_key, down) {
            (true, true) => {
                if !repeat {
                    (self.held, self.alone) = (true, true);
                }
            }
            (true, false) => {
                self.held = false;
                if std::mem::take(&mut self.alone) {
                    return Meaning::Tap;
                }
            }
            (false, true) => {
                self.alone = false;
                match VIRTUAL_KEY(key) {
                    VK_E if self.held => return Meaning::Files,
                    VK_I if self.held => return Meaning::Settings,
                    VK_N | VK_A if self.held && !repeat => return Meaning::Notices,
                    VK_P if self.held && !repeat => return Meaning::Screens,
                    VK_TAB if self.held && !repeat => return Meaning::Overview,
                    VK_S if self.held && !repeat => return Meaning::Snip(Snip::Picture),
                    VK_R if self.held && !repeat => return Meaning::Film,
                    VK_T if self.held && !repeat => return Meaning::Snip(Snip::Text),
                    VK_D | VK_M if self.held && !repeat => return Meaning::Desktop,
                    VK_OEM_PERIOD | VK_OEM_1 if self.held && !repeat => return Meaning::Emoji,
                    VK_V if self.held && !repeat => return Meaning::Clips,
                    VK_F4 if self.held && !repeat => return Meaning::Space(Step::Close),
                    VK_LEFT if self.held => return Meaning::Move(Way::Left),
                    VK_RIGHT if self.held => return Meaning::Move(Way::Right),
                    VK_UP if self.held => return Meaning::Move(Way::Up),
                    VK_DOWN if self.held => return Meaning::Move(Way::Down),
                    key if self.held && !repeat && MORE.contains(&key) => return Meaning::With(key),
                    _ => {}
                }
            }
            (false, false) => {}
        }
        Meaning::Nothing
    }
}

thread_local! {
    static WATCHER: RefCell<Watcher> = RefCell::default();
}

/// Starts listening on a thread of its own, so drawing can never delay a key press.
pub fn listen(target: HWND, switcher: Option<HWND>, overview: bool) {
    OVERVIEWS.store(overview, Relaxed);
    ALONE.store(crate::host::is_on(), Relaxed);
    SNIPS.store(kit::sibling(crate::apps::SNIPPING).is_some(), Relaxed);
    TARGET.store(target.0 as isize, Relaxed);
    SWITCHER.store(switcher.map_or(0, |window| window.0 as isize), Relaxed);
    let thread = std::thread::Builder::new().stack_size(64 * 1024);
    let _ = thread.spawn(|| unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let module = GetModuleHandleW(None).unwrap_or_default();
        let hook = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module.into()), 0);
        let mut current = hook();
        SetTimer(None, 0, REFRESH, None);
        let spare = if ALONE.load(Relaxed) { spare_keys() } else { Vec::new() };
        for (id, key) in spare.iter().enumerate() {
            let _ = RegisterHotKey(None, id as i32, MOD_WIN | MOD_NOREPEAT | key.with, key.code.0 as u32);
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            if message.message == WM_HOTKEY {
                if let Some(key) = spare.get(message.wParam.0) {
                    let _ = PostMessageW(Some(target_window()), key.message, WPARAM(key.what), LPARAM(key.more));
                }
            }
            if message.message == WM_TIMER {
                // No key can arrive in between: Windows delivers them through this very loop.
                if let Ok(old) = std::mem::replace(&mut current, hook()) {
                    let _ = UnhookWindowsHookEx(old);
                }
            }
        }
    });
}

struct Spare {
    with: HOT_KEY_MODIFIERS,
    code: VIRTUAL_KEY,
    message: u32,
    what: usize,
    more: isize,
}

/// While a window of an administrator is in front, Windows keeps all keys from a listener, but not those that are
/// registered. These only arrive if the listener has not seen them.
fn spare_keys() -> Vec<Spare> {
    const NONE: HOT_KEY_MODIFIERS = HOT_KEY_MODIFIERS(0);
    let key = |with, code, message, what| Spare { with, code, message, what, more: 0 };
    let mut keys = vec![
        key(NONE, VK_E, FILES, 0),
        key(NONE, VK_I, SETTINGS, 0),
        key(NONE, VK_R, COMMAND, 0),
        key(NONE, VK_D, DESKTOP, 0),
        key(NONE, VK_M, DESKTOP, 0),
        key(NONE, VK_V, INSERT, 1),
        key(NONE, VK_OEM_PERIOD, INSERT, 0),
        key(MOD_CONTROL, VK_D, SPACE, Step::New as usize),
        key(MOD_CONTROL, VK_F4, SPACE, Step::Close as usize),
        key(MOD_CONTROL, VK_Q, WITH, HELP),
    ];
    if OVERVIEWS.load(Relaxed) {
        keys.push(key(NONE, VK_TAB, OVERVIEW, 0));
    }
    if crate::notices::are_ours() {
        keys.extend([key(NONE, VK_N, NOTICES, 0), key(NONE, VK_A, NOTICES, 0), key(NONE, VK_P, SCREENS, 0)]);
    }
    if SNIPS.load(Relaxed) {
        keys.extend([(VK_S, Snip::Picture), (VK_R, Snip::Film), (VK_T, Snip::Text)].map(|(code, what)| key(MOD_SHIFT, code, SNIP, what as usize)));
    }
    if SNIPS.load(Relaxed) {
        keys.extend([(VK_SNAPSHOT, Snip::FrontPicture), (VK_R, Snip::FrontFilm)].map(|(code, what)| key(MOD_ALT, code, SNIP, what as usize)));
    }
    keys.extend(MORE.map(|code| key(NONE, code, WITH, code.0 as usize)));
    for (code, way, step, take) in [(VK_LEFT, Way::Left, Step::Left, Step::TakeLeft), (VK_RIGHT, Way::Right, Step::Right, Step::TakeRight)] {
        keys.extend([key(MOD_CONTROL, code, SPACE, step as usize), key(MOD_CONTROL | MOD_SHIFT, code, SPACE, take as usize)]);
        keys.extend([key(NONE, code, MOVE, way as usize), Spare { more: 1, ..key(MOD_SHIFT, code, MOVE, way as usize) }]);
    }
    keys.extend([key(NONE, VK_UP, MOVE, Way::Up as usize), key(NONE, VK_DOWN, MOVE, Way::Down as usize)]);
    keys
}

fn target_window() -> HWND {
    HWND(TARGET.load(Relaxed) as *mut _)
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let info = &*(l.0 as *const KBDLLHOOKSTRUCT);
    if code == HC_ACTION as i32 && info.dwExtraInfo != OURS {
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let meaning = WATCHER.with_borrow_mut(|watcher| watcher.key(info.vkCode as u16, down));
        let meaning = match meaning {
            Meaning::Film if held(VK_SHIFT) => Meaning::Snip(Snip::Film),
            Meaning::Snip(Snip::Picture) if !held(VK_SHIFT) => Meaning::With(VK_S),
            other if held(VK_CONTROL) => other.with_control(held(VK_SHIFT)),
            other => other,
        };
        if down && info.vkCode == VK_ESCAPE.0 as u32 && held(VK_CONTROL) && held(VK_SHIFT) && !held(VK_MENU) {
            post(TASKS);
            return LRESULT(1);
        }
        if down && info.vkCode == VK_ESCAPE.0 as u32 && held(VK_CONTROL) && ![VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(|key| held(key)) {
            post(TAPPED);
            return LRESULT(1);
        }
        if down && [VK_VOLUME_UP, VK_VOLUME_DOWN, VK_VOLUME_MUTE].contains(&VIRTUAL_KEY(info.vkCode as u16)) {
            crate::level::show();
        }
        if info.vkCode == VK_SNAPSHOT.0 as u32 && prints_to_us() {
            if down {
                press_mask();
                send(&TARGET, SNIP, Snip::Picture as usize);
            }
            return LRESULT(1);
        }
        if info.vkCode == VK_SNAPSHOT.0 as u32 && takes_the_front() {
            if down {
                press_mask();
                send(&TARGET, SNIP, Snip::FrontPicture as usize);
            }
            return LRESULT(1);
        }
        if info.vkCode == VK_SNAPSHOT.0 as u32 && takes_everything() {
            if down {
                press_mask();
                send(&TARGET, SNIP, Snip::Whole as usize);
            }
            return LRESULT(1);
        }
        if SWITCHER.load(Relaxed) != 0 && switches(info, down) {
            return LRESULT(1);
        }
        let windows_key = [VK_LWIN, VK_RWIN].contains(&VIRTUAL_KEY(info.vkCode as u16));
        if let (Meaning::Space(step), true) = (&meaning, ALONE.load(Relaxed) && held(VK_CONTROL) && !held(VK_MENU) && (held(VK_LWIN) || held(VK_RWIN))) {
            press_mask();
            send(&TARGET, SPACE, *step as usize);
            return LRESULT(1);
        }
        if LOOKING.load(Relaxed) && !windows_key && meaning != Meaning::Overview {
            if let Some(turn) = Turn::from_key(info.vkCode as u16, true, held(VK_SHIFT)) {
                if down {
                    send(&TARGET, OVERVIEW, turn as usize + 1);
                }
                return LRESULT(1);
            }
        }
        match meaning {
            Meaning::Tap => {
                press_mask();
                post(if LOOKING.load(Relaxed) { OVERVIEW } else { TAPPED });
            }
            Meaning::Overview if OVERVIEWS.load(Relaxed) && !held(VK_CONTROL) && (held(VK_LWIN) || held(VK_RWIN)) => {
                press_mask();
                post(OVERVIEW);
                return LRESULT(1);
            }
            // Locking the PC swallows the release, so ask Windows whether Win is really held.
            Meaning::Files | Meaning::Settings if held(VK_LWIN) || held(VK_RWIN) => {
                press_mask();
                post(if meaning == Meaning::Files { FILES } else { SETTINGS });
                return LRESULT(1);
            }
            Meaning::Notices | Meaning::Screens if crate::notices::are_ours() && !held(VK_SHIFT) && !held(VK_CONTROL) && (held(VK_LWIN) || held(VK_RWIN)) => {
                press_mask();
                post(if meaning == Meaning::Notices { NOTICES } else { SCREENS });
                return LRESULT(1);
            }
            Meaning::Film if takes_the_front() => {
                press_mask();
                send(&TARGET, SNIP, Snip::FrontFilm as usize);
                return LRESULT(1);
            }
            // With Shift it films, without it there is a line for a command.
            Meaning::Film if !held(VK_SHIFT) && !held(VK_CONTROL) && !held(VK_MENU) && (held(VK_LWIN) || held(VK_RWIN)) => {
                press_mask();
                post(COMMAND);
                return LRESULT(1);
            }
            Meaning::Snip(what) if SNIPS.load(Relaxed) && held(VK_SHIFT) && !held(VK_CONTROL) && !held(VK_MENU) && (held(VK_LWIN) || held(VK_RWIN)) => {
                press_mask();
                send(&TARGET, SNIP, what as usize);
                return LRESULT(1);
            }
            Meaning::Desktop if ALONE.load(Relaxed) && !held(VK_CONTROL) && !held(VK_MENU) && (held(VK_LWIN) || held(VK_RWIN)) => {
                press_mask();
                post(DESKTOP);
                return LRESULT(1);
            }
            Meaning::Emoji | Meaning::Clips if ALONE.load(Relaxed) && ![VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().any(|key| held(key)) && (held(VK_LWIN) || held(VK_RWIN)) => {
                press_mask();
                send(&TARGET, INSERT, (meaning == Meaning::Clips) as usize);
                return LRESULT(1);
            }
            Meaning::With(key) if (ALONE.load(Relaxed) || !EXPLORERS.contains(&key)) && ![VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().any(|key| held(key)) && (held(VK_LWIN) || held(VK_RWIN)) => {
                press_mask();
                send(&TARGET, WITH, key.0 as usize);
                return LRESULT(1);
            }
            Meaning::With(VK_Q) if ALONE.load(Relaxed) && held(VK_CONTROL) && !held(VK_MENU) && !held(VK_SHIFT) && (held(VK_LWIN) || held(VK_RWIN)) => {
                press_mask();
                send(&TARGET, WITH, HELP);
                return LRESULT(1);
            }
            Meaning::Move(way) if ALONE.load(Relaxed) && !held(VK_CONTROL) && !held(VK_MENU) && (held(VK_LWIN) || held(VK_RWIN)) => {
                press_mask();
                let _ = PostMessageW(Some(target_window()), MOVE, WPARAM(way as usize), LPARAM(held(VK_SHIFT) as isize));
                return LRESULT(1);
            }
            _ => {}
        }
    }
    CallNextHookEx(None, code, w, l)
}

/// Print Screen alone is ours, unless the user has set it to copy everything as it did in the old days. With
/// Alt or Windows, Windows itself takes a window or saves the whole screen.
unsafe fn prints_to_us() -> bool {
    SNIPS.load(Relaxed)
        && ![VK_MENU, VK_CONTROL, VK_LWIN, VK_RWIN].into_iter().any(|key| held(key))
        && kit::registry::number(kit::registry::USER, r"Control Panel\Keyboard", "PrintScreenKeyForSnippingEnabled") != Some(0)
}

/// Win+Print Screen, which Explorer would answer.
unsafe fn takes_everything() -> bool {
    ALONE.load(Relaxed) && SNIPS.load(Relaxed) && (held(VK_LWIN) || held(VK_RWIN)) && ![VK_MENU, VK_CONTROL, VK_SHIFT].into_iter().any(|key| held(key))
}

/// Win+Alt+Print Screen and Win+Alt+R, which the Game Bar would answer.
unsafe fn takes_the_front() -> bool {
    ALONE.load(Relaxed) && SNIPS.load(Relaxed) && (held(VK_LWIN) || held(VK_RWIN)) && held(VK_MENU) && !held(VK_CONTROL) && !held(VK_SHIFT)
}

/// Handles Alt+Tab. Returns true for keys that no other program should see.
unsafe fn switches(info: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    let key = info.vkCode as u16;
    let open = SWITCHING.load(Relaxed);
    let is_alt = [VK_MENU, VK_LMENU, VK_RMENU].contains(&VIRTUAL_KEY(key));
    let with_alt = info.flags.contains(LLKHF_ALTDOWN);
    if open && if is_alt { !down } else { !with_alt } {
        SWITCHING.store(false, Relaxed);
        send(&SWITCHER, SWITCH, Turn::Go as usize);
        return false;
    }
    if is_alt || !with_alt {
        return false;
    }
    let Some(turn) = Turn::from_key(key, open, held(VK_SHIFT)) else { return false };
    if !down {
        return open;
    }
    if !open {
        // Without another key in between, letting go of Alt would open the menu of the window in front.
        press_mask();
    }
    SWITCHING.store(!matches!(turn, Turn::Go | Turn::Cancel), Relaxed);
    send(&SWITCHER, SWITCH, turn as usize);
    true
}

/// Gives the keys back once the switcher has closed for a reason of its own.
pub fn stop_switching() {
    SWITCHING.store(false, Relaxed);
}

/// Says whether the overview is open and wants the arrows and the like.
pub fn look(on: bool) {
    LOOKING.store(on, Relaxed);
}

/// Whether the bar began without Explorer.
pub fn is_alone() -> bool {
    ALONE.load(Relaxed)
}

pub fn alt_is_held() -> bool {
    unsafe { held(VK_MENU) }
}

/// Whether one of these is down, or was since this was last asked.
pub fn was_pressed(keys: &[VIRTUAL_KEY]) -> bool {
    keys.iter().fold(false, |pressed, key| pressed | (unsafe { GetAsyncKeyState(key.0 as i32) } != 0))
}

unsafe fn held(key: VIRTUAL_KEY) -> bool {
    GetAsyncKeyState(key.0 as i32) < 0
}

unsafe fn press_mask() {
    if cfg!(test) {
        return;
    }
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: MASK, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } },
    };
    SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32);
}

unsafe fn post(message: u32) {
    send(&TARGET, message, 0);
}

unsafe fn send(to: &AtomicIsize, message: u32, what: usize) {
    let _ = PostMessageW(Some(HWND(to.load(Relaxed) as *mut _)), message, WPARAM(what), LPARAM(0));
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: u16 = VK_LWIN.0;

    fn press(keys: &[(u16, bool)]) -> Vec<Meaning> {
        let mut watcher = Watcher::default();
        keys.iter().map(|(key, down)| watcher.key(*key, *down)).filter(|m| *m != Meaning::Nothing).collect()
    }

    #[test]
    fn no_key_is_registered_twice() {
        [&OVERVIEWS, &SNIPS].into_iter().for_each(|on| on.store(true, Relaxed));
        let keys: Vec<(u32, u16)> = spare_keys().iter().map(|key| (key.with.0, key.code.0)).collect();
        assert!(keys.len() > 35 && keys.iter().enumerate().all(|(i, key)| !keys[..i].contains(key)), "{keys:?}");
    }

    #[test]
    fn ctrl_is_about_desktops() {
        assert_eq!(Meaning::Desktop.with_control(false), Meaning::Space(Step::New));
        assert_eq!(Meaning::Move(Way::Left).with_control(true), Meaning::Space(Step::TakeLeft));
        assert_eq!(Meaning::Move(Way::Up).with_control(false), Meaning::Move(Way::Up));
        assert_eq!(Meaning::Files.with_control(false), Meaning::Files);
    }

    #[test]
    fn a_lone_tap_opens_the_menu_even_when_held() {
        assert_eq!(press(&[(WIN, true), (WIN, false)]), [Meaning::Tap]);
        assert_eq!(press(&[(WIN, true), (WIN, true), (WIN, true), (WIN, false)]), [Meaning::Tap]);
    }

    #[test]
    fn every_tap_counts_without_another_key_in_between() {
        let tap = [(WIN, true), (WIN, false)];
        assert_eq!(press(&[tap, tap, tap].concat()), [Meaning::Tap, Meaning::Tap, Meaning::Tap]);
    }

    #[test]
    fn shortcuts_do_not_open_it() {
        let d = VK_D.0;
        assert_eq!(press(&[(WIN, true), (d, true), (d, false), (WIN, false)]), [Meaning::Desktop]);
        assert_eq!(press(&[(WIN, true), (VK_K.0, true), (VK_K.0, false), (WIN, false)]), []);
        let left = VK_LEFT.0;
        assert_eq!(press(&[(WIN, true), (left, true), (left, false), (left, true), (WIN, false)]), [Meaning::Move(Way::Left), Meaning::Move(Way::Left)]);
        assert_eq!(press(&[(left, true), (left, false)]), []);
        assert_eq!(press(&[(WIN, true), (VK_E.0, true), (VK_E.0, false), (WIN, false)]), [Meaning::Files]);
        assert_eq!(press(&[(WIN, true), (VK_I.0, true), (VK_I.0, false), (WIN, false)]), [Meaning::Settings]);
        assert_eq!(press(&[(WIN, true), (VK_N.0, true), (VK_N.0, true), (VK_N.0, false), (WIN, false)]), [Meaning::Notices]);
        assert_eq!(press(&[(WIN, true), (VK_SHIFT.0, true), (VK_S.0, true), (VK_S.0, true), (VK_S.0, false), (WIN, false)]), [Meaning::Snip(Snip::Picture)]);
        assert_eq!(press(&[(VK_SHIFT.0, true), (VK_S.0, true), (VK_S.0, false)]), []);
        assert_eq!(press(&[(VK_I.0, true), (VK_I.0, false)]), []);
        assert_eq!(press(&[(d, true), (d, false)]), []);
        assert_eq!(press(&[(WIN, true), (VK_3.0, true), (VK_3.0, true), (VK_3.0, false), (WIN, false)]), [Meaning::With(VK_3)]);
        assert_eq!(press(&[(VK_X.0, true), (VK_X.0, false)]), []);
        let tab = VK_TAB.0;
        assert_eq!(press(&[(WIN, true), (tab, true), (tab, true), (tab, true), (tab, false), (WIN, false)]), [Meaning::Overview]);
        assert_eq!(press(&[(tab, true), (tab, false)]), []);
    }

    #[test]
    fn alt_tab_takes_its_own_keys_and_no_others() {
        let turn = |key: VIRTUAL_KEY, open, shift| Turn::from_key(key.0, open, shift);
        assert_eq!(turn(VK_TAB, false, false), Some(Turn::Next));
        assert_eq!(turn(VK_TAB, false, true), Some(Turn::Back));
        for key in [VK_F4, VK_SPACE, VK_ESCAPE, VK_LEFT, VK_DELETE, VK_RETURN] {
            assert_eq!(turn(key, false, false), None, "{key:?} belongs to other programs until the switcher opens");
        }
        assert_eq!(turn(VK_ESCAPE, true, false), Some(Turn::Cancel));
        assert_eq!(turn(VK_F4, true, false), None);
        assert!(Turn::ALL.iter().enumerate().all(|(i, turn)| *turn as usize == i));
    }

    /// Plays keys to the hook itself; true means the key was kept from other programs.
    #[test]
    fn letting_go_of_alt_always_gives_the_keys_back() {
        SWITCHER.store(1, Relaxed);
        let play = |key: VIRTUAL_KEY, down: bool, alt: bool| {
            let flags = if alt { LLKHF_ALTDOWN } else { KBDLLHOOKSTRUCT_FLAGS(0) };
            let info = KBDLLHOOKSTRUCT { vkCode: key.0 as u32, flags, ..Default::default() };
            unsafe { switches(&info, down) }
        };
        assert!(!play(VK_TAB, true, false), "a plain Tab is for typing");
        assert!(!play(VK_LMENU, true, true));
        assert!(play(VK_TAB, true, true) && play(VK_TAB, false, true) && play(VK_RIGHT, true, true));
        assert!(!play(VK_LMENU, false, false), "other programs must see Alt go up");
        assert!(!play(VK_RIGHT, true, false) && !play(VK_RIGHT, true, true));

        assert!(play(VK_TAB, true, true) && play(VK_ESCAPE, true, true));
        assert!(!play(VK_LEFT, true, true), "Escape ends it even with Alt held");

        assert!(play(VK_TAB, true, true));
        assert!(!play(VK_A, true, false), "a missed Alt must not keep keys");
        assert!(!SWITCHING.load(Relaxed));
        SWITCHER.store(0, Relaxed);
    }

    #[test]
    fn works_again_after_locking_the_pc() {
        let l = VK_L.0;
        assert_eq!(press(&[(WIN, true), (l, true), (WIN, true), (WIN, false)]), [Meaning::Tap]);
    }
}
