//! The part of the window that shows the picture, at any size. Only what has changed is drawn again.

use crate::area::{rows, Area};
use crate::blend::scale;
use crate::mask::Edge;
use crate::path::Point;
use crate::picture::Picture;
use crate::sizes::halve;
use kit::{theme, Canvas, Color};

pub const LEAST: f32 = 0.01;
pub const MOST: f32 = 64.0;

/// Where the view is: how many real pixels of the screen one of the picture takes, and which place of the
/// picture is in the upper left corner.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Aim {
    pub zoom: f32,
    pub left: f32,
    pub top: f32,
}

impl Aim {
    /// The same view for places that are counted the way the window counts.
    pub fn counted(self) -> Self {
        Self { zoom: self.zoom / kit::scale::now(), ..self }
    }

    pub fn to_picture(self, (x, y): Point) -> Point {
        (self.left + x / self.zoom, self.top + y / self.zoom)
    }

    pub fn to_screen(self, (x, y): Point) -> Point {
        ((x - self.left) * self.zoom, (y - self.top) * self.zoom)
    }

    /// Everything in the middle, no larger than it is.
    pub fn fitting((w, h): (usize, usize), (wide, tall): (f32, f32), most: f32) -> Self {
        const FREE: f32 = 24.0;
        let zoom = ((wide - FREE * 2.0) / w as f32).min((tall - FREE * 2.0) / h as f32).clamp(LEAST, most);
        Self { zoom, left: 0.0, top: 0.0 }.held((w, h), (wide, tall))
    }

    /// Another size, while the place under the mouse stays there.
    pub fn zoomed(self, zoom: f32, at: Point) -> Self {
        let zoom = zoom.clamp(LEAST, MOST);
        let (x, y) = self.to_picture(at);
        Self { zoom, left: x - at.0 / zoom, top: y - at.1 / zoom }
    }

    /// Never so far away that the picture is lost. What is smaller than the view stays in the middle.
    pub fn held(self, (w, h): (usize, usize), (wide, tall): (f32, f32)) -> Self {
        let one = |at: f32, long: f32, seen: f32| {
            let seen = seen / self.zoom;
            let at = if long <= seen { (long - seen) / 2.0 } else { at.clamp(-seen / 2.0, long - seen / 2.0) };
            // Whole pixels of the screen, so that edges are sharp.
            (at * self.zoom).round() / self.zoom
        };
        Self { left: one(self.left, w as f32, wide), top: one(self.top, h as f32, tall), ..self }
    }
}

struct Level {
    w: usize,
    h: usize,
    px: Vec<u32>,
}

#[derive(PartialEq, Clone, Copy)]
struct Shown {
    size: (usize, usize),
    picture: (usize, usize),
    aim: Aim,
    grid: bool,
    dark: bool,
    which: usize,
}

#[derive(Default)]
pub struct Stage {
    w: usize,
    h: usize,
    px: Vec<u32>,
    /// The picture in half the size, a quarter and so on, for looking at it from far away.
    levels: Vec<Level>,
    shown: Option<Shown>,
}

/// For a column or a row of the screen: two neighbours in the picture and how much of the second one is seen.
type Look = Option<(u32, u32, u32)>;

fn looks(count: usize, start: f32, zoom: f32, long: usize, level: u32) -> Vec<Look> {
    let small = (1u32 << level) as f32;
    let most = long.div_ceil(1 << level) as i32 - 1;
    let sharp = if level == 0 { zoom.max(1.0) } else { 1.0 };
    let one = |at: usize| {
        let place = start + (at as f32 + 0.5) / zoom;
        if place < 0.0 || place >= long as f32 {
            return None;
        }
        let u = place / small - 0.5;
        let first = u.floor();
        // Large pixels are squares with sharp edges, also when a size does not come out even.
        let much = (((u - first - 0.5) * sharp + 0.5).clamp(0.0, 1.0) * 255.0) as u32;
        let (a, b) = ((first as i32).clamp(0, most) as u32, (first as i32 + 1).clamp(0, most) as u32);
        Some(match much {
            0..=2 => (a, a, 0),
            253.. => (b, b, 0),
            _ => (a, b, much),
        })
    };
    (0..count).map(one).collect()
}

fn mixed(a: u32, b: u32, much: u32) -> u32 {
    if a == b { a } else { scale(a, 255 - much) + scale(b, much) }
}

fn solid(color: Color) -> u32 {
    color.premultiply(1.0)
}

pub fn behind() -> Color {
    theme::pick(kit::rgb(0xE8E8EC), kit::rgb(0x0B0B0C))
}

/// The two colours of the squares that show through where there is nothing.
fn squares() -> [u32; 2] {
    if theme::is_dark() { [0xFF2C_2C2F, 0xFF25_2528] } else { [0xFFFF_FFFF, 0xFFEC_ECF0] }
}

impl Stage {
    fn halves(&mut self, picture: (usize, usize), flat: &[u32], changed: Area, wanted: u32) {
        let (mut w, mut h) = picture;
        let mut changed = changed;
        for at in 0..wanted as usize {
            let (nw, nh) = (w.div_ceil(2), h.div_ceil(2));
            if self.levels.get(at).is_none_or(|level| (level.w, level.h) != (nw, nh)) {
                self.levels.truncate(at);
                self.levels.push(Level { w: nw, h: nh, px: vec![0; nw * nh] });
                changed = Area::of(w, h);
            }
            let new = Area::new(changed.x0 / 2, changed.y0 / 2, (changed.x1 + 1) / 2, (changed.y1 + 1) / 2);
            let (before, rest) = self.levels.split_at_mut(at);
            let from: &[u32] = before.last().map_or(flat, |level| &level.px);
            if !new.is_empty() {
                rows(&mut rest[0].px[new.y0 as usize * nw..new.y1 as usize * nw], nw, |row, line| {
                    halve(from, w, row + new.y0 as usize, new.x0 as usize, &mut line[new.columns()]);
                });
            }
            (w, h, changed) = (nw, nh, new);
        }
        self.levels.truncate(wanted as usize);
    }

    /// Brings the view up to date. `which` tells pictures apart. Returns whether anything is different.
    pub fn draw(&mut self, picture: &mut Picture, size: (usize, usize), aim: Aim, grid: bool, which: usize) -> bool {
        let long = (picture.state.w, picture.state.h);
        let now = Shown { size, picture: long, aim, grid: grid && aim.zoom >= 8.0, dark: theme::is_dark(), which };
        let level = if aim.zoom < 1.0 { (1.0 / aim.zoom).log2().floor() as u32 } else { 0 };
        let (flat, changed) = picture.flat();
        let is_same = self.shown == Some(now);
        self.halves(long, flat, if is_same || self.shown.is_some_and(|old| (old.which, old.picture) == (which, long)) { changed } else { Area::of(long.0, long.1) }, level);
        let all = Area::of(size.0, size.1);
        let part = if is_same {
            let corners = [(changed.x0, changed.y0), (changed.x1, changed.y1)].map(|(x, y)| aim.to_screen((x as f32, y as f32)));
            if changed.is_empty() { Area::default() } else { Area::around(corners, (aim.zoom * 2.0).max(3.0)).and(all) }
        } else {
            all
        };
        if part.is_empty() {
            return false;
        }
        (self.w, self.h, self.shown) = (size.0, size.1, Some(now));
        self.px.resize(size.0 * size.1, 0);
        let (across, down) = (looks(size.0, aim.left, aim.zoom, long.0, level), looks(size.1, aim.top, aim.zoom, long.1, level));
        let (from, wide) = self.levels.last().map_or((flat, long.0), |level| (&level.px[..], level.w));
        let start = aim.to_screen((0.0, 0.0));
        let (ox, oy) = (start.0.round() as i32, start.1.round() as i32);
        let (out, squares) = (solid(behind()), squares());
        let lines = |at: &[Look]| -> Vec<bool> { at.iter().enumerate().map(|(i, look)| now.grid && i > 0 && look.is_some() && at[i - 1].is_some() && look.map(|look| look.0) != at[i - 1].map(|look| look.0)).collect() };
        let (grid_across, grid_down) = (lines(&across), lines(&down));
        rows(&mut self.px[part.y0 as usize * size.0..part.y1 as usize * size.0], size.0, |row, line| {
            let y = part.y0 as usize + row;
            let line = &mut line[part.columns()];
            let Some((upper, lower, much_y)) = down[y] else { return line.fill(out) };
            let (above, below) = (&from[upper as usize * wide..][..wide], &from[lower as usize * wide..][..wide]);
            for (p, x) in line.iter_mut().zip(part.x0..) {
                let Some((left, right, much_x)) = across[x as usize] else {
                    *p = out;
                    continue;
                };
                let (left, right) = (left as usize, right as usize);
                let mut c = mixed(above[left], above[right], much_x);
                if much_y > 0 {
                    c = mixed(c, mixed(below[left], below[right], much_x), much_y);
                }
                if c >> 24 != 255 {
                    let square = squares[((x - ox) >> 3 ^ (y as i32 - oy) >> 3) as usize & 1];
                    c += scale(square, 255 - (c >> 24));
                }
                if grid_across[x as usize] || grid_down[y] {
                    c = mixed(c, 0xFF80_8080, 90);
                }
                *p = c;
            }
        });
        true
    }

    /// Puts it onto the window, with round corners. Everything counts real pixels here.
    pub fn show(&self, c: &mut Canvas, x: i32, y: i32, radius: f32, page: Color) {
        let page = solid(page);
        for row in 0..self.h.min((c.h - y).max(0) as usize) {
            let line = c.line(y + row as i32);
            let (from, to) = (x as usize, (x as usize + self.w).min(line.len()));
            line[from..to].copy_from_slice(&self.px[row * self.w..][..to - from]);
            let end = (row as f32 + 0.5).min(self.h as f32 - row as f32 - 0.5);
            if end >= radius {
                continue;
            }
            for i in 0..radius.ceil() as usize {
                let off = (radius - i as f32 - 0.5).hypot(radius - end) - radius;
                let much = ((off + 0.5).clamp(0.0, 1.0) * 255.0) as u32;
                for at in [from + i, from + self.w - 1 - i] {
                    if at < to {
                        line[at] = mixed(line[at], page, much);
                    }
                }
            }
        }
    }

    /// The moving line around what is chosen.
    pub fn ants(&self, c: &mut Canvas, (left, top): (i32, i32), edges: &[Edge], aim: Aim, phase: i32) {
        let place = |x: i32, y: i32| {
            let (x, y) = aim.to_screen((x as f32, y as f32));
            (x.round() as i32, y.round() as i32)
        };
        let (w, h) = (self.w as i32, self.h as i32);
        let colour = |at: i32| if at >> 2 & 1 == 0 { 0xFF00_0000 } else { 0xFFFF_FFFF };
        for (x0, y0, x1, y1) in edges {
            let ((x0, y0), (x1, y1)) = (place(*x0, *y0), place(*x1, *y1));
            if y0 == y1 && (0..h).contains(&y0) {
                let line = c.line(top + y0);
                (x0.max(0)..(x1 + 1).min(w)).for_each(|x| line[(left + x) as usize] = colour(x + y0 + phase));
            } else if x0 == x1 && (0..w).contains(&x0) {
                (y0.max(0)..(y1 + 1).min(h)).for_each(|y| c.line(top + y)[(left + x0) as usize] = colour(x0 + y + phase));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Picture {
        let px: Vec<u32> = (0..100 * 60).map(|i| 0xFF00_0000 | (i as u32).wrapping_mul(0x9E37_79B1) >> 8).collect();
        Picture::from_pixels(100, 60, &px, "")
    }

    #[test]
    fn large_pixels_are_exact() {
        let mut picture = picture();
        for zoom in [1.0, 2.0, 5.0, 16.0] {
            let mut stage = Stage::default();
            let aim = Aim { zoom, left: 10.0, top: 5.0 };
            assert!(stage.draw(&mut picture, (300, 200), aim, false, 0));
            for (x, y) in [(0, 0), (37, 21), (89, 54), (150, 99)] {
                let (px, py) = aim.to_picture((x as f32 + 0.5, y as f32 + 0.5));
                let wanted = if picture.whole().has(px.floor() as i32, py.floor() as i32) { picture.colour_at(px as i32, py as i32) } else { solid(behind()) };
                assert_eq!(stage.px[y * 300 + x], wanted, "{zoom} at {x}, {y}");
            }
            assert!(!stage.draw(&mut picture, (300, 200), aim, false, 0), "nothing new to draw");
        }
    }

    #[test]
    fn changed_parts_look_like_everything_drawn_anew() {
        for zoom in [0.3, 0.77, 1.0, 1.5, 7.3, 12.0] {
            let mut picture = picture();
            let aim = Aim { zoom, left: 0.0, top: 0.0 }.held((100, 60), (240.0, 160.0));
            let mut stage = Stage::default();
            stage.draw(&mut picture, (240, 160), aim, true, 0);
            let part = Area::new(3, 2, 12, 9);
            picture.state.plane().edit(part, |_, _, row| row.fill(0x8000_FF00));
            picture.touch(part);
            assert!(stage.draw(&mut picture, (240, 160), aim, true, 0));
            let mut fresh = Stage::default();
            fresh.draw(&mut picture, (240, 160), aim, true, 0);
            assert!(stage.px == fresh.px, "{zoom}");
        }
    }

    #[test]
    fn zooming_keeps_the_place_under_the_mouse() {
        let aim = Aim { zoom: 2.0, left: 30.0, top: 40.0 };
        let new = aim.zoomed(3.7, (100.0, 50.0));
        let (a, b) = (aim.to_picture((100.0, 50.0)), new.to_picture((100.0, 50.0)));
        assert!((a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3);
        let fit = Aim::fitting((4000, 1000), (1048.0, 848.0), 1.0);
        assert!((fit.zoom - 0.25).abs() < 1e-4 && fit.to_screen((2000.0, 500.0)).0 == 524.0);
        assert_eq!(Aim { zoom: 1.0, left: 5000.0, top: 0.0 }.held((2000, 2000), (1000.0, 1000.0)).left, 1500.0);
    }

    #[test]
    #[ignore]
    fn speed() {
        let mut picture = Picture::blank(3840, 2160, 0xFF33_66AA);
        for (name, zoom) in [("a third", 0.33), ("full", 1.0), ("three times", 3.0)] {
            let mut stage = Stage::default();
            picture.touch_all();
            let started = std::time::Instant::now();
            stage.draw(&mut picture, (2200, 1300), Aim { zoom, left: 0.0, top: 0.0 }, true, 0);
            let first = started.elapsed();
            let started = std::time::Instant::now();
            for i in 0..100 {
                let part = Area::new(500 + i, 500, 540 + i, 540);
                picture.state.plane().edit(part, |_, _, row| row.fill(0xFF00_FF00));
                picture.touch(part);
                stage.draw(&mut picture, (2200, 1300), Aim { zoom, left: 0.0, top: 0.0 }, true, 0);
            }
            println!("{name}: first {first:?}, a dab {:?}", started.elapsed() / 100);
            let started = std::time::Instant::now();
            (0..20).for_each(|i| _ = stage.draw(&mut picture, (2200, 1300), Aim { zoom, left: i as f32, top: 0.0 }, true, 0));
            println!("{name}: moving {:?}", started.elapsed() / 20);
        }
    }
}
