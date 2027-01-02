//! What the windows of the suite need from a display system.

use crate::canvas::{Canvas, Rect};
use crate::view::{Button, Pointer};
use rustix::fs::{ftruncate, memfd_create, MemfdFlags};
use std::os::fd::{BorrowedFd, OwnedFd};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;
use super::keys::Held;
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

pub type Id = u32;

/// What happened. Places are in real pixels of the window.
pub enum News {
    Moved(Id, i32, i32),
    Resized(Id, i32, i32),
    State(Id, State),
    Scale(Id, f32),
    Pointer(Id, f32, f32),
    Left(Id),
    Press(Id, Button, f32, f32),
    Release(Id, Button, f32, f32),
    Wheel(Id, f32),
    /// The key, and what is written on it.
    Key(Id, VIRTUAL_KEY, Option<char>),
    Text(Id, char),
    /// What is held down from now on. It may have changed again by the time that a key before it is dealt with.
    Held(Held),
    Focus(Id, bool),
    /// The display is ready for the next picture of this window.
    Ready(Id),
    /// Its picture got lost.
    Paint(Id),
    Close(Id),
    /// The display has closed a menu by itself.
    Dismissed,
    Drag(Id, Drag),
    Screens,
}

pub type Paths = Rc<Vec<PathBuf>>;

/// What letting go of files does to them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Fall {
    Nothing,
    Copy,
    Move,
    Link,
}

/// Files that are dragged over a window.
pub enum Drag {
    Over { x: f32, y: f32, paths: Paths },
    /// They went on to somewhere else.
    Gone,
    /// They were let go, and everybody else counts on this to happen to them.
    Fell { x: f32, y: f32, paths: Paths, how: Fall },
}

/// Files that are dragged out of one.
pub struct Load {
    pub paths: Paths,
    pub what: Copied,
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct State {
    pub maximised: bool,
    pub minimised: bool,
    pub full: bool,
    /// Side by side with others, as the display has put it.
    pub tiled: bool,
}

impl State {
    /// The window reaches the edges of its place, where round corners would leave holes.
    pub fn fills(&self) -> bool {
        self.maximised || self.full || self.tiled
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Make {
    /// Has a place in the list of windows, and a title bar that its view draws.
    Framed,
    /// A question of a fixed size.
    Small,
    /// Lies over the other windows, at a place on the screen.
    Overlay,
    /// The same, without taking the keyboard.
    Card,
    /// Hangs on the window that it was opened in, and takes everything that is typed or clicked.
    Menu,
}

pub struct Plan<'a> {
    pub make: Make,
    pub title: &'a str,
    /// In real pixels.
    pub place: (i32, i32, i32, i32),
    pub least: (i32, i32),
    pub scale: f32,
    pub owner: Option<Id>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Monitor {
    pub area: Rect,
    /// Without bars.
    pub work: Rect,
    pub scale: f32,
    /// Pictures in a second.
    pub rate: f32,
}

/// What an overlay is there for, if it is not one of the usual.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Duty {
    /// A strip along the top of its screen, which other windows leave free.
    Strip,
    /// Behind all windows, over its whole screen.
    Ground,
    /// Only to be looked at. Clicks go to what lies under it.
    Ghost,
}

/// Where clicks are for a window that they did not hit.
pub const FAR: f32 = -100_000.0;

/// The sides of a window that are pulled: -1 for left or top, 1 for right or bottom.
pub type Edge = (i8, i8);

pub trait Screen {
    fn fd(&self) -> BorrowedFd<'_>;
    /// Whether what lies behind a window shows through it.
    fn blends(&self) -> bool;
    /// Sends what is waiting and returns what has come in, without waiting.
    fn take(&mut self) -> Vec<News>;
    /// Sends what is waiting, and says when it wants to be asked again even if nothing comes in.
    fn settle(&mut self) -> Option<Instant>;
    fn monitors(&mut self) -> Vec<Monitor>;
    /// Where the mouse is on the screen, as far as the display tells.
    fn pointer(&mut self) -> (i32, i32);
    /// The area of the screen that the display calls like this.
    fn named(&self, name: &str) -> Option<Rect>;
    /// What it calls the screen at this area.
    fn name_of(&self, _: Rect) -> Option<String> {
        None
    }
    fn create(&mut self, id: Id, plan: &Plan);
    /// Whether windows can be strips that others leave free.
    fn can_claim(&self) -> bool;
    /// For a window that is at its place already, but has not been shown yet.
    fn assign(&mut self, id: Id, duty: Duty);
    /// Says how wide the clear edge around a menu is.
    fn air(&mut self, _: Id, _: i32) {}
    /// Whether this window hears of clicks elsewhere as well, as if they were far outside of it.
    fn surround(&mut self, id: Id, on: bool);
    fn close(&mut self, id: Id);
    fn show(&mut self, id: Id);
    fn hide(&mut self, id: Id);
    fn place(&mut self, id: Id, x: i32, y: i32, w: i32, h: i32);
    fn title(&mut self, id: Id, title: &str);
    fn focus(&mut self, id: Id);
    /// Takes the desktop's word that the next `focus` is what the user wants.
    fn allow(&mut self, pass: &str);
    fn stay_on_top(&mut self, id: Id, on: bool);
    fn can_stay_on_top(&self) -> bool;
    /// Asks for what shows through a window to be blurred. Not every display can do that.
    fn glass(&mut self, id: Id, is_frosted: bool);
    fn set_state(&mut self, id: Id, state: State);
    /// Lets the user move the window, until the button is let go.
    fn drag(&mut self, id: Id);
    fn pull(&mut self, id: Id, edge: Edge);
    /// Shows a picture. True if the display says with `Ready` when it wants the next one.
    fn present(&mut self, id: Id, canvas: &Canvas) -> bool;
    fn point_with(&mut self, id: Id, pointer: Pointer, edge: Edge);
    /// Menus are about to open, and hear of every click until they are gone.
    fn menus(&mut self, on: bool);
    fn copy(&mut self, what: Copied);
    /// Whether others have to ask this program for what is on the clipboard.
    fn has_copied(&self) -> bool;
    /// Does nothing but answer them, until something else is copied.
    fn give_copied(&mut self);
    /// What the clipboard holds, in every way that it can be had.
    fn kinds(&mut self) -> Vec<String>;
    fn paste(&mut self, kind: &str) -> Option<Vec<u8>>;
    /// What would become of the files that are over a window now.
    fn answer(&mut self, fall: Fall);
    /// Lets the pointer carry something out of a window until the button is up. Returns false if that cannot be.
    fn carry(&mut self, id: Id, load: Load, picture: Option<&Canvas>) -> bool;
    fn is_carrying(&mut self) -> bool;
    /// With this a program that is started now may come to the front.
    fn pass(&mut self, id: Id, program: &str) -> Option<String>;
}

/// What was copied here: the same thing in several ways, each with the name that the web has for it.
pub type Copied = std::sync::Arc<Vec<(String, Vec<u8>)>>;

/// How text is called, and what else programs call it.
pub const TEXT: &str = "text/plain;charset=utf-8";
pub const TEXTS: [&str; 5] = [TEXT, "UTF8_STRING", "text/plain", "TEXT", "STRING"];

/// The one of these ways that somebody asks for.
pub fn in_kind<'a>(what: &'a Copied, kind: &str) -> Option<&'a [u8]> {
    let name = if TEXTS.contains(&kind) { TEXT } else { kind };
    what.iter().find(|(own, _)| own == name).map(|(_, bytes)| &bytes[..])
}

/// Everything that `what` can be asked for.
pub fn kinds_of(what: &Copied) -> Vec<String> {
    what.iter().flat_map(|(kind, _)| if kind == TEXT { TEXTS.map(String::from).to_vec() } else { vec![kind.clone()] }).collect()
}

pub fn connect() -> Option<Box<dyn Screen>> {
    let wayland = || super::wayland::Wayland::connect().map(|screen| Box::new(screen) as Box<dyn Screen>);
    wayland().or_else(|| super::x11::X11::connect().map(|screen| Box::new(screen) as Box<dyn Screen>))
}

/// What the desktop knows this program by: its icon and its entry in the menu have the same name. Alone, some of ours
/// are called like programs of KDE.
pub fn program_name() -> String {
    let program = std::env::current_exe().ok().and_then(|path| Some(path.file_stem()?.to_string_lossy().into_owned()));
    format!("ksuite-{}", program.unwrap_or_default())
}

/// Memory that the display can read as well.
pub fn memory(bytes: usize) -> Option<OwnedFd> {
    let file = memfd_create("ksuite picture", MemfdFlags::CLOEXEC).ok()?;
    ftruncate(&file, bytes as u64).ok()?;
    Some(file)
}

/// What sets of pointers call this one, the usual name first.
pub fn pointer_names(pointer: Pointer, edge: Edge) -> &'static [&'static str] {
    match edge {
        (-1, 0) => return &["left_side", "w-resize"],
        (1, 0) => return &["right_side", "e-resize"],
        (0, -1) => return &["top_side", "n-resize"],
        (0, 1) => return &["bottom_side", "s-resize"],
        (-1, -1) => return &["top_left_corner", "nw-resize"],
        (1, -1) => return &["top_right_corner", "ne-resize"],
        (-1, 1) => return &["bottom_left_corner", "sw-resize"],
        (1, 1) => return &["bottom_right_corner", "se-resize"],
        _ => {}
    }
    match pointer {
        Pointer::Arrow | Pointer::Hidden => &["left_ptr", "default"],
        Pointer::Text => &["xterm", "text"],
        Pointer::Hand => &["hand2", "pointer"],
        Pointer::Across => &["sb_h_double_arrow", "ew-resize"],
        Pointer::Down => &["sb_v_double_arrow", "ns-resize"],
        Pointer::Falling => &["nwse-resize", "bottom_right_corner"],
        Pointer::Rising => &["nesw-resize", "bottom_left_corner"],
        Pointer::Everywhere => &["fleur", "all-scroll"],
        Pointer::Cross => &["crosshair", "cross"],
    }
}
