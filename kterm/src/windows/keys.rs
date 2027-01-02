//! How keys are told to a shell: the way Windows' consoles want to hear it.

use alacritty_terminal::term::TermMode;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const LEFT_ALT: u32 = 2;
const LEFT_CTRL: u32 = 8;
const SHIFT: u32 = 0x10;
const ENHANCED: u32 = 0x100;

/// A key that is pressed and let go again. They want to hear it the same way in every mode.
pub fn told(key: VIRTUAL_KEY, unit: u16, (ctrl, shift, alt): (bool, bool, bool), _: TermMode) -> String {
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
        told(VIRTUAL_KEY(key), *unit, (false, shift, false), TermMode::empty())
    }).collect()
}

/// The right Alt key counts as Ctrl + Alt and writes letters such as @.
pub fn writes_with_alt(unit: u16) -> bool {
    unit >= 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_told_with_everything_about_them() {
        assert_eq!(told(VK_LEFT, 0, (true, false, false), TermMode::empty()), "\x1b[37;75;0;1;264;1_\x1b[37;75;0;0;264;1_");
        assert_eq!(typed('🙂').matches('_').count(), 4);
    }
}
