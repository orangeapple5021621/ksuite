//! Rectangles of whole pixels, and work that is shared between processor cores.

use std::ops::Range;

/// From `x0`, `y0` up to but not including `x1`, `y1`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Area {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Area {
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub const fn of(w: usize, h: usize) -> Self {
        Self::new(0, 0, w as i32, h as i32)
    }

    /// Every pixel that these points touch, and `more` around them.
    pub fn around(points: impl IntoIterator<Item = (f32, f32)>, more: f32) -> Self {
        let start = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let (x0, y0, x1, y1) = points.into_iter().fold(start, |(x0, y0, x1, y1), (x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)));
        if x0 > x1 {
            return Self::default();
        }
        Self::new((x0 - more).floor() as i32, (y0 - more).floor() as i32, (x1 + more).ceil() as i32, (y1 + more).ceil() as i32)
    }

    pub fn w(&self) -> usize {
        (self.x1 - self.x0).max(0) as usize
    }

    pub fn h(&self) -> usize {
        (self.y1 - self.y0).max(0) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub fn count(&self) -> usize {
        self.w() * self.h()
    }

    /// What both have in common. Nothing is always the same nothing, never one with its edges swapped.
    pub fn and(&self, other: Self) -> Self {
        let both = Self::new(self.x0.max(other.x0), self.y0.max(other.y0), self.x1.min(other.x1), self.y1.min(other.y1));
        if both.is_empty() { Self::default() } else { both }
    }

    /// The smallest one around both.
    pub fn with(&self, other: Self) -> Self {
        match (self.is_empty(), other.is_empty()) {
            (true, _) => other,
            (_, true) => *self,
            _ => Self::new(self.x0.min(other.x0), self.y0.min(other.y0), self.x1.max(other.x1), self.y1.max(other.y1)),
        }
    }

    pub fn grown(&self, by: i32) -> Self {
        Self::new(self.x0 - by, self.y0 - by, self.x1 + by, self.y1 + by)
    }

    pub fn moved(&self, x: i32, y: i32) -> Self {
        Self::new(self.x0 + x, self.y0 + y, self.x1 + x, self.y1 + y)
    }

    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    pub fn columns(&self) -> Range<usize> {
        self.x0.max(0) as usize..self.x1.max(0) as usize
    }
}

pub fn cores() -> usize {
    static CORES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *CORES.get_or_init(|| std::thread::available_parallelism().map_or(4, |count| count.get()).min(16))
}

/// Shares the rows of a picture between all cores. Small ones are not worth the effort.
pub fn rows<T: Send>(px: &mut [T], wide: usize, each: impl Fn(usize, &mut [T]) + Sync) {
    const ENOUGH: usize = 60_000;
    if wide == 0 {
        return;
    }
    if px.len() < ENOUGH {
        return px.chunks_mut(wide).enumerate().for_each(|(y, row)| each(y, row));
    }
    let tall = px.len() / wide;
    // More pieces than cores, because some parts of a picture take longer than others.
    let piece = tall.div_ceil(cores() * 4).max(1);
    let pieces = std::sync::Mutex::new(px.chunks_mut(wide * piece).enumerate());
    std::thread::scope(|scope| {
        let work = || loop {
            let Some((at, part)) = pieces.lock().unwrap().next() else { return };
            part.chunks_mut(wide).enumerate().for_each(|(y, row)| each(at * piece + y, row));
        };
        for _ in 1..cores() {
            scope.spawn(work);
        }
        work();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_all_done_once() {
        for (wide, tall) in [(7, 3), (640, 480), (1, 100_000), (100_000, 1)] {
            let mut px = vec![0u32; wide * tall];
            rows(&mut px, wide, |y, row| row.iter_mut().enumerate().for_each(|(x, p)| *p += (y * wide + x) as u32 + 1));
            assert!(px.iter().enumerate().all(|(i, p)| *p == i as u32 + 1), "{wide} x {tall}");
        }
    }

    #[test]
    fn areas_meet_and_join() {
        let (a, b) = (Area::new(0, 0, 10, 10), Area::new(5, 5, 20, 8));
        assert_eq!(a.and(b), Area::new(5, 5, 10, 8));
        assert_eq!(a.with(b), Area::new(0, 0, 20, 10));
        assert_eq!(a.with(Area::default()), a);
        assert!(a.and(b.moved(50, 0)).is_empty());
        assert_eq!(Area::around([(1.2, 3.0), (4.0, 0.5)], 0.0), Area::new(1, 0, 4, 3));
    }
}
