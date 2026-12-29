//! What keys do in the window, and how they are told to a shell.

use crate::look::Values;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    NewTab,
    NewWindow,
    CloseTab,
    NextTab,
    LastTab,
    SplitRight,
    SplitDown,
    GoLeft,
    GoRight,
    GoUp,
    GoDown,
    Wider,
    Narrower,
    Taller,
    Lower,
    Zoom,
    Copy,
    Paste,
    ChooseAll,
    Find,
    Clear,
    Bigger,
    Smaller,
    UsualSize,
    LineUp,
    LineDown,
    PageUp,
    PageDown,
    ToTop,
    ToEnd,
    FullScreen,
    NextLook,
    HideBackground,
    Settings,
}

/// Every action with its name and its usual keys.
pub const ACTIONS: [(Action, &str, &str); 34] = [
    (Action::NewTab, "new tab", "Ctrl+Shift+T"),
    (Action::NewWindow, "new window", "Ctrl+Shift+N"),
    (Action::CloseTab, "close", "Ctrl+Shift+W"),
    (Action::NextTab, "next tab", "Ctrl+Tab"),
    (Action::LastTab, "tab before", "Ctrl+Shift+Tab"),
    (Action::SplitRight, "split to the right", "Ctrl+Shift+D"),
    (Action::SplitDown, "split downwards", "Ctrl+Shift+E"),
    (Action::GoLeft, "pane on the left", "Alt+Left"),
    (Action::GoRight, "pane on the right", "Alt+Right"),
    (Action::GoUp, "pane above", "Alt+Up"),
    (Action::GoDown, "pane below", "Alt+Down"),
    (Action::Wider, "make the pane wider", "Alt+Shift+Right"),
    (Action::Narrower, "make the pane narrower", "Alt+Shift+Left"),
    (Action::Taller, "make the pane taller", "Alt+Shift+Down"),
    (Action::Lower, "make the pane lower", "Alt+Shift+Up"),
    (Action::Zoom, "only this pane", "Ctrl+Shift+Z"),
    (Action::Copy, "copy", "Ctrl+Shift+C"),
    (Action::Paste, "paste", "Ctrl+Shift+V"),
    (Action::ChooseAll, "select everything", "Ctrl+Shift+A"),
    (Action::Find, "find", "Ctrl+Shift+F"),
    (Action::Clear, "clear", "Ctrl+Shift+K"),
    (Action::Bigger, "bigger letters", "Ctrl+Plus"),
    (Action::Smaller, "smaller letters", "Ctrl+Minus"),
    (Action::UsualSize, "usual size", "Ctrl+0"),
    (Action::LineUp, "one line up", "Ctrl+Shift+Up"),
    (Action::LineDown, "one line down", "Ctrl+Shift+Down"),
    (Action::PageUp, "one page up", "Shift+Page up"),
    (Action::PageDown, "one page down", "Shift+Page down"),
    (Action::ToTop, "to the top", "Ctrl+Shift+Home"),
    (Action::ToEnd, "to the end", "Ctrl+Shift+End"),
    (Action::FullScreen, "whole screen", "F11"),
    (Action::NextLook, "next look", "Ctrl+Shift+L"),
    (Action::HideBackground, "hide the background", "Ctrl+Shift+B"),
    (Action::Settings, "settings", "Ctrl+Comma"),
];

/// Nobody has to press anything for it.
pub const NONE: &str = "none";

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Combo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: VIRTUAL_KEY,
}

const NAMES: [(VIRTUAL_KEY, &str); 32] = [
    (VK_LEFT, "Left"),
    (VK_RIGHT, "Right"),
    (VK_UP, "Up"),
    (VK_DOWN, "Down"),
    (VK_HOME, "Home"),
    (VK_END, "End"),
    (VK_PRIOR, "Page up"),
    (VK_NEXT, "Page down"),
    (VK_INSERT, "Insert"),
    (VK_DELETE, "Delete"),
    (VK_TAB, "Tab"),
    (VK_RETURN, "Enter"),
    (VK_SPACE, "Space"),
    (VK_BACK, "Backspace"),
    (VK_ESCAPE, "Escape"),
    (VK_OEM_PLUS, "Plus"),
    (VK_OEM_MINUS, "Minus"),
    (VK_OEM_COMMA, "Comma"),
    (VK_OEM_PERIOD, "Dot"),
    (VK_OEM_1, "Semicolon"),
    (VK_OEM_2, "Slash"),
    (VK_OEM_3, "Backquote"),
    (VK_OEM_4, "Bracket left"),
    (VK_OEM_5, "Backslash"),
    (VK_OEM_6, "Bracket right"),
    (VK_OEM_7, "Quote"),
    (VK_MULTIPLY, "Times"),
    (VK_DIVIDE, "Divide"),
    (VK_ADD, "Num plus"),
    (VK_SUBTRACT, "Num minus"),
    (VK_PAUSE, "Pause"),
    (VK_APPS, "Menu"),
];

impl Combo {
    pub fn parse(text: &str) -> Option<Self> {
        let mut combo = Self { ctrl: false, shift: false, alt: false, key: VIRTUAL_KEY(0) };
        for part in text.split('+').map(str::trim) {
            match part.to_lowercase().as_str() {
                "ctrl" => combo.ctrl = true,
                "shift" => combo.shift = true,
                "alt" => combo.alt = true,
                name => combo.key = key(name)?,
            }
        }
        (combo.key.0 != 0).then_some(combo)
    }

    pub fn name(self) -> Option<String> {
        let key = match self.key.0 {
            letter @ (0x30..=0x39 | 0x41..=0x5A) => (letter as u8 as char).to_string(),
            f @ 0x70..=0x87 => format!("F{}", f - 0x6F),
            pad @ 0x60..=0x69 => format!("Num {}", pad - 0x60),
            _ => NAMES.iter().find(|(key, _)| *key == self.key)?.1.to_string(),
        };
        let parts = [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")];
        Some(parts.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect::<String>() + &key)
    }

    /// Letters without Ctrl or Alt are text and can do nothing else.
    pub fn is_usable(self) -> bool {
        self.ctrl || self.alt || (0x70..=0x87).contains(&self.key.0) || self.shift && NAMES[..10].iter().any(|(key, _)| *key == self.key)
    }

    fn fits(self, pressed: Self) -> bool {
        let same = |key: VIRTUAL_KEY| match key {
            VK_ADD => VK_OEM_PLUS,
            VK_SUBTRACT => VK_OEM_MINUS,
            VK_NUMPAD0 => VK_0,
            other => other,
        };
        (self.ctrl, self.shift, self.alt, same(self.key)) == (pressed.ctrl, pressed.shift, pressed.alt, same(pressed.key))
    }
}

fn key(name: &str) -> Option<VIRTUAL_KEY> {
    if let [letter] = name.as_bytes() {
        if letter.is_ascii_alphanumeric() {
            return Some(VIRTUAL_KEY(letter.to_ascii_uppercase() as u16));
        }
    }
    if let Some(number) = name.strip_prefix('f').and_then(|number| number.parse::<u16>().ok()) {
        return (1..=24).contains(&number).then_some(VIRTUAL_KEY(0x6F + number));
    }
    if let Some(number) = name.strip_prefix("num ").and_then(|number| number.parse::<u16>().ok()) {
        return (0..=9).contains(&number).then_some(VIRTUAL_KEY(0x60 + number));
    }
    NAMES.iter().find(|(_, known)| known.eq_ignore_ascii_case(name)).map(|(key, _)| *key)
}

/// The keys of every action, with the user's changes.
pub struct Keys(Vec<(Action, Combo)>);

impl Keys {
    pub fn new(own: &Values) -> Self {
        let all = ACTIONS.iter().filter_map(|(action, name, usual)| {
            let wanted = own.get(*name).map_or(*usual, String::as_str);
            // What cannot be read is as good as not written.
            let combo = Combo::parse(wanted).or_else(|| Combo::parse(usual).filter(|_| !wanted.eq_ignore_ascii_case(NONE)))?;
            Some((*action, combo))
        });
        Self(all.collect())
    }

    pub fn action(&self, pressed: Combo) -> Option<Action> {
        self.0.iter().find(|(_, combo)| combo.fits(pressed)).map(|(action, _)| *action)
    }

    pub fn of(&self, action: Action) -> String {
        self.0.iter().find(|(known, _)| *known == action).and_then(|(_, combo)| combo.name()).unwrap_or_default()
    }
}

/// Keys that are only held together with others.
pub fn is_held(key: VIRTUAL_KEY) -> bool {
    matches!(key, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN | VK_CAPITAL | VK_NUMLOCK | VK_SCROLL)
}

/// Text that is typed comes as letters afterwards; everything else is told by its key alone.
pub fn is_text(key: VIRTUAL_KEY, ctrl: bool, alt: bool) -> bool {
    let is_letter = matches!(key.0, 0x20 | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE4 | 0xE7) || key == VK_PROCESSKEY;
    is_letter && !ctrl && !alt
}

const LEFT_ALT: u32 = 2;
const LEFT_CTRL: u32 = 8;
const SHIFT: u32 = 0x10;
const ENHANCED: u32 = 0x100;

/// A key that is pressed and let go again, the way Windows' consoles want to hear it.
pub fn told(key: VIRTUAL_KEY, unit: u16, ctrl: bool, shift: bool, alt: bool) -> String {
    let scan = unsafe { MapVirtualKeyW(key.0 as u32, MAPVK_VK_TO_VSC) };
    let is_enhanced = matches!(key, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_INSERT | VK_DELETE | VK_DIVIDE | VK_APPS);
    let held = ctrl as u32 * LEFT_CTRL | shift as u32 * SHIFT | alt as u32 * LEFT_ALT | is_enhanced as u32 * ENHANCED;
    [1, 0].map(|down| format!("\x1b[{};{scan};{unit};{down};{held};1_", key.0)).concat()
}

/// The letter that belongs to a key with everything that is held right now.
pub fn letter(key: VIRTUAL_KEY) -> u16 {
    let (mut state, mut units) = ([0u8; 256], [0u16; 4]);
    // Leaves accents that wait for their letter alone.
    const QUIETLY: u32 = 4;
    unsafe {
        let _ = GetKeyboardState(&mut state);
        let scan = MapVirtualKeyW(key.0 as u32, MAPVK_VK_TO_VSC);
        if ToUnicode(key.0 as u32, scan, Some(&state), &mut units, QUIETLY) == 1 { units[0] } else { 0 }
    }
}

/// A typed letter.
pub fn typed(c: char) -> String {
    let mut units = [0; 2];
    c.encode_utf16(&mut units).iter().map(|unit| {
        let found = unsafe { VkKeyScanW(*unit) };
        let (key, shift) = if found == -1 { (0, false) } else { (found as u16 & 255, found >> 8 & 1 == 1) };
        told(VIRTUAL_KEY(key), *unit, false, shift, false)
    }).collect()
}

/// Text from the clipboard, without anything that could give orders to the terminal.
pub fn pasted(text: &str, wrapped: bool) -> String {
    let plain: String = text.replace("\r\n", "\r").replace('\n', "\r").chars().filter(|c| !c.is_control() || matches!(c, '\r' | '\t')).collect();
    if wrapped { format!("\x1b[200~{plain}\x1b[201~") } else { plain }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combinations_are_read_and_written() {
        for (_, name, usual) in ACTIONS {
            let combo = Combo::parse(usual).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(combo.name().as_deref(), Some(usual));
            assert!(combo.is_usable(), "{name}");
        }
        for (i, (_, _, one)) in ACTIONS.iter().enumerate() {
            assert!(ACTIONS[..i].iter().all(|(_, _, other)| one != other), "{one} twice");
        }
        assert_eq!((Combo::parse("Ctrl+"), Combo::parse("ctrl + shift"), Combo::parse("F25"), Combo::parse("Win+A")), (None, None, None, None));
        assert!(!Combo::parse("A").unwrap().is_usable() && !Combo::parse("Shift+A").unwrap().is_usable() && Combo::parse("Shift+End").unwrap().is_usable());
    }

    #[test]
    fn own_keys_replace_the_usual_ones() {
        let own = Values::from([("find".into(), "Ctrl+F".into()), ("copy".into(), "none".into()), ("clear".into(), "Ctrl+Nonsense".into())]);
        let keys = Keys::new(&own);
        let press = |text: &str| keys.action(Combo::parse(text).unwrap());
        assert_eq!((press("Ctrl+F"), press("Ctrl+Shift+F"), press("Ctrl+Shift+C"), press("Ctrl+Shift+K")), (Some(Action::Find), None, None, Some(Action::Clear)));
        assert_eq!((press("Ctrl+Num plus"), press("Ctrl+Num 0"), press("Ctrl+Shift+Plus")), (Some(Action::Bigger), Some(Action::UsualSize), None));
        assert_eq!((keys.of(Action::Find).as_str(), keys.of(Action::Copy).as_str()), ("Ctrl+F", ""));
    }

    #[test]
    fn text_and_keys_are_told_apart() {
        assert!(is_text(VK_A, false, false) && is_text(VK_SPACE, false, false) && is_text(VK_OEM_2, false, false) && !is_text(VK_A, true, false));
        assert!([VK_RETURN, VK_TAB, VK_ESCAPE, VK_BACK, VK_LEFT, VK_F5].iter().all(|key| !is_text(*key, false, false)));
        assert_eq!(told(VK_LEFT, 0, true, false, false), "\x1b[37;75;0;1;264;1_\x1b[37;75;0;0;264;1_");
        assert_eq!(typed('🙂').matches('_').count(), 4);
        assert_eq!(pasted("a\r\nb\x1b[201~\nc\t", true), "\x1b[200~a\rb[201~\rc\t\x1b[201~");
    }
}
