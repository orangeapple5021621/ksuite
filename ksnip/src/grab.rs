//! What is on the screens, and how areas of it lie to each other.

use windows::Win32::Foundation::{POINT, RECT};

/// A picture without anything see-through in it, except where a free shape was cut out.
#[derive(Clone, PartialEq, Debug)]
pub struct Shot {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Shot {
    /// The part of it that lies within `area`.
    pub fn cut(&self, area: RECT) -> Self {
        let area = both(area, RECT { left: 0, top: 0, right: self.w, bottom: self.h });
        if is_empty(area) {
            return Self { w: 0, h: 0, px: Vec::new() };
        }
        let columns = area.left as usize..area.right as usize;
        let px = (area.top..area.bottom).flat_map(|y| self.row(y)[columns.clone()].iter().copied()).collect();
        Self { w: area.right - area.left, h: area.bottom - area.top, px }
    }

    pub fn row(&self, y: i32) -> &[u32] {
        &self.px[(y * self.w) as usize..][..self.w as usize]
    }

    pub fn at(&self, x: i32, y: i32) -> u32 {
        if (0..self.w).contains(&x) && (0..self.h).contains(&y) { self.px[(y * self.w + x) as usize] } else { 0xFF00_0000 }
    }
}

/// A screen, as a place in the picture.
#[derive(Clone)]
pub struct Screen {
    pub area: RECT,
    pub scale: f32,
}

/// Screens as one picture, and where its corner is.
pub struct Desk {
    pub x: i32,
    pub y: i32,
    pub shot: Shot,
    pub screens: Vec<Screen>,
}

impl Desk {
    /// From places on the screen to places in the picture.
    pub fn inside(&self, area: RECT) -> RECT {
        moved(area, -self.x, -self.y)
    }
}

pub fn moved(area: RECT, x: i32, y: i32) -> RECT {
    RECT { left: area.left + x, top: area.top + y, right: area.right + x, bottom: area.bottom + y }
}

/// Where two areas lie over each other. Empty if they don't.
pub fn both(a: RECT, b: RECT) -> RECT {
    let (left, top) = (a.left.max(b.left), a.top.max(b.top));
    RECT { left, top, right: a.right.min(b.right).max(left), bottom: a.bottom.min(b.bottom).max(top) }
}

/// The smallest area that both fit in.
pub fn together(a: RECT, b: RECT) -> RECT {
    match (is_empty(a), is_empty(b)) {
        (true, _) => b,
        (_, true) => a,
        _ => RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) },
    }
}

pub fn has(area: RECT, at: POINT) -> bool {
    (area.left..area.right).contains(&at.x) && (area.top..area.bottom).contains(&at.y)
}

pub fn is_empty(area: RECT) -> bool {
    area.right <= area.left || area.bottom <= area.top
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn stripes(w: i32, h: i32) -> Shot {
        Shot { w, h, px: (0..w * h).map(|i| 0xFF00_0000 | i as u32).collect() }
    }

    #[test]
    fn a_part_is_cut_out() {
        let shot = stripes(10, 5);
        let part = shot.cut(RECT { left: 8, top: 3, right: 30, bottom: 30 });
        assert_eq!((part.w, part.h, part.px), (2, 2, vec![0xFF00_0000 | 38, 0xFF00_0000 | 39, 0xFF00_0000 | 48, 0xFF00_0000 | 49]));
        assert_eq!(shot.cut(RECT { left: 20, top: 0, right: 30, bottom: 5 }).w, 0);
        assert_eq!((shot.at(9, 4), shot.at(10, 4)), (0xFF00_0000 | 49, 0xFF00_0000));
    }

    #[test]
    fn areas_overlap_or_not() {
        let area = |left, top, right, bottom| RECT { left, top, right, bottom };
        assert_eq!(both(area(0, 0, 10, 10), area(5, -5, 20, 5)), area(5, 0, 10, 5));
        assert!(is_empty(both(area(0, 0, 10, 10), area(20, 0, 30, 5))) && has(area(0, 0, 10, 10), POINT { x: 0, y: 9 }) && !has(area(0, 0, 10, 10), POINT { x: 10, y: 9 }));
    }
}
