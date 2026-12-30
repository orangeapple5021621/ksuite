//! Programs hand the icons they want next to the clock to the taskbar. This is the taskbar's half of that.

use super::slate::{Icon, Line, Note, Slate};
use crate::notices::now;
use kit::icon;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// What every message about an icon begins with.
const SIGN: u32 = 0x3475_3423;
/// Where the parts are. Handles are 32 bits wide here, whatever the program is.
const WINDOW: usize = 12;
const ID: usize = 16;
const FLAGS: usize = 20;
const MESSAGE: usize = 24;
const PICTURE: usize = 28;
const TIP: (usize, usize) = (32, 128);
const STATE: usize = 288;
const STATE_MASK: usize = 292;
const TEXT: (usize, usize) = (296, 256);
const VERSION: usize = 808;
const TITLE: (usize, usize) = (812, 64);
const NOTE_FLAGS: usize = 940;
const GUID: usize = 944;
const MOST_NOTES: usize = 20;

#[derive(Default)]
pub struct Icons {
    pub slate: Slate,
    noted: u32,
}

/// A message from a program, as it arrives.
struct Told<'a>(&'a [u8]);

impl Told<'_> {
    /// What a shorter message from an old program leaves out counts as zero.
    fn number(&self, at: usize) -> u32 {
        self.0.get(at..at + 4).map_or(0, |part| u32::from_le_bytes(part.try_into().unwrap()))
    }

    fn text(&self, (at, most): (usize, usize)) -> String {
        let letters = self.0.get(at..).unwrap_or_default().chunks_exact(2).take(most);
        let letters: Vec<u16> = letters.map(|pair| u16::from_le_bytes([pair[0], pair[1]])).take_while(|letter| *letter != 0).collect();
        String::from_utf16_lossy(&letters).trim().to_string()
    }

    fn guid(&self) -> u128 {
        self.0.get(GUID..GUID + 16).map_or(0, |part| u128::from_le_bytes(part.try_into().unwrap()))
    }

    fn has(&self, flag: NOTIFY_ICON_DATA_FLAGS) -> bool {
        self.number(FLAGS) & flag.0 != 0
    }
}

impl Icons {
    /// Returns whether the program gets a yes for an answer.
    pub fn told(&mut self, bytes: &[u8]) -> bool {
        let told = Told(bytes);
        if told.number(0) != SIGN {
            return false;
        }
        let (window, id) = (told.number(WINDOW) as i32 as isize, told.number(ID));
        let guid = if told.has(NIF_GUID) { told.guid() } else { 0 };
        let is_it = |icon: &Icon| if guid != 0 { icon.guid == guid } else { (icon.line.window, icon.line.id) == (window, id) };
        let known = self.slate.icons.iter().position(is_it);
        match (NOTIFY_ICON_MESSAGE(told.number(4)), known) {
            (NIM_ADD, None) => {
                self.slate.icons.push(Icon { line: Line { window, id, ..Default::default() }, guid, ..Default::default() });
                self.change(self.slate.icons.len() - 1, &told);
            }
            (NIM_MODIFY, Some(i)) => self.change(i, &told),
            (NIM_DELETE, Some(i)) => _ = self.slate.icons.remove(i),
            (NIM_SETVERSION, Some(i)) => self.slate.icons[i].line.version = told.number(VERSION),
            (NIM_SETFOCUS, Some(_)) => {}
            _ => return false,
        }
        true
    }

    fn change(&mut self, i: usize, told: &Told) {
        let icon = &mut self.slate.icons[i];
        // An icon with a GUID may move to another window.
        icon.line.window = told.number(WINDOW) as i32 as isize;
        if told.has(NIF_MESSAGE) {
            icon.line.message = told.number(MESSAGE);
        }
        if told.has(NIF_TIP) {
            icon.tip = told.text(TIP);
        }
        if told.has(NIF_ICON) {
            icon.picture = icon::of_handle(HICON(told.number(PICTURE) as i32 as isize as *mut _));
        }
        if told.has(NIF_STATE) && told.number(STATE_MASK) & NIS_HIDDEN.0 != 0 {
            icon.is_hidden = told.number(STATE) & NIS_HIDDEN.0 != 0;
        }
        let (title, text) = (told.text(TITLE), told.text(TEXT));
        if told.has(NIF_INFO) && !text.is_empty() {
            self.noted += 1;
            let is_silent = told.number(NOTE_FLAGS) & NIIF_NOSOUND.0 != 0;
            let note = Note { number: self.noted, arrived: now(), line: self.slate.icons[i].line, title, text, is_silent };
            self.slate.notes.push(note);
            let too_many = self.slate.notes.len().saturating_sub(MOST_NOTES);
            self.slate.notes.drain(..too_many);
        }
    }

    /// Forgets the icons of programs that ended without taking them back. Returns whether there were any.
    pub fn tidy(&mut self) -> bool {
        let before = self.slate.icons.len();
        self.slate.icons.retain(|icon| unsafe { IsWindow(Some(HWND(icon.line.window as *mut _))) }.as_bool());
        before != self.slate.icons.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(what: NOTIFY_ICON_MESSAGE, id: u32, flags: NOTIFY_ICON_DATA_FLAGS, more: &[(usize, u32)], texts: &[((usize, usize), &str)]) -> Vec<u8> {
        let mut bytes = vec![0u8; 964];
        let numbers = [(0, SIGN), (4, what.0), (8, 956), (WINDOW, 0x1234), (ID, id), (FLAGS, flags.0)];
        for (at, number) in numbers.iter().chain(more) {
            bytes[*at..at + 4].copy_from_slice(&number.to_le_bytes());
        }
        for ((at, _), text) in texts {
            text.encode_utf16().enumerate().for_each(|(i, letter)| bytes[at + i * 2..][..2].copy_from_slice(&letter.to_le_bytes()));
        }
        bytes
    }

    #[test]
    fn icons_come_change_and_go() {
        let mut icons = Icons::default();
        assert!(!icons.told(&told(NIM_MODIFY, 1, NIF_TIP, &[], &[])), "a program has to add it first");
        assert!(icons.told(&told(NIM_ADD, 1, NIF_MESSAGE | NIF_TIP, &[(MESSAGE, 0x401)], &[(TIP, "Chat\nOnline")])));
        assert!(!icons.told(&told(NIM_ADD, 1, NIF_TIP, &[], &[])));
        assert!(icons.told(&told(NIM_SETVERSION, 1, NOTIFY_ICON_DATA_FLAGS(0), &[(VERSION, 4)], &[])));
        assert!(icons.told(&told(NIM_MODIFY, 1, NIF_STATE, &[(STATE, 1), (STATE_MASK, 1)], &[])));
        let icon = &icons.slate.icons[0];
        assert_eq!((icon.line, icon.tip.as_str(), icon.is_hidden), (Line { window: 0x1234, id: 1, message: 0x401, version: 4 }, "Chat\nOnline", true));
        assert!(icons.told(&told(NIM_DELETE, 1, NOTIFY_ICON_DATA_FLAGS(0), &[], &[])) && icons.slate.icons.is_empty());
    }

    #[test]
    fn what_programs_say_is_kept_for_a_while() {
        let mut icons = Icons::default();
        assert!(icons.told(&told(NIM_ADD, 1, NIF_TIP, &[], &[])));
        for i in 0..30 {
            assert!(icons.told(&told(NIM_MODIFY, 1, NIF_INFO, &[(NOTE_FLAGS, 0x10)], &[(TEXT, &format!("Note {i}")), (TITLE, "Backup")])));
        }
        assert!(icons.told(&told(NIM_MODIFY, 1, NIF_INFO, &[], &[])), "an empty one only takes the last one back");
        let last = icons.slate.notes.last().unwrap();
        assert_eq!((icons.slate.notes.len(), last.number, last.title.as_str(), last.text.as_str(), last.is_silent), (MOST_NOTES, 30, "Backup", "Note 29", true));
    }

    #[test]
    fn nonsense_and_short_messages_are_harmless() {
        let mut icons = Icons::default();
        assert!(!icons.told(&[]) && !icons.told(&[1; 50]));
        assert!(icons.told(&told(NIM_ADD, 1, NIF_TIP | NIF_INFO, &[], &[(TIP, "Old")])[..100]));
        assert_eq!(icons.slate.icons[0].tip, "Old");
        assert!(icons.tidy() && icons.slate.icons.is_empty(), "the window was made up");
    }
}
