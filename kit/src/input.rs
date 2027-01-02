//! A one-line text field: caret, selection, clipboard and the usual shortcuts.

use crate::window::key_down;
use crate::{theme, Align, Canvas, Color, Rect, Style, Text};
#[cfg(windows)]
use windows::Win32::{Foundation::{HANDLE, HGLOBAL}, System::DataExchange::*, System::Memory::*};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[cfg(windows)]
const UNICODE_TEXT: u32 = 13;
const DOT: &str = "\u{2022}";

#[derive(Default)]
pub struct Input {
    text: String,
    /// Byte positions; the text between them is selected.
    caret: usize,
    anchor: usize,
}

impl Input {
    /// Starts with the first `selected` bytes of `text` selected.
    pub fn new(text: &str, selected: usize) -> Self {
        Self { text: text.to_string(), caret: selected, anchor: 0 }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// Where the selected part starts and ends, in bytes.
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn insert(&mut self, piece: &str) {
        let (from, to) = self.selection();
        self.text.replace_range(from..to, piece);
        self.caret = from + piece.len();
        self.anchor = self.caret;
    }

    /// The position one character, or with `word` one word, away from the caret.
    fn beside(&self, forward: bool, word: bool) -> usize {
        let stop = |c: char| c == ' ' || c == '\\' || c == '.' || c == '_' || c == '-';
        if forward {
            let rest = &self.text[self.caret..];
            let mut steps = rest.char_indices().skip(1).map(|(i, c)| (i, c));
            let next = if word { steps.find(|(_, c)| stop(*c)) } else { steps.next() };
            self.caret + next.map_or(rest.len(), |(i, _)| i)
        } else {
            let mut steps = self.text[..self.caret].char_indices().rev();
            let last = steps.next().map_or(0, |(i, _)| i);
            if !word {
                return last;
            }
            steps.find(|(_, c)| stop(*c)).map_or(0, |(i, c)| i + c.len_utf8())
        }
    }

    /// Moves the caret. With `extend`, everything on the way is selected.
    pub fn go(&mut self, to: usize, extend: bool) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
    }

    pub fn char(&mut self, c: char) {
        if !c.is_control() {
            self.insert(c.encode_utf8(&mut [0; 4]));
        }
    }

    /// Returns true if the key belonged to the field.
    pub fn key(&mut self, key: u16) -> bool {
        self.press(VIRTUAL_KEY(key), key_down(VK_SHIFT), key_down(VK_CONTROL))
    }

    fn press(&mut self, key: VIRTUAL_KEY, shift: bool, ctrl: bool) -> bool {
        let (from, to) = self.selection();
        match key {
            VK_LEFT if from != to && !shift => self.go(from, false),
            VK_RIGHT if from != to && !shift => self.go(to, false),
            VK_LEFT => self.go(self.beside(false, ctrl), shift),
            VK_RIGHT => self.go(self.beside(true, ctrl), shift),
            VK_HOME => self.go(0, shift),
            VK_END => self.go(self.text.len(), shift),
            VK_BACK | VK_DELETE => {
                if from == to {
                    self.anchor = self.beside(key == VK_DELETE, ctrl);
                }
                self.insert("");
            }
            VK_A if ctrl => (self.anchor, self.caret) = (0, self.text.len()),
            VK_C | VK_X if ctrl => {
                if from != to {
                    copy(&self.text[from..to]);
                    if key == VK_X {
                        self.insert("");
                    }
                }
            }
            VK_V if ctrl => {
                if let Some(text) = paste() {
                    self.insert(text.lines().next().unwrap_or_default());
                }
            }
            _ => return false,
        }
        true
    }

    /// Puts the caret at the character nearest to `x`, given where the text starts.
    pub fn click(&mut self, text: &mut Text, style: Style, left: f32, x: f32) {
        let ends = self.text.char_indices().map(|(i, _)| i).chain([self.text.len()]);
        let gap = |i: usize, t: &mut Text| (left + t.width(&self.text[..i], style) - x).abs();
        let nearest = ends.map(|i| (gap(i, text), i)).min_by(|a, b| a.0.total_cmp(&b.0));
        self.go(nearest.map_or(0, |(_, i)| i), key_down(VK_SHIFT));
    }

    /// The same field with a dot for every character, for passwords.
    pub fn hidden(&self) -> Self {
        let dots = |to: usize| self.text[..to].chars().count() * DOT.len();
        Self { text: DOT.repeat(self.text.chars().count()), caret: dots(self.caret), anchor: dots(self.anchor) }
    }

    /// Draws the field inside `area`, scrolled so the caret stays visible.
    pub fn draw(&self, c: &mut Canvas, text: &mut Text, style: Style, area: Rect, ink: Color) {
        let y = area.centre().1;
        let caret = text.width(&self.text[..self.caret], style);
        let x = area.x - (caret - area.w + 2.0).max(0.0);
        let (from, to) = self.selection();
        c.clipped(area, |c| {
            if from != to {
                let left = x + text.width(&self.text[..from], style);
                let wide = text.width(&self.text[from..to], style);
                c.fill(Rect::new(left, y - 9.0, wide, 18.0), 3.0, theme::tint(0.3));
            }
            text.draw(c, &self.text, style, (x, y - 0.5), Align::Left, ink);
            c.fill(Rect::new(x + caret, y - 9.0, 1.5, 18.0), 0.0, theme::accent());
        });
    }
}

#[cfg(not(windows))]
pub use crate::window::{copy, paste};

#[cfg(windows)]
pub fn copy(text: &str) {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) {
            std::ptr::copy_nonoverlapping(units.as_ptr(), GlobalLock(memory) as *mut u16, units.len());
            let _ = GlobalUnlock(memory);
            let _ = SetClipboardData(UNICODE_TEXT, Some(HANDLE(memory.0)));
        }
        let _ = CloseClipboard();
    }
}

#[cfg(windows)]
pub fn paste() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let text = GetClipboardData(UNICODE_TEXT).ok().map(|data| {
            let memory = HGLOBAL(data.0);
            let units = std::slice::from_raw_parts(GlobalLock(memory) as *const u16, GlobalSize(memory) / 2);
            let text = String::from_utf16_lossy(units.split(|u| *u == 0).next().unwrap_or_default());
            let _ = GlobalUnlock(memory);
            text
        });
        let _ = CloseClipboard();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_the_selected_name_but_not_its_ending() {
        let mut field = Input::new("photo.png", 5);
        "Übung".chars().for_each(|c| field.char(c));
        assert_eq!(field.text(), "Übung.png");
        field.press(VK_HOME, false, false);
        field.press(VK_DELETE, false, false);
        assert_eq!(field.text(), "bung.png");
        field.press(VK_RIGHT, false, true);
        field.press(VK_BACK, false, false);
        assert_eq!(field.text(), "bun.png");
        field.press(VK_END, true, false);
        field.press(VK_BACK, false, false);
        assert_eq!(field.text(), "bun");
        field.press(VK_A, false, true);
        field.press(VK_BACK, false, false);
        assert!(field.is_empty() && field.press(VK_LEFT, false, false));
        let hidden = Input::new("\u{DC}b", 2).hidden();
        assert_eq!((hidden.text(), hidden.caret), ("\u{2022}\u{2022}", DOT.len()));
    }
}
