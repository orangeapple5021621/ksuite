//! Draws a picture of any size at any zoom, on several cores.

use crate::place::Spot;

/// A picture at one size. Its pixels have the alpha multiplied in.
pub struct Level {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

/// The part of a window that is drawn on, in real pixels.
#[derive(Clone, Copy)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

const LANES: u32 = 0x00FF_00FF;

fn mix(a: u32, b: u32, part: u32) -> u32 {
    let join = |a: u32, b: u32| (a * (256 - part) + b * part) >> 8 & LANES;
    join(a & LANES, b & LANES) | join(a >> 8 & LANES, b >> 8 & LANES) << 8
}

/// `part` of 256 of a pixel over another one.
fn over(below: u32, p: u32, part: u32) -> u32 {
    let p = if part == 256 { p } else { mix(0, p, part) };
    let left = 256 - (p >> 24) - (p >> 31);
    p + mix(0, below, left)
}

/// Starting a thread costs more than a small picture does.
fn threads(pixels: usize) -> usize {
    const WORTH: usize = 400_000;
    if pixels < WORTH * 2 {
        return 1;
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (cores / 2).clamp(1, 8).min(pixels / WORTH)
}

/// Calls `line` with each row and its number, on several threads.
fn in_rows(rows: &mut [&mut [u32]], line: impl Fn(usize, &mut [u32]) + Sync) {
    let count = rows.len();
    let wide = rows.first().map_or(0, |row| row.len());
    let each = count.div_ceil(threads(count * wide)).max(1);
    std::thread::scope(|scope| {
        for (n, part) in rows.chunks_mut(each).enumerate() {
            let line = &line;
            let mut work = move || part.iter_mut().enumerate().for_each(|(i, row)| line(n * each + i, row));
            if count <= each { work() } else { _ = scope.spawn(work) }
        }
    });
}

fn split(px: &mut [u32], wide: usize) -> Vec<&mut [u32]> {
    px.chunks_mut(wide.max(1)).collect()
}

impl Level {
    /// From pixels whose alpha is not multiplied in yet.
    pub fn new(w: usize, h: usize, mut px: Vec<u32>) -> Self {
        in_rows(&mut split(&mut px, w), |_, row| {
            for p in row.iter_mut().filter(|p| **p >> 24 != 255) {
                let alpha = *p >> 24;
                let times = |lanes: u32| {
                    let sum = lanes * alpha + 0x0080_0080;
                    (sum + (sum >> 8 & LANES)) >> 8 & LANES
                };
                *p = times(*p & LANES) | times(*p >> 8 & 0xFF) << 8 | alpha << 24;
            }
        });
        Self { w, h, px }
    }

    pub fn is_clear(&self) -> bool {
        self.px.iter().any(|p| p >> 24 != 255)
    }

    /// Half as large.
    fn half(&self) -> Self {
        let (w, h) = (self.w.div_ceil(2), self.h.div_ceil(2));
        let mut px = vec![0; w * h];
        in_rows(&mut split(&mut px, w), |y, row| {
            let above = &self.px[y * 2 * self.w..][..self.w];
            let below = &self.px[(y * 2 + 1).min(self.h - 1) * self.w..][..self.w];
            for (x, p) in row.iter_mut().enumerate() {
                let (left, right) = (x * 2, (x * 2 + 1).min(self.w - 1));
                let four = [above[left], above[right], below[left], below[right]];
                let sum = |shift: u32| four.iter().map(|p| p >> shift & LANES).sum::<u32>() + 0x0002_0002 >> 2 & LANES;
                *p = sum(0) | sum(8) << 8;
            }
        });
        Self { w, h, px }
    }

    /// Clockwise by a quarter.
    pub fn turned(&self) -> Self {
        let (w, h) = (self.h, self.w);
        let mut px = vec![0; w * h];
        in_rows(&mut split(&mut px, w), |y, row| row.iter_mut().enumerate().for_each(|(x, p)| *p = self.px[(self.h - 1 - x) * self.w + y]));
        Self { w, h, px }
    }
}

/// The picture, and smaller and smaller ones to draw it from when it is seen from afar.
pub fn levels(whole: Level) -> Vec<Level> {
    const LEAST: usize = 64;
    let mut all = vec![whole];
    while all.last().is_some_and(|last| last.w.max(last.h) > LEAST) {
        all.push(all.last().unwrap().half());
    }
    all
}

/// What lies behind a see-through picture.
fn squares(x: i32, y: i32, dark: bool) -> u32 {
    let is_even = (x >> 3 ^ y >> 3) & 1 == 0;
    match (dark, is_even) {
        (true, true) => 0xFF2A_2A2D,
        (true, false) => 0xFF20_2022,
        (false, true) => 0xFFFF_FFFF,
        (false, false) => 0xFFE4_E4E8,
    }
}

pub struct Look {
    pub opacity: f32,
    /// It has see-through parts, which show squares.
    pub is_clear: bool,
    pub is_dark: bool,
}

/// Draws the picture into the rows of a window.
pub fn draw(rows: &mut [&mut [u32]], area: Area, levels: &[Level], spot: Spot, look: &Look) {
    let whole = &levels[0];
    let (w, h) = (whole.w as f32 * spot.zoom, whole.h as f32 * spot.zoom);
    // On whole pixels, so that nothing blurs that does not have to.
    let left = (area.x as f32 + area.w as f32 / 2.0 + spot.x - w / 2.0).round();
    let top = (area.y as f32 + area.h as f32 / 2.0 + spot.y - h / 2.0).round();
    let level = levels.iter().take_while(|level| level.w as f32 >= w * 0.999).last().unwrap_or(whole);
    let (across, down) = (level.w as f32 / w, level.h as f32 / h);
    let x0 = area.x.max(left as i32).max(0);
    let x1 = (area.x + area.w).min((left + w).ceil() as i32).min(rows.first().map_or(0, |row| row.len()) as i32);
    let y0 = area.y.max(top as i32).max(0);
    let y1 = (area.y + area.h).min((top + h).ceil() as i32).min(rows.len() as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let part = (look.opacity.clamp(0.0, 1.0) * 256.0 + 0.5) as u32;
    // Large pixels are what one wants to see from here on.
    let is_square = across <= 0.25;
    let columns: Vec<(usize, u32)> = (x0..x1).map(|x| at(x as f32 - left, across, level.w, is_square)).collect();
    in_rows(&mut rows[y0 as usize..y1 as usize], |n, row| {
        let y = y0 + n as i32;
        let (upper, share) = at(y as f32 - top, down, level.h, is_square);
        let above = &level.px[upper * level.w..][..level.w];
        let below = &level.px[(upper + 1).min(level.h - 1) * level.w..][..level.w];
        for ((p, x), &(from, right)) in row[x0 as usize..x1 as usize].iter_mut().zip(x0..).zip(&columns) {
            let next = (from + 1).min(level.w - 1);
            let mut new = if right | share == 0 { above[from] } else { mix(mix(above[from], above[next], right), mix(below[from], below[next], right), share) };
            if look.is_clear && new >> 24 != 255 {
                new = over(squares(x, y, look.is_dark), new, 256);
            }
            *p = if part == 256 { new } else { over(*p, new, part) };
        }
    });
}

/// The pixel that lies there, and how much of the next one comes into it.
fn at(from: f32, step: f32, most: usize, is_square: bool) -> (usize, u32) {
    if is_square {
        return ((((from + 0.5) * step) as usize).min(most - 1), 0);
    }
    let place = ((from + 0.5) * step - 0.5).clamp(0.0, (most - 1) as f32);
    (place as usize, (place.fract() * 256.0) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(w: usize, h: usize) -> Level {
        Level::new(w, h, (0..w * h).map(|i| 0xFF00_0000 | ((i % w * 255 / w) as u32) << 16 | (i / w * 255 / h) as u32).collect())
    }

    fn drawn(level: Level, (w, h): (usize, usize), spot: Spot) -> Vec<u32> {
        let mut px = vec![0xFF00_FF00; w * h];
        let is_clear = level.is_clear();
        draw(&mut split(&mut px, w), Area { x: 0, y: 0, w: w as i32, h: h as i32 }, &levels(level), spot, &Look { opacity: 1.0, is_clear, is_dark: true });
        px
    }

    const MIDDLE: Spot = Spot { x: 0.0, y: 0.0, zoom: 1.0 };

    #[test]
    fn at_full_size_every_pixel_is_its_own() {
        let whole = chart(200, 100);
        let px = whole.px.clone();
        assert_eq!(drawn(whole, (200, 100), MIDDLE), px);
    }

    #[test]
    fn smaller_ones_look_the_same() {
        let px = drawn(chart(1000, 600), (100, 60), Spot { zoom: 0.1, ..MIDDLE });
        for (x, y) in [(0, 0), (99, 0), (50, 30), (99, 59)] {
            let p = px[y * 100 + x];
            let off = ((p >> 16 & 255) as i32 - (x * 255 / 100) as i32, (p & 255) as i32 - (y * 255 / 60) as i32);
            assert!(off.0.abs() <= 3 && off.1.abs() <= 4 && p >> 8 & 255 == 0, "{x} {y} is {p:x}");
        }
    }

    #[test]
    fn it_stays_in_its_area_and_stops_at_its_edges() {
        let px = drawn(chart(10, 10), (30, 30), MIDDLE);
        assert_eq!(px.iter().filter(|p| **p != 0xFF00_FF00).count(), 100);
        let mut px = vec![0; 40 * 40];
        draw(&mut split(&mut px, 40), Area { x: 5, y: 6, w: 20, h: 10 }, &levels(chart(300, 300)), Spot { x: 33.0, y: -21.0, zoom: 7.3 }, &Look { opacity: 0.5, is_clear: false, is_dark: false });
        assert!((0..1600).all(|i| (px[i] != 0) == ((5..25).contains(&(i % 40)) && (6..16).contains(&(i / 40)))));
    }

    #[test]
    fn see_through_parts_show_squares() {
        let px = drawn(Level::new(16, 16, vec![0x00FF_FFFF; 256]), (16, 16), MIDDLE);
        assert_eq!((px[0], px[8], px[8 * 16]), (0xFF2A_2A2D, 0xFF20_2022, 0xFF20_2022));
        assert_eq!(Level::new(1, 1, vec![0x80FF_8000]).px[0], 0x8080_4000);
        assert_eq!(over(0xFF00_00FF, 0xFF12_3456, 256), 0xFF12_3456);
    }

    #[test]
    fn four_quarters_are_a_whole_turn() {
        let whole = chart(7, 5);
        let once = whole.turned();
        assert_eq!((once.w, once.h, once.px[4]), (5, 7, whole.px[0]), "what was top left is top right");
        assert_eq!(once.turned().turned().turned().px, whole.px);
    }

    /// `cargo test --profile fast -p kview cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn cost() {
        let start = std::time::Instant::now();
        let all = levels(chart(6000, 4000));
        println!("levels of 24 million pixels: {:?}", start.elapsed());
        let mut px = vec![0; 2560 * 1440];
        for zoom in [0.3, 0.36, 1.0, 1.7] {
            let start = std::time::Instant::now();
            draw(&mut split(&mut px, 2560), Area { x: 0, y: 0, w: 2560, h: 1440 }, &all, Spot { zoom, ..MIDDLE }, &Look { opacity: 1.0, is_clear: false, is_dark: true });
            println!("drawn at {zoom}: {:?}", start.elapsed());
        }
    }
}
