//! The pixels of a layer, in tiles that are shared until somebody paints on them. A copy of a whole layer
//! costs next to nothing, which is all that undoing needs, and empty parts take no memory.

use crate::area::{cores, Area};
use std::sync::{Arc, Mutex};

pub const SIDE: usize = 128;
const COUNT: usize = SIDE * SIDE;
type Tile = [u32; COUNT];

/// Colours are 0xAARRGGBB, not multiplied with their alpha. A tile that is missing is transparent.
#[derive(Clone)]
pub struct Plane {
    pub w: usize,
    pub h: usize,
    across: usize,
    tiles: Vec<Option<Arc<Tile>>>,
}

fn blank() -> Arc<Tile> {
    filled(0)
}

fn filled(colour: u32) -> Arc<Tile> {
    let tile: Box<[u32]> = vec![colour; COUNT].into();
    let tile: Box<Tile> = tile.try_into().unwrap();
    tile.into()
}

impl Plane {
    pub fn new(w: usize, h: usize) -> Self {
        let across = w.div_ceil(SIDE);
        Self { w, h, across, tiles: vec![None; across * h.div_ceil(SIDE)] }
    }

    pub fn filled(w: usize, h: usize, colour: u32) -> Self {
        let mut plane = Self::new(w, h);
        plane.tiles.fill(Some(filled(colour)));
        plane
    }

    pub fn from_pixels(w: usize, h: usize, px: &[u32]) -> Self {
        let mut plane = Self::new(w, h);
        plane.write(Area::of(w, h), px);
        plane
    }

    pub fn area(&self) -> Area {
        Area::of(self.w, self.h)
    }

    pub fn at(&self, x: i32, y: i32) -> u32 {
        if !self.area().has(x, y) {
            return 0;
        }
        let (x, y) = (x as usize, y as usize);
        self.tiles[y / SIDE * self.across + x / SIDE].as_ref().map_or(0, |tile| tile[y % SIDE * SIDE + x % SIDE])
    }

    /// Calls `each` with the pixels of one row, piece by piece; transparent pieces are None.
    pub fn row(&self, y: usize, from: usize, to: usize, mut each: impl FnMut(usize, usize, Option<&[u32]>)) {
        let (mut x, to) = (from, to.min(self.w));
        while x < to {
            let end = ((x / SIDE + 1) * SIDE).min(to);
            let tile = self.tiles[y / SIDE * self.across + x / SIDE].as_ref();
            let start = y % SIDE * SIDE + x % SIDE;
            each(x, end, tile.map(|tile| &tile[start..start + end - x]));
            x = end;
        }
    }

    /// The pixels in `area`; what is outside of the plane is transparent.
    pub fn read(&self, area: Area) -> Vec<u32> {
        let mut out = vec![0; area.count()];
        let inside = area.and(self.area());
        if inside.is_empty() {
            return out;
        }
        crate::area::rows(&mut out, area.w(), |at, line| {
            let y = area.y0 + at as i32;
            if y >= inside.y0 && y < inside.y1 {
                self.row(y as usize, inside.x0 as usize, inside.x1 as usize, |x0, x1, px| {
                    if let Some(px) = px {
                        let from = (x0 as i32 - area.x0) as usize;
                        line[from..from + x1 - x0].copy_from_slice(px);
                    }
                });
            }
        });
        out
    }

    pub fn write(&mut self, area: Area, px: &[u32]) {
        let wide = area.w();
        self.edit(area, |x, y, row| {
            let from = (y - area.y0) as usize * wide + (x - area.x0) as usize;
            row.copy_from_slice(&px[from..from + row.len()]);
        });
        self.tidy(area);
    }

    /// Changes the pixels in `area`, in pieces of rows. Tiles that others still use are copied first.
    pub fn edit(&mut self, area: Area, each: impl Fn(i32, i32, &mut [u32]) + Sync) {
        let area = area.and(self.area());
        if area.is_empty() {
            return;
        }
        let across = self.across;
        let (columns, lines) = (area.x0 as usize / SIDE..=(area.x1 as usize - 1) / SIDE, area.y0 as usize / SIDE..=(area.y1 as usize - 1) / SIDE);
        let tiles = self.tiles.iter_mut().enumerate().filter(|(at, _)| lines.contains(&(at / across)) && columns.contains(&(at % across)));
        let work = |(at, tile): (usize, &mut Option<Arc<Tile>>)| {
            let (left, top) = ((at % across * SIDE) as i32, (at / across * SIDE) as i32);
            let part = area.and(Area::new(left, top, left + SIDE as i32, top + SIDE as i32));
            let px = Arc::make_mut(tile.get_or_insert_with(blank));
            for y in part.y0..part.y1 {
                let start = (y - top) as usize * SIDE;
                each(part.x0, y, &mut px[start + (part.x0 - left) as usize..start + (part.x1 - left) as usize]);
            }
        };
        const ENOUGH: usize = 90_000;
        if area.count() < ENOUGH {
            return tiles.for_each(work);
        }
        let tiles = Mutex::new(tiles);
        let share = || loop {
            let Some(next) = tiles.lock().unwrap().next() else { return };
            work(next);
        };
        std::thread::scope(|scope| {
            (1..cores()).for_each(|_| _ = scope.spawn(share));
            share();
        });
    }

    /// Lets go of tiles in `area` that have become transparent.
    pub fn tidy(&mut self, area: Area) {
        for (at, tile) in self.tiles.iter_mut().enumerate() {
            let (left, top) = ((at % self.across * SIDE) as i32, (at / self.across * SIDE) as i32);
            let is_near = !area.and(Area::new(left, top, left + SIDE as i32, top + SIDE as i32)).is_empty();
            if is_near && tile.as_ref().is_some_and(|tile| tile.iter().all(|p| p >> 24 == 0)) {
                *tile = None;
            }
        }
    }

    /// Takes back what `before` had in `area`. Whole tiles are shared again.
    pub fn restore(&mut self, before: &Self, area: Area) {
        for (at, (tile, old)) in self.tiles.iter_mut().zip(&before.tiles).enumerate() {
            let (left, top) = ((at % self.across * SIDE) as i32, (at / self.across * SIDE) as i32);
            if !area.and(Area::new(left, top, left + SIDE as i32, top + SIDE as i32)).is_empty() {
                tile.clone_from(old);
            }
        }
    }

    /// The parts that are not the same as in `other`, and how much memory they take.
    pub fn changed(&self, other: &Self) -> (Area, usize) {
        if (self.w, self.h) != (other.w, other.h) {
            return (self.area().with(other.area()), self.tiles.iter().flatten().count() * COUNT * 4);
        }
        let (mut area, mut bytes) = (Area::default(), 0);
        for (at, (own, old)) in self.tiles.iter().zip(&other.tiles).enumerate() {
            let same = match (own, old) {
                (Some(own), Some(old)) => Arc::ptr_eq(own, old),
                (None, None) => true,
                _ => false,
            };
            if !same {
                let (left, top) = ((at % self.across * SIDE) as i32, (at / self.across * SIDE) as i32);
                area = area.with(Area::new(left, top, left + SIDE as i32, top + SIDE as i32));
                bytes += own.as_ref().map_or(0, |_| COUNT * 4);
            }
        }
        (area.and(self.area()), bytes)
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.iter().all(Option::is_none)
    }

    /// The smallest area with something in it.
    pub fn bounds(&self) -> Area {
        let mut all = Area::default();
        for (at, tile) in self.tiles.iter().enumerate().filter_map(|(at, tile)| Some((at, tile.as_ref()?))) {
            let (left, top) = (at % self.across * SIDE, at / self.across * SIDE);
            for (y, row) in tile.chunks_exact(SIDE).enumerate().take(self.h - top) {
                let row = &row[..SIDE.min(self.w - left)];
                if let (Some(first), Some(last)) = (row.iter().position(|p| p >> 24 != 0), row.iter().rposition(|p| p >> 24 != 0)) {
                    let y = (top + y) as i32;
                    all = all.with(Area::new((left + first) as i32, y, (left + last + 1) as i32, y + 1));
                }
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize) -> Vec<u32> {
        (0..w * h).map(|i| 0xFF00_0000 | (i as u32).wrapping_mul(2_654_435_761) >> 8).collect()
    }

    #[test]
    fn pixels_come_back() {
        for (w, h) in [(1, 1), (128, 128), (129, 300), (500, 127)] {
            let px = picture(w, h);
            let plane = Plane::from_pixels(w, h, &px);
            assert_eq!(plane.read(plane.area()), px);
            assert_eq!(plane.at(w as i32 - 1, h as i32 - 1), px[w * h - 1]);
            assert_eq!(plane.at(-1, 0), 0);
            let part = plane.read(Area::new(-2, -1, 3, 2));
            assert_eq!((part[0], part[5 + 2]), (0, px[0]));
        }
    }

    #[test]
    fn a_copy_keeps_the_old_pixels_and_shares_the_rest() {
        let mut plane = Plane::filled(1000, 1000, 0xFFFF_FFFF);
        let before = plane.clone();
        let spot = Area::new(120, 120, 140, 130);
        plane.edit(spot, |_, _, row| row.fill(0xFF00_0000));
        assert_eq!((before.at(125, 125), plane.at(125, 125), plane.at(141, 125)), (0xFFFF_FFFF, 0xFF00_0000, 0xFFFF_FFFF));
        let (area, bytes) = plane.changed(&before);
        assert_eq!((area, bytes), (Area::new(0, 0, 256, 256), 4 * COUNT * 4));
        plane.restore(&before, spot);
        assert_eq!(plane.changed(&before).1, 0);
    }

    #[test]
    fn large_edits_reach_every_pixel() {
        let mut plane = Plane::new(1500, 700);
        plane.edit(plane.area(), |x, y, row| row.iter_mut().enumerate().for_each(|(i, p)| *p = 0xFF00_0000 | (x as u32 + i as u32) << 11 | y as u32));
        assert!((0..700).all(|y| (0..1500).step_by(7).all(|x| plane.at(x, y) == 0xFF00_0000 | (x as u32) << 11 | y as u32)));
        assert_eq!(plane.bounds(), plane.area());
        plane.edit(plane.area(), |_, _, row| row.fill(0));
        plane.tidy(plane.area());
        assert!(plane.is_empty() && plane.bounds().is_empty());
    }
}
