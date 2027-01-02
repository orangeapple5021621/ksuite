//! What a view is: something that is told what happens in its window and draws it.

use crate::canvas::{Canvas, Rect};
use crate::window::Win;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

/// Places in the window are in the measures of a screen at 100 %, like everything a view draws.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    Move(f32, f32),
    Leave,
    Down(Button, f32, f32),
    Up(Button, f32, f32),
    Double(f32, f32),
    Wheel(f32),
    Key(u16),
    Char(char),
    Active(bool),
    Timer(usize),
    Resized,
    Shown(bool),
    Dropped(usize),
    User(u32, usize, isize),
    Close,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Hit {
    Client,
    Drag,
    Maximise,
}

/// What is seen where a window is not fully painted.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Glass {
    None,
    Clear,
    Frosted,
}

pub trait View {
    fn event(&mut self, win: Win, event: Event);
    /// Draws one frame and returns true while something is still moving.
    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool;
    fn hit(&self, _x: f32, _y: f32) -> Hit {
        Hit::Client
    }
    /// True while the pointer is over text that can be selected.
    fn over_text(&self) -> bool {
        false
    }
    /// What the mouse pointer looks like where it is.
    fn pointer(&self) -> Pointer {
        if self.over_text() { Pointer::Text } else { Pointer::Arrow }
    }
    /// The smallest a framed window may be made.
    fn least(&self) -> (i32, i32) {
        (620, 420)
    }
    /// How many rows to draw from the top, when another window covers the rest.
    fn rows(&self) -> i32 {
        i32::MAX
    }
    /// The only part that the last frame changed, if it was not everything. For `sheet` alone.
    fn touched(&self) -> Option<Rect> {
        None
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pointer {
    Arrow,
    Text,
    Hand,
    Across,
    Down,
    /// Along both slanted ways: from the upper left, and from the lower left.
    Falling,
    Rising,
    Everywhere,
    Cross,
    Hidden,
}
