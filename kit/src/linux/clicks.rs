//! Clicks anywhere on the screen, for menus that close when one goes beside them.

use super::window;
use crate::popup::may_have_press;
use crate::view::Button;
use windows::Win32::Foundation::HWND;

pub(crate) struct Watch;

impl Watch {
    pub fn new() -> Self {
        window::watch(Some(|under, button| {
            let under = under.unwrap_or_default();
            may_have_press(under, under, button == Button::Left)
        }));
        Self
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        window::watch(None);
    }
}

/// The window of this program that has the keyboard.
pub(crate) fn front() -> HWND {
    window::front()
}
