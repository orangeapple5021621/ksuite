//! Hears of Super and Print on displays with X11, whoever the keyboard belongs to.
//! https://www.x.org/releases/current/doc/inputproto/XI2proto.txt

use std::collections::HashSet;
use x11rb::connection::Connection;
use x11rb::protocol::xinput::{self, ConnectionExt as _, Device, EventMask, XIEventMask};
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::protocol::Event;

const SUPER: [u32; 2] = [0xFFEB, 0xFFEC];
const PRINT: [u32; 1] = [0xFF61];

/// A key that does something when nothing else is held with it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Super,
    Print,
}

/// Calls `tapped` whenever Print is pressed, or Super was pressed and let go of with nothing else in between. Only
/// returns if the display is gone or does not tell.
pub fn follow(tapped: impl Fn(Key)) -> Result<(), Box<dyn std::error::Error>> {
    let (conn, screen) = x11rb::connect(None)?;
    let (setup, root) = (conn.setup(), conn.setup().roots[screen].root);
    let (first, count) = (setup.min_keycode, setup.max_keycode - setup.min_keycode + 1);
    let map = conn.get_keyboard_mapping(first, count)?.reply()?;
    let wide = (map.keysyms_per_keycode as usize).max(1);
    let with = |wanted: &[u32]| map.keysyms.chunks(wide).zip(first as u32..).filter(|(signs, _)| signs.iter().any(|sign| wanted.contains(sign))).map(|(_, code)| code).collect::<Vec<u32>>();
    let (supers, prints) = (with(&SUPER), with(&PRINT));
    conn.xinput_xi_query_version(2, 2)?.reply()?;
    let wanted = XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE | XIEventMask::RAW_BUTTON_PRESS;
    conn.xinput_xi_select_events(root, &[EventMask { deviceid: Device::ALL_MASTER.into(), mask: vec![wanted] }])?.check()?;
    let mut tap = Tap::default();
    loop {
        match conn.wait_for_event()? {
            Event::XinputRawKeyPress(xinput::RawKeyPressEvent { detail, .. }) => {
                if tap.down(detail, supers.contains(&detail)) && prints.contains(&detail) {
                    tapped(Key::Print);
                }
            }
            Event::XinputRawKeyRelease(event) if tap.up(event.detail) => tapped(Key::Super),
            Event::XinputRawButtonPress(_) => tap.alone = None,
            _ => {}
        }
    }
}

#[derive(Default)]
struct Tap {
    held: HashSet<u32>,
    /// The Super key, as long as nothing else has happened since.
    alone: Option<u32>,
}

impl Tap {
    /// Whether it was only just pressed, and nothing else is.
    fn down(&mut self, code: u32, is_super: bool) -> bool {
        // Held keys come again and again.
        let is_first = self.held.insert(code) && self.held.len() == 1;
        if is_first || self.held.len() > 1 {
            self.alone = Some(code).filter(|_| is_super && is_first);
        }
        is_first
    }

    fn up(&mut self, code: u32) -> bool {
        self.held.remove(&code);
        self.alone.take_if(|alone| *alone == code).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_key_by_itself_counts() {
        const KEY: u32 = 133;
        let mut tap = Tap::default();
        tap.down(KEY, true);
        tap.down(KEY, true);
        assert!(tap.up(KEY) && !tap.up(KEY), "once for each tap");
        (tap.down(KEY, true), tap.down(40, false));
        assert!(!tap.up(40) && !tap.up(KEY), "a shortcut");
        (tap.down(37, false), tap.down(KEY, true));
        assert!(!tap.up(KEY) && !tap.up(37), "with Ctrl held");
        tap.down(KEY, true);
        tap.alone = None;
        assert!(!tap.up(KEY), "a click while it was held");
    }
}
