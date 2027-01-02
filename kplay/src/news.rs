//! What the part that plays tells the window.

use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// Something about what is playing has changed. Its first number is a `News`, its second one says which file it is about.
pub const NEWS: u32 = WM_APP + 31;

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(usize)]
pub enum News {
    Opened,
    State,
    Size,
    Ended,
    Failed,
    /// It is where it was sent to.
    There,
    /// Somebody says something else now.
    Said,
    /// The film shows something else now. Where the graphics card paints it, nobody has to know.
    Picture,
    /// Asked for with the keys of the keyboard or a headset.
    Next,
    Back,
}

impl News {
    pub fn of(number: usize) -> Option<Self> {
        use News::*;
        [Opened, State, Size, Ended, Failed, There, Said, Picture, Next, Back].into_iter().find(|news| *news as usize == number)
    }
}
