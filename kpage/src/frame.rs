//! The mark on the glass that says which part is scanned.

use kit::window::Pointer;
use kit::{Canvas, Color, Rect};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grip {
    /// Which sides are moved: left, top, right, bottom.
    Sides([bool; 4]),
    Whole,
    New,
}

/// How far from a side it can still be taken.
const NEAR: f32 = 8.0;
const LEAST: f32 = 12.0;

impl Grip {
    pub fn pointer(self) -> Pointer {
        match self {
            Grip::New => Pointer::Cross,
            Grip::Whole => Pointer::Everywhere,
            Grip::Sides([left, top, right, bottom]) => match ((left || right), (top || bottom)) {
                (true, false) => Pointer::Across,
                (false, _) => Pointer::Down,
                _ if left == top => Pointer::Falling,
                _ => Pointer::Rising,
            },
        }
    }
}

pub fn corners(part: Rect) -> [(f32, f32); 4] {
    [(part.x, part.y), (part.right(), part.y), (part.x, part.bottom()), (part.right(), part.bottom())]
}

/// What the mouse would take hold of.
pub fn grip(part: Option<Rect>, bed: Rect, (x, y): (f32, f32)) -> Option<Grip> {
    if let Some(part) = part.filter(|part| part.inset(-NEAR).has(x, y)) {
        let near = |a: f32, b: f32| (a - b).abs() <= NEAR;
        let sides = [near(x, part.x), near(y, part.y), near(x, part.right()), near(y, part.bottom())];
        // In a small one the sides are so close that both could be meant.
        let sides = [sides[0], sides[1], sides[2] && !sides[0], sides[3] && !sides[1]];
        return Some(if sides == [false; 4] { Grip::Whole } else { Grip::Sides(sides) });
    }
    bed.has(x, y).then_some(Grip::New)
}

/// The mark after the mouse has gone from one place to another. It never leaves the glass.
pub fn dragged(grip: Grip, before: Rect, bed: Rect, from: (f32, f32), to: (f32, f32)) -> Rect {
    let to = (to.0.clamp(bed.x, bed.right()), to.1.clamp(bed.y, bed.bottom()));
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    match grip {
        Grip::New => Rect::new(from.0.min(to.0), from.1.min(to.1), dx.abs().max(LEAST).min(bed.right() - from.0.min(to.0)), dy.abs().max(LEAST).min(bed.bottom() - from.1.min(to.1))),
        Grip::Whole => Rect { x: (before.x + dx).clamp(bed.x, bed.right() - before.w), y: (before.y + dy).clamp(bed.y, bed.bottom() - before.h), ..before },
        Grip::Sides([left, top, right, bottom]) => {
            let (mut x, mut y, mut end, mut low) = (before.x, before.y, before.right(), before.bottom());
            if left {
                x = (x + dx).clamp(bed.x, end - LEAST);
            }
            if right {
                end = (end + dx).clamp(x + LEAST, bed.right());
            }
            if top {
                y = (y + dy).clamp(bed.y, low - LEAST);
            }
            if bottom {
                low = (low + dy).clamp(y + LEAST, bed.bottom());
            }
            Rect::new(x, y, end - x, low - y)
        }
    }
}

/// An arrow that goes most of the way around, to the right or to the left.
pub fn draw_turn(c: &mut Canvas, area: Rect, to_the_right: bool, ink: Color) {
    let (cx, cy) = area.centre();
    let side = if to_the_right { 1.0 } else { -1.0 };
    let (radius, width) = (5.6, 1.15);
    let at = |turn: f32| (cx + side * radius * turn.sin(), cy - radius * turn.cos());
    const STEPS: usize = 40;
    let points: Vec<(f32, f32)> = (0..=STEPS).map(|i| at(0.95 + i as f32 / STEPS as f32 * 4.6)).collect();
    // Along the way, thick enough to leave no gaps.
    let dot = |c: &mut Canvas, (x, y): (f32, f32)| c.fill(Rect::around(x, y, width, width), width / 2.0, ink);
    points.iter().for_each(|point| dot(c, *point));
    let tip = at(0.95);
    for i in 0..=14 {
        let far = i as f32 / 14.0 * 3.8;
        dot(c, (tip.0 - side * far, tip.1));
        dot(c, (tip.0, tip.1 - far));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BED: Rect = Rect { x: 100.0, y: 50.0, w: 400.0, h: 600.0 };
    const PART: Rect = Rect { x: 200.0, y: 150.0, w: 100.0, h: 200.0 };

    #[test]
    fn the_mouse_takes_what_is_near() {
        let at = |x, y| grip(Some(PART), BED, (x, y));
        assert_eq!(at(250.0, 250.0), Some(Grip::Whole));
        assert_eq!(at(203.0, 250.0), Some(Grip::Sides([true, false, false, false])));
        assert_eq!(at(298.0, 352.0), Some(Grip::Sides([false, false, true, true])));
        assert_eq!(at(120.0, 60.0), Some(Grip::New));
        assert_eq!(at(20.0, 60.0), None);
        assert_eq!(grip(None, BED, (250.0, 250.0)), Some(Grip::New));
    }

    #[test]
    fn the_mark_stays_on_the_glass() {
        let far = (5000.0, 5000.0);
        assert_eq!(dragged(Grip::Whole, PART, BED, (250.0, 250.0), far), Rect { x: 400.0, y: 450.0, ..PART });
        assert_eq!(dragged(Grip::Sides([false, false, true, true]), PART, BED, (300.0, 350.0), far), Rect::new(200.0, 150.0, 300.0, 500.0));
        assert_eq!(dragged(Grip::Sides([true, false, false, false]), PART, BED, (200.0, 250.0), far), Rect { x: 288.0, w: 12.0, ..PART }, "never turned inside out");
        assert_eq!(dragged(Grip::New, BED, BED, (300.0, 300.0), (150.0, 200.0)), Rect::new(150.0, 200.0, 150.0, 100.0));
        let tiny = dragged(Grip::New, BED, BED, (499.0, 649.0), (499.5, 649.5));
        assert!(tiny.right() <= BED.right() && tiny.bottom() <= BED.bottom());
    }
}
