//! Free shapes: lines of any thickness, and pictures without corners.

use crate::grab::Shot;
use kit::{Canvas, Color, Rect};
use windows::Win32::Foundation::{POINT, RECT};

/// How far a place is from the line between two others.
pub fn distance((x, y): (f32, f32), (ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let long = dx * dx + dy * dy;
    let part = if long > 0.0 { (((x - ax) * dx + (y - ay) * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
    (x - ax - dx * part).hypot(y - ay - dy * part)
}

/// How much of every pixel a line of this thickness covers, within the part of the picture it reaches.
pub struct Cover {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub mask: Vec<u8>,
}

impl Cover {
    /// Nothing yet, for what lies within these places.
    pub fn around(points: &[(f32, f32)], wide: f32, within: RECT) -> Self {
        let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in points {
            (left, top, right, bottom) = (left.min(*x), top.min(*y), right.max(*x), bottom.max(*y));
        }
        let room = wide / 2.0 + 1.5;
        let (x, y) = (((left - room).floor() as i32).max(within.left), ((top - room).floor() as i32).max(within.top));
        let (w, h) = (((right + room).ceil() as i32).min(within.right) - x, ((bottom + room).ceil() as i32).min(within.bottom) - y);
        let (w, h) = if points.is_empty() { (0, 0) } else { (w.max(0), h.max(0)) };
        Self { x, y, w, h, mask: vec![0; (w * h) as usize] }
    }

    pub fn segment(&mut self, a: (f32, f32), b: (f32, f32), wide: f32) {
        let room = wide / 2.0 + 1.0;
        let columns = self.columns(a.0.min(b.0) - room, a.0.max(b.0) + room);
        for y in self.rows(a.1.min(b.1) - room, a.1.max(b.1) + room) {
            for x in columns.clone() {
                let at = ((self.x + x) as f32 + 0.5, (self.y + y) as f32 + 0.5);
                self.put(x, y, wide / 2.0 + 0.5 - distance(at, a, b));
            }
        }
    }

    /// Fills what a line encloses, however it crosses itself.
    pub fn inside(&mut self, points: &[(f32, f32)]) {
        const FINE: i32 = 4;
        let mut sums = vec![0f32; self.w as usize];
        for y in 0..self.h {
            sums.fill(0.0);
            for part in 0..FINE {
                let level = (self.y + y) as f32 + (part as f32 + 0.5) / FINE as f32;
                let mut crossings: Vec<(f32, i32)> = points.iter().zip(points.iter().cycle().skip(1)).filter(|(a, b)| (a.1 <= level) != (b.1 <= level)).map(|(a, b)| (a.0 + (level - a.1) / (b.1 - a.1) * (b.0 - a.0), if a.1 < b.1 { 1 } else { -1 })).collect();
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut turns = 0;
                for (from, to) in crossings.iter().zip(crossings.iter().skip(1)) {
                    turns += from.1;
                    if turns != 0 {
                        spread(&mut sums, from.0 - self.x as f32, to.0 - self.x as f32, 1.0 / FINE as f32);
                    }
                }
            }
            for (x, sum) in sums.iter().enumerate().filter(|(_, sum)| **sum > 0.0) {
                self.put(x as i32, y, *sum);
            }
        }
    }

    fn put(&mut self, x: i32, y: i32, part: f32) {
        let p = &mut self.mask[(y * self.w + x) as usize];
        *p = (*p).max((part.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    }

    fn columns(&self, from: f32, to: f32) -> std::ops::Range<i32> {
        (from.floor() as i32 - self.x).max(0)..(to.ceil() as i32 - self.x).min(self.w)
    }

    fn rows(&self, from: f32, to: f32) -> std::ops::Range<i32> {
        (from.floor() as i32 - self.y).max(0)..(to.ceil() as i32 - self.y).min(self.h)
    }
}

/// Adds what lies between two places of a line, with parts of pixels at its ends.
fn spread(sums: &mut [f32], from: f32, to: f32, weight: f32) {
    let (from, to) = (from.max(0.0), to.min(sums.len() as f32));
    if from >= to {
        return;
    }
    let (first, last) = (from as usize, (to as usize).min(sums.len() - 1));
    if first == last {
        sums[first] += (to - from) * weight;
        return;
    }
    sums[first] += (first as f32 + 1.0 - from) * weight;
    sums[first + 1..last].iter_mut().for_each(|sum| *sum += weight);
    sums[last] += (to - last as f32) * weight;
}

fn floats(points: &[POINT]) -> Vec<(f32, f32)> {
    points.iter().map(|at| (at.x as f32 + 0.5, at.y as f32 + 0.5)).collect()
}

/// A line through all these places.
pub fn line(c: &mut Canvas, points: &[POINT], wide: f32, colour: Color) {
    let ((w, h), points) = (c.real_size(), floats(points));
    let mut cover = Cover::around(&points, wide, RECT { left: 0, top: 0, right: w, bottom: h });
    points.windows(2).for_each(|pair| cover.segment(pair[0], pair[1], wide));
    if cover.w > 0 {
        c.mask(&cover.mask, cover.w, cover.x, cover.y, colour);
    }
}

/// What a line drawn by hand encloses. Nothing if that is hardly anything.
pub fn cut_out(shot: &Shot, points: &[POINT]) -> Option<Shot> {
    let points = floats(points);
    let mut cover = Cover::around(&points, 0.0, RECT { left: 0, top: 0, right: shot.w, bottom: shot.h });
    if points.len() < 3 || cover.w < 8 || cover.h < 8 {
        return None;
    }
    cover.inside(&points);
    let mut part = shot.cut(RECT { left: cover.x, top: cover.y, right: cover.x + cover.w, bottom: cover.y + cover.h });
    part.px.iter_mut().zip(&cover.mask).for_each(|(p, seen)| *p = clear(*p, *seen));
    Some(part)
}

/// A file keeps the full colour of what is half seen.
fn clear(p: u32, seen: u8) -> u32 {
    if seen == 0 { 0 } else { p & 0xFF_FFFF | (seen as u32) << 24 }
}

/// Takes the four corners off, where a window shows what is behind it.
pub fn round_off(shot: &mut Shot, radius: f32) {
    let long = radius.ceil() as i32;
    if radius <= 0.0 || long * 2 > shot.w.min(shot.h) {
        return;
    }
    for y in 0..long {
        for x in 0..long {
            let far = (radius - x as f32 - 0.5).hypot(radius - y as f32 - 0.5);
            let seen = ((radius + 0.5 - far).clamp(0.0, 1.0) * 255.0) as u8;
            // Half-seen edges carry some of what is behind; they go too.
            let seen = if seen == 255 { 255 } else { seen / 2 };
            for (x, y) in [(x, y), (shot.w - 1 - x, y), (x, shot.h - 1 - y), (shot.w - 1 - x, shot.h - 1 - y)] {
                let p = &mut shot.px[(y * shot.w + x) as usize];
                *p = clear(*p, seen);
            }
        }
    }
}

/// Where a picture of this size stands in the middle of a frame, never larger than it is.
pub fn fitted(w: i32, h: i32, frame: Rect) -> Rect {
    let by = (frame.w / w.max(1) as f32).min(frame.h / h.max(1) as f32).min(1.0);
    let (cx, cy) = frame.centre();
    Rect::around(cx, cy, w as f32 * by, h as f32 * by)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white(w: i32, h: i32) -> Shot {
        Shot { w, h, px: vec![0xFFFF_FFFF; (w * h) as usize] }
    }

    fn at(x: i32, y: i32) -> POINT {
        POINT { x, y }
    }

    #[test]
    fn a_free_shape_keeps_only_its_inside() {
        let shot = white(100, 100);
        let part = cut_out(&shot, &[at(10, 10), at(60, 10), at(60, 60), at(10, 60)]).unwrap();
        assert_eq!((part.at(part.w / 2, part.h / 2), part.at(0, 0) >> 24), (0xFFFF_FFFF, 0));
        let filled: u32 = part.px.iter().map(|p| p >> 24).sum::<u32>() / 255;
        assert!((2490..=2510).contains(&filled), "{filled}");
        // Going round twice leaves no hole.
        let round = [at(10, 10), at(60, 10), at(60, 60), at(10, 60)];
        let twice = cut_out(&shot, &[round, round].concat()).unwrap();
        assert_eq!(twice.at(twice.w / 2, twice.h / 2), 0xFFFF_FFFF);
        assert!(cut_out(&shot, &[at(10, 10), at(12, 12), at(11, 14)]).is_none());
    }

    #[test]
    fn windows_lose_their_corners() {
        let mut shot = white(40, 30);
        round_off(&mut shot, 8.0);
        assert_eq!((shot.at(0, 0), shot.at(39, 29), shot.at(20, 0), shot.at(8, 8)), (0, 0, 0xFFFF_FFFF, 0xFFFF_FFFF));
        let mut small = white(10, 10);
        round_off(&mut small, 8.0);
        assert_eq!(small, white(10, 10));
    }

    #[test]
    fn lines_are_as_thick_as_asked() {
        let mut cover = Cover::around(&[(10.0, 10.0), (50.0, 10.0)], 6.0, RECT { left: 0, top: 0, right: 100, bottom: 100 });
        cover.segment((10.0, 10.0), (50.0, 10.0), 6.0);
        let column: u32 = (0..cover.h).map(|y| cover.mask[(y * cover.w + 30 - cover.x) as usize] as u32).sum();
        assert_eq!((column as f32 / 255.0).round(), 6.0);
        assert_eq!(fitted(200, 100, Rect::new(0.0, 0.0, 100.0, 100.0)), Rect::new(0.0, 25.0, 100.0, 50.0));
        assert_eq!(fitted(20, 10, Rect::new(0.0, 0.0, 100.0, 100.0)), Rect::new(40.0, 45.0, 20.0, 10.0));
    }
}
