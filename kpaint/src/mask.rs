//! Which pixels are chosen, and how much of each. Selections, shapes and strokes are all masks.

use crate::area::{self, Area};
use std::sync::Arc;

/// Nothing outside of `area` is chosen.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mask {
    pub area: Area,
    pub a: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Join {
    #[default]
    Replace,
    Add,
    Subtract,
    Both,
    Either,
}

impl Join {
    pub const ALL: [(Self, &str); 5] =
        [(Self::Replace, "Replace"), (Self::Add, "Add"), (Self::Subtract, "Subtract"), (Self::Both, "Intersect"), (Self::Either, "Invert")];
}

/// An edge between chosen and other pixels: from one corner of a pixel to another.
pub type Edge = (i32, i32, i32, i32);

impl Mask {
    pub fn new(area: Area) -> Self {
        Self { area, a: vec![0; area.count()] }
    }

    pub fn full(area: Area) -> Self {
        Self { area, a: vec![255; area.count()] }
    }

    pub fn is_empty(&self) -> bool {
        self.area.is_empty() || self.a.iter().all(|a| *a == 0)
    }

    pub fn at(&self, x: i32, y: i32) -> u8 {
        if self.area.has(x, y) { self.a[(y - self.area.y0) as usize * self.area.w() + (x - self.area.x0) as usize] } else { 0 }
    }

    /// The row `y` from `x` on, as far as `count` pixels or as the mask goes.
    pub fn row(&self, x: i32, y: i32, count: usize) -> Option<(usize, &[u8])> {
        let part = self.area.and(Area::new(x, y, x + count as i32, y + 1));
        if part.is_empty() {
            return None;
        }
        let start = (y - self.area.y0) as usize * self.area.w() + (part.x0 - self.area.x0) as usize;
        Some(((part.x0 - x) as usize, &self.a[start..start + part.w()]))
    }

    /// Every pixel of `area` from what `of` says.
    pub fn from(area: Area, of: impl Fn(i32, i32) -> u8 + Sync) -> Self {
        let mut mask = Self::new(area);
        area::rows(&mut mask.a, area.w(), |y, row| row.iter_mut().zip(area.x0..).for_each(|(a, x)| *a = of(x, area.y0 + y as i32)));
        mask
    }

    /// Without the empty rows and columns around it.
    pub fn trimmed(self) -> Self {
        let wide = self.area.w();
        let mut all = Area::default();
        for (y, row) in self.a.chunks_exact(wide.max(1)).enumerate() {
            if let (Some(first), Some(last)) = (row.iter().position(|a| *a > 0), row.iter().rposition(|a| *a > 0)) {
                all = all.with(Area::new(first as i32, y as i32, last as i32 + 1, y as i32 + 1));
            }
        }
        let area = all.moved(self.area.x0, self.area.y0);
        if area == self.area { self } else { self.within(area) }
    }

    /// The part inside of `area`.
    pub fn within(&self, area: Area) -> Self {
        let mut part = Self::new(area);
        let wide = area.w();
        for y in 0..area.h() {
            if let Some((at, row)) = self.row(area.x0, area.y0 + y as i32, wide) {
                part.a[y * wide + at..][..row.len()].copy_from_slice(row);
            }
        }
        part
    }

    pub fn join(&self, new: &Self, how: Join) -> Self {
        let area = match how {
            Join::Replace => return new.clone(),
            Join::Add | Join::Either => self.area.with(new.area),
            Join::Subtract => self.area,
            Join::Both => self.area.and(new.area),
        };
        let one = |old: u8, new: u8| match how {
            Join::Replace => new,
            Join::Add => old.max(new),
            Join::Subtract => old.min(255 - new),
            Join::Both => old.min(new),
            Join::Either => old.max(new) - old.min(new),
        };
        let mut all = self.within(area);
        let wide = area.w();
        area::rows(&mut all.a, wide, |y, line| {
            let y = area.y0 + y as i32;
            let (from, row) = new.row(area.x0, y, wide).unwrap_or((0, &[]));
            for (x, a) in line.iter_mut().enumerate() {
                *a = one(*a, x.checked_sub(from).and_then(|x| row.get(x)).copied().unwrap_or(0));
            }
        });
        all.trimmed()
    }

    pub fn inverted(&self, whole: Area) -> Self {
        Self::full(whole).join(self, Join::Subtract)
    }

    /// Larger, or smaller for less than nothing, by `by` pixels.
    pub fn grown(&self, by: i32, whole: Area) -> Self {
        if by < 0 {
            // What touches the edge of the picture stays there.
            return self.inverted(whole).grown(-by, whole).inverted(whole);
        }
        let area = self.area.grown(by).and(whole);
        let reach: Vec<i32> = (-by..=by).map(|y| ((by * by - y * y) as f32).sqrt().round() as i32).collect();
        // For every row first: how far a pixel is from the next chosen one, left or right.
        let near: Vec<Vec<i32>> = (0..self.area.h()).map(|y| distances(&self.a[y * self.area.w()..][..self.area.w()], by)).collect();
        Self::from(area, |x, y| {
            let hit = (-by..=by).zip(&reach).any(|(dy, reach)| {
                let line = y + dy - self.area.y0;
                line >= 0 && near.get(line as usize).is_some_and(|near| near[(x - self.area.x0 + by) as usize] <= *reach)
            });
            (hit as u8 * 255).max(self.at(x, y))
        })
        .trimmed()
    }

    /// With an edge that fades over `by` pixels.
    pub fn feathered(&self, by: f32, whole: Area) -> Self {
        let reach = (by * 1.5).ceil() as i32;
        let area = self.area.grown(reach);
        let mut px: Vec<f32> = self.within(area).a.iter().map(|a| *a as f32).collect();
        crate::blur::soften(&mut px, area.w(), by / 2.0);
        Self { area, a: px.iter().map(|a| (a + 0.5) as u8).collect() }.within(area.and(whole)).trimmed()
    }

    /// Its outline, for a line around what is chosen. Straight pieces are as long as they can be.
    pub fn edges(&self) -> Arc<Vec<Edge>> {
        const CHOSEN: u8 = 128;
        let (w, h) = (self.area.w(), self.area.h());
        let is = |x: usize, y: usize| x < w && y < h && self.a[y * w + x] >= CHOSEN;
        let mut all = Vec::new();
        for y in 0..=h {
            let mut from = None;
            for x in 0..=w {
                // An edge ends where the other side is chosen, too.
                let (above, below) = (y > 0 && is(x, y - 1), is(x, y));
                let side = (x < w && above != below).then_some(below);
                if let Some((start, was)) = from {
                    if side != Some(was) {
                        all.push((start, y, x, y));
                        from = None;
                    }
                }
                if let (None, Some(side)) = (from, side) {
                    from = Some((x, side));
                }
            }
        }
        for x in 0..=w {
            let mut from = None;
            for y in 0..=h {
                let (left, right) = (x > 0 && is(x - 1, y), is(x, y));
                let side = (y < h && left != right).then_some(right);
                if let Some((start, was)) = from {
                    if side != Some(was) {
                        all.push((x, start, x, y));
                        from = None;
                    }
                }
                if let (None, Some(side)) = (from, side) {
                    from = Some((y, side));
                }
            }
        }
        let (dx, dy) = (self.area.x0, self.area.y0);
        all.into_iter().map(|(x0, y0, x1, y1)| (x0 as i32 + dx, y0 as i32 + dy, x1 as i32 + dx, y1 as i32 + dy)).collect::<Vec<_>>().into()
    }
}

/// For every place in a row, and `by` places around it: the way to the next chosen one.
fn distances(row: &[u8], by: i32) -> Vec<i32> {
    let is = |at: i32| at >= 0 && row.get(at as usize).is_some_and(|a| *a >= 128);
    let count = row.len() as i32 + by * 2;
    let mut all = vec![i32::MAX; count as usize];
    let mut walk = |places: &mut dyn Iterator<Item = i32>| {
        let mut way = i32::MAX / 2;
        for at in places {
            way = if is(at - by) { 0 } else { way + 1 };
            all[at as usize] = all[at as usize].min(way);
        }
    };
    walk(&mut (0..count));
    walk(&mut (0..count).rev());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Area = Area::new(0, 0, 40, 30);

    fn count(mask: &Mask) -> usize {
        mask.a.iter().filter(|a| **a >= 128).count()
    }

    #[test]
    fn selections_are_joined() {
        let (a, b) = (Mask::full(Area::new(0, 0, 10, 10)), Mask::full(Area::new(5, 5, 15, 15)));
        for (how, wanted) in [(Join::Replace, 100), (Join::Add, 175), (Join::Subtract, 75), (Join::Both, 25), (Join::Either, 150)] {
            assert_eq!(count(&a.join(&b, how)), wanted, "{how:?}");
        }
        assert_eq!(count(&a.inverted(WHOLE)), 1100);
        assert_eq!(a.join(&a, Join::Subtract).area, Area::default());
        assert_eq!(a.join(&b, Join::Both).area, Area::new(5, 5, 10, 10));
    }

    #[test]
    fn selections_grow_and_shrink() {
        let square = Mask::full(Area::new(10, 10, 20, 20));
        let large = square.grown(3, WHOLE);
        assert_eq!(large.area, Area::new(7, 7, 23, 23));
        assert_eq!((large.at(7, 7), large.at(7, 15)), (0, 255), "corners become round");
        assert_eq!(square.grown(-2, WHOLE).area, Area::new(12, 12, 18, 18));
        let corner = Mask::full(Area::new(0, 0, 10, 10)).grown(-2, WHOLE);
        assert_eq!(corner.area, Area::new(0, 0, 8, 8), "the edge of the picture is no edge of the selection");
        let soft = square.feathered(4.0, WHOLE);
        assert!(soft.at(15, 15) > 200 && soft.at(9, 15) > 20 && soft.at(9, 15) < 130, "{} {}", soft.at(15, 15), soft.at(9, 15));
    }

    #[test]
    fn an_outline_has_long_straight_pieces() {
        let square = Mask::full(Area::new(3, 4, 9, 8));
        let mut edges = square.edges().to_vec();
        edges.sort();
        assert_eq!(edges, [(3, 4, 3, 8), (3, 4, 9, 4), (3, 8, 9, 8), (9, 4, 9, 8)]);
        let ring = square.join(&Mask::full(Area::new(5, 5, 7, 7)), Join::Subtract);
        assert_eq!(ring.edges().len(), 8);
        // Two pixels that only touch at a corner have eight sides.
        let two = Mask { area: Area::new(0, 0, 2, 2), a: vec![255, 0, 0, 255] };
        assert_eq!(two.edges().len(), 8);
    }
}
