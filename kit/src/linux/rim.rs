//! The shadow around windows. Here every program draws its own, as the desktop leaves the frame to it.

use crate::canvas::{rgba, Canvas, Rect};

/// How far it reaches, and how round the corners are that it goes around. Both at 100 %.
pub const WIDE: i32 = 24;
pub const ROUND: f32 = 10.0;
/// So far beside the window the mouse still pulls it larger.
pub const GRIP: i32 = 6;

pub fn width(scale: f32) -> i32 {
    (WIDE as f32 * scale).round() as i32
}

/// Its picture, for a window of one size.
pub struct Rim {
    size: (i32, i32),
    paper: Canvas,
}

impl Rim {
    /// `outer` is the size with the shadow on all sides.
    pub fn new(size: (i32, i32), outer: (i32, i32), scale: f32) -> Self {
        let mut paper = Canvas::with_margin(outer.0, outer.1, 0, scale);
        let window = Rect::new(WIDE as f32, WIDE as f32, size.0 as f32 / scale, size.1 as f32 / scale);
        let lower = |by: f32| Rect { y: window.y + by, ..window };
        paper.shadow(lower(7.0).inset(2.0), ROUND, 15.0, rgba(0x000000, 84));
        paper.shadow(lower(1.0), ROUND, 2.5, rgba(0x000000, 52));
        Self { size, paper }
    }

    pub fn fits(&self, size: (i32, i32), outer: (i32, i32), scale: f32) -> bool {
        self.size == size && self.paper.real_size() == outer && self.paper.scale == scale
    }

    /// The window on its shadow.
    pub fn compose(&self, window: &Canvas, to: &mut [u32]) {
        to.copy_from_slice(self.paper.whole());
        let (w, _) = window.real_size();
        let ((wide, _), from) = (self.paper.real_size(), width(window.scale) as usize);
        for (line, row) in window.whole().chunks_exact(w as usize).zip(to.chunks_exact_mut(wide as usize).skip(from)) {
            for (to, color) in row[from..].iter_mut().zip(line) {
                *to = match color >> 24 {
                    255 => *color,
                    0 => *to,
                    alpha => over(*color, *to, 255 - alpha),
                };
            }
        }
    }
}

fn over(above: u32, below: u32, rest: u32) -> u32 {
    let pair = |color: u32| ((color & 0xFF00FF) * rest + 0x800080) >> 8 & 0xFF00FF;
    above + (pair(below) | pair(below >> 8) << 8)
}
