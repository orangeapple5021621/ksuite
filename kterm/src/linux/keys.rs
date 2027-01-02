//! How keys are told to a shell: as terminals have always done it.

use alacritty_terminal::term::TermMode;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// The letter that belongs to a key with everything that is held right now.
pub fn letter(_: VIRTUAL_KEY) -> u16 {
    kit::window::pressed_letter().map_or(0, |letter| letter as u32 as u16)
}

/// A key that is pressed. `unit` is the letter on it.
pub fn told(key: VIRTUAL_KEY, unit: u16, (ctrl, shift, alt): (bool, bool, bool), mode: TermMode) -> String {
    let held = 1 + shift as u8 + alt as u8 * 2 + ctrl as u8 * 4;
    // Arrows and their like end with a letter, the keys above them with a number.
    let arrow = |end: char| match held {
        1 if mode.contains(TermMode::APP_CURSOR) => format!("\x1bO{end}"),
        1 => format!("\x1b[{end}"),
        _ => format!("\x1b[1;{held}{end}"),
    };
    let numbered = |number: u8| if held == 1 { format!("\x1b[{number}~") } else { format!("\x1b[{number};{held}~") };
    let with_alt = |text: &str| if alt { format!("\x1b{text}") } else { text.to_string() };
    match key {
        VK_UP => arrow('A'),
        VK_DOWN => arrow('B'),
        VK_RIGHT => arrow('C'),
        VK_LEFT => arrow('D'),
        VK_HOME => arrow('H'),
        VK_END => arrow('F'),
        VK_INSERT => numbered(2),
        VK_DELETE => numbered(3),
        VK_PRIOR => numbered(5),
        VK_NEXT => numbered(6),
        VK_RETURN => with_alt("\r"),
        VK_ESCAPE => with_alt("\x1b"),
        VK_TAB if shift => "\x1b[Z".into(),
        VK_TAB => with_alt("\t"),
        VK_BACK => with_alt(if ctrl { "\x08" } else { "\x7f" }),
        VIRTUAL_KEY(0x70..=0x73) => {
            let end = (b'P' + (key.0 - 0x70) as u8) as char;
            if held == 1 { format!("\x1bO{end}") } else { format!("\x1b[1;{held}{end}") }
        }
        VIRTUAL_KEY(0x74..=0x7B) => numbered([15, 17, 18, 19, 20, 21, 23, 24][key.0 as usize - 0x74]),
        _ => {
            // Where the keys have no Latin letters, the one that is meant still comes from the key.
            let own = char::from_u32(unit as u32).filter(|letter| unit != 0 && (letter.is_ascii() || !ctrl));
            let usual = || (0x30..=0x5A).contains(&key.0).then(|| (key.0 as u8).to_ascii_lowercase() as char);
            let Some(letter) = own.or_else(usual) else { return String::new() };
            if !ctrl {
                return with_alt(&letter.to_string());
            }
            control(letter).map(|letter| with_alt(&letter.to_string())).unwrap_or_default()
        }
    }
}

/// What a letter becomes with Ctrl.
fn control(letter: char) -> Option<char> {
    Some(match letter {
        '@'..='_' | 'a'..='z' => (letter as u8 & 0x1F) as char,
        ' ' | '2' => '\0',
        '3' => '\x1b',
        '4' => '\x1c',
        '5' => '\x1d',
        '6' => '\x1e',
        '7' | '/' | '-' => '\x1f',
        '8' | '?' => '\x7f',
        letter if letter.is_control() => letter,
        _ => return None,
    })
}

/// Whether Ctrl and Alt together write a letter. What the right Alt key writes comes without them here.
pub fn writes_with_alt(_: u16) -> bool {
    false
}

/// A typed letter.
pub fn typed(c: char) -> String {
    c.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_told_as_usual() {
        const NONE: (bool, bool, bool) = (false, false, false);
        let plain = TermMode::default();
        assert_eq!((&*told(VK_UP, 0, NONE, plain), &*told(VK_UP, 0, NONE, TermMode::APP_CURSOR), &*told(VK_LEFT, 0, (true, false, false), TermMode::APP_CURSOR)), ("\x1b[A", "\x1bOA", "\x1b[1;5D"));
        assert_eq!((&*told(VK_DELETE, 0, NONE, plain), &*told(VK_F1, 0, NONE, plain), &*told(VK_F5, 0, (false, true, false), plain), &*told(VK_F12, 0, NONE, plain)), ("\x1b[3~", "\x1bOP", "\x1b[15;2~", "\x1b[24~"));
        let ctrl = |key, letter: char| told(key, letter as u16, (true, false, false), plain);
        assert_eq!((&*ctrl(VK_C, 'c'), &*ctrl(VK_C, 'с'), &*ctrl(VK_SPACE, ' '), &*ctrl(VK_OEM_4, '['), &*ctrl(VK_OEM_2, '/')), ("\x03", "\x03", "\0", "\x1b", "\x1f"));
        assert_eq!((&*told(VK_B, 'b' as u16, (false, false, true), plain), &*told(VK_BACK, 8, (false, false, true), plain), &*told(VK_TAB, 9, (false, true, false), plain)), ("\x1bb", "\x1b\x7f", "\x1b[Z"));
        assert_eq!(told(VIRTUAL_KEY(0), 0, NONE, plain), "");
    }
}
