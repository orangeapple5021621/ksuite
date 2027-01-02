//! The paper on which a document is shown and written, and what it tells the window around.

pub use crate::native::page::Page;
use crate::model::Side;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

pub const CHANGED: u32 = WM_APP + 21;
pub const SELECTED: u32 = WM_APP + 22;
/// A key that belongs to the window, not to the text.
pub const KEY: u32 = WM_APP + 23;
pub const WHEEL: u32 = WM_APP + 24;
/// The right button, or the key for menus.
pub const MENU: u32 = WM_APP + 25;
/// A link was clicked: where its words begin and end.
pub const LINK: u32 = WM_APP + 26;
/// How high all of it is has changed.
pub const HEIGHT: u32 = WM_APP + 27;
/// The mouse is over a link: where its words begin and end.
pub const OVER_LINK: u32 = WM_APP + 28;

/// How the chosen letters look and their lines are set. `None` where they differ.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Now {
    pub font: Option<String>,
    /// In points.
    pub size: Option<f32>,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub through: bool,
    pub ink: Option<u32>,
    pub back: Option<u32>,
    pub side: Option<Side>,
    pub is_dotted: bool,
    pub is_numbered: bool,
    pub gap: Option<f32>,
}

/// One thing about letters that is changed.
pub enum Change<'a> {
    Font(&'a str),
    Size(f32),
    Bold(bool),
    Italic(bool),
    Under(bool),
    Through(bool),
    Ink(Option<u32>),
    Back(Option<u32>),
}

/// One thing about lines that is changed.
pub enum Set {
    Side(Side),
    Dots(bool),
    Numbers(bool),
    /// Further in, or out.
    Indent(bool),
    Gap(f32),
}
