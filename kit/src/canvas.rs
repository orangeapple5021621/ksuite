//! A premultiplied BGRA bitmap with anti-aliased shapes.

use crate::scale;
use std::f32::consts::PI;
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::*;

#[derive(Clone, Copy, PartialEq)]
pub struct Color {
    pub rgb: u32,
    pub a: u8,
}

pub const fn rgb(rgb: u32) -> Color {
    Color { rgb, a: 255 }
}

pub const fn rgba(rgb: u32, a: u8) -> Color {
    Color { rgb, a }
}

impl Color {
    pub fn fade(self, by: f32) -> Self {
        Self { a: (self.a as f32 * by.clamp(0.0, 1.0) + 0.5) as u8, ..self }
    }

    /// A colour between this one and `other`.
    pub fn towards(self, other: Self, part: f32) -> Self {
        let part = part.clamp(0.0, 1.0);
        let mix = |from: u32, to: u32| (from as f32 + (to as f32 - from as f32) * part + 0.5) as u32;
        let rgb = [16, 8, 0].iter().fold(0, |rgb, shift| rgb | mix(self.rgb >> shift & 255, other.rgb >> shift & 255) << shift);
        Self { rgb, a: mix(self.a as u32, other.a as u32) as u8 }
    }

    /// The pixel that this colour is with `by` of it left.
    pub fn premultiply(self, by: f32) -> u32 {
        self.fade(by).premultiplied()
    }

    fn premultiplied(self) -> u32 {
        scale(self.rgb | 0xFF00_0000, self.a as u32)
    }
}

/// Multiplies all four channels by `a / 255`.
#[inline(always)]
fn scale(c: u32, a: u32) -> u32 {
    let rb = (c & 0x00FF_00FF) * a + 0x0080_0080;
    let ag = ((c >> 8) & 0x00FF_00FF) * a + 0x0080_0080;
    (((rb + ((rb >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF) | ((ag + ((ag >> 8) & 0x00FF_00FF)) & 0xFF00_FF00)
}

#[inline(always)]
fn over(dst: &mut u32, src: u32) {
    *dst = add(src, scale(*dst, 255 - (src >> 24)));
}

/// Paints a line of pixels over another. Doing it in one go lets the processor take eight at a time.
#[inline(always)]
fn over_all(row: &mut [u32], line: &[u32]) {
    row.iter_mut().zip(line).for_each(|(p, src)| over(p, *src));
}

/// Adds all four channels, stopping at 255 instead of spilling into the next one.
#[inline(always)]
fn add(a: u32, b: u32) -> u32 {
    let join = |a: u32, b: u32| {
        let sum = (a & 0x00FF_00FF) + (b & 0x00FF_00FF);
        (sum | ((sum >> 8) & 0x0001_0001) * 255) & 0x00FF_00FF
    };
    join(a, b) | join(a >> 8, b >> 8) << 8
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn around(cx: f32, cy: f32, w: f32, h: f32) -> Self {
        Self { x: cx - w / 2.0, y: cy - h / 2.0, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn inset(&self, by: f32) -> Self {
        Self { x: self.x + by, y: self.y + by, w: self.w - by * 2.0, h: self.h - by * 2.0 }
    }

    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// A square picture with an optional soft shadow made from its own outline.
#[derive(Clone, PartialEq)]
pub struct Sprite {
    pub size: usize,
    pub px: Vec<u32>,
    pub shadow: Vec<u8>,
}

impl Sprite {
    pub fn new(size: usize, px: Vec<u32>) -> Self {
        Self { size, px, shadow: Vec::new() }
    }

    /// Blurs the outline into a half-size shadow mask with a quarter-size margin all round.
    pub fn with_shadow(mut self) -> Self {
        let half = self.size / 2;
        let (margin, side) = (half / 2, half * 2);
        let mut mask = vec![0u8; side * side];
        for y in 0..half {
            for x in 0..half {
                mask[(y + margin) * side + x + margin] = (self.px[y * 2 * self.size + x * 2] >> 24) as u8;
            }
        }
        for _ in 0..3 {
            mask = blur(&blur(&mask, side, 1, side), side, side, 1);
        }
        self.shadow = mask;
        self
    }
}

/// One box-blur pass along `step`; `across` walks from line to line.
fn blur(src: &[u8], side: usize, step: usize, across: usize) -> Vec<u8> {
    const R: usize = 3;
    let mut out = vec![0u8; src.len()];
    for line in 0..side {
        let start = line * across;
        for i in 0..side {
            let (from, to) = (i.saturating_sub(R), (i + R).min(side - 1));
            let sum: u32 = (from..=to).map(|j| src[start + j * step] as u32).sum();
            out[start + i * step] = (sum / (2 * R as u32 + 1)) as u8;
        }
    }
    out
}

/// Everything is drawn in the measures of a screen at 100 %; `scale` turns them into real pixels.
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    #[cfg(windows)]
    pub dc: HDC,
    pub scale: f32,
    /// The size in real pixels.
    real: (i32, i32),
    #[cfg(windows)]
    bitmap: HBITMAP,
    /// What `px` points into.
    #[cfg(not(windows))]
    paper: Box<[u32]>,
    px: *mut u32,
    /// Room around the picture for the shadow of a window that is moving.
    pub margin: i32,
    clip: (i32, i32, i32, i32),
}

impl Canvas {
    /// A picture at the scale of the window whose turn it is.
    pub fn new(w: i32, h: i32) -> Self {
        let scale = scale::now();
        let real = |long: i32| (long as f32 * scale).round() as i32;
        let mut canvas = Self::with_margin(real(w), real(h), 0, scale);
        (canvas.w, canvas.h) = (w.max(1), h.max(1));
        canvas
    }

    /// A picture for those who count in real pixels.
    pub fn exact(w: i32, h: i32) -> Self {
        Self::with_margin(w, h, 0, 1.0)
    }

    /// A picture of `w` times `h` real pixels.
    #[cfg(not(windows))]
    pub fn with_margin(w: i32, h: i32, margin: i32, scale: f32) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        let (wide, tall) = (w + margin * 2, h + margin * 2);
        let mut paper = vec![0; (wide * tall) as usize].into_boxed_slice();
        let px = unsafe { paper.as_mut_ptr().add((margin * wide + margin) as usize) };
        let counted = |long: i32| (long as f32 / scale).ceil() as i32;
        Self { w: counted(w), h: counted(h), scale, real: (w, h), paper, px, margin, clip: (0, 0, w, h) }
    }

    /// A picture of `w` times `h` real pixels.
    #[cfg(windows)]
    pub fn with_margin(w: i32, h: i32, margin: i32, scale: f32) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        let (wide, tall) = (w + margin * 2, h + margin * 2);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide,
                biHeight: -tall,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = std::ptr::null_mut();
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut px, None, 0)
                .expect("out of memory for a window bitmap");
            SelectObject(dc, bitmap.into());
            let px = (px as *mut u32).add((margin * wide + margin) as usize);
            let counted = |long: i32| (long as f32 / scale).ceil() as i32;
            Self { w: counted(w), h: counted(h), dc, scale, real: (w, h), bitmap, px, margin, clip: (0, 0, w, h) }
        }
    }

    /// The size in real pixels.
    pub fn real_size(&self) -> (i32, i32) {
        self.real
    }

    /// Lets `draw` count in real pixels, for grids and pictures that must not be stretched.
    pub fn exactly<T>(&mut self, draw: impl FnOnce(&mut Self) -> T) -> T {
        let before = (self.w, self.h, self.scale);
        (self.w, self.h, self.scale) = (self.real.0, self.real.1, 1.0);
        let result = draw(self);
        (self.w, self.h, self.scale) = before;
        result
    }

    /// Where something is in real pixels. What ends on a whole pixel at 100 % does so at every
    /// scale, so that edges stay sharp.
    pub fn grow(&self, r: Rect) -> Rect {
        if self.scale == 1.0 {
            return r;
        }
        let (x, y) = (self.spot(r.x), self.spot(r.y));
        let long = |from: f32, long: f32, start: f32| if long == 1.0 || long == 2.0 { self.line_width(long) } else { self.spot(from + long) - start };
        Rect { x, y, w: long(r.x, r.w, x), h: long(r.y, r.h, y) }
    }

    /// The same place on whole pixels, so that a picture of just that size stays sharp.
    pub fn settled(&self, r: Rect) -> Rect {
        let [x, y] = [r.x, r.y].map(|at| (at * self.scale).round() / self.scale);
        Rect { x, y, ..r }
    }

    fn spot(&self, at: f32) -> f32 {
        let real = at * self.scale;
        if at.fract() == 0.0 { real.round() } else { real }
    }

    /// Lines are as thick as whole pixels allow, but never thicker than they should be.
    fn line_width(&self, width: f32) -> f32 {
        if width.fract() == 0.0 { (width * self.scale).floor().max(1.0) } else { width * self.scale }
    }

    /// All real pixels, line after line.
    pub fn pixels(&self) -> &[u32] {
        assert_eq!(self.margin, 0);
        unsafe { std::slice::from_raw_parts(self.px, (self.real.0 * self.real.1) as usize) }
    }

    pub fn pixels_mut(&mut self) -> &mut [u32] {
        assert_eq!(self.margin, 0);
        unsafe { std::slice::from_raw_parts_mut(self.px, (self.real.0 * self.real.1) as usize) }
    }

    /// One line of real pixels, for those who paint every one themselves.
    pub fn line(&mut self, y: i32) -> &mut [u32] {
        assert!(y >= 0 && y < self.real.1);
        self.row(y)
    }

    /// All lines of real pixels at once, for several threads to paint.
    pub fn rows(&mut self) -> Vec<&mut [u32]> {
        let wide = (self.real.0 + self.margin * 2) as usize;
        // No two of them share a pixel.
        (0..self.real.1 as usize).map(|y| unsafe { std::slice::from_raw_parts_mut(self.px.add(y * wide), self.real.0 as usize) }).collect()
    }

    fn row(&mut self, y: i32) -> &mut [u32] {
        debug_assert!(y >= 0 && y < self.real.1);
        let below = y as usize * (self.real.0 + self.margin * 2) as usize;
        unsafe { std::slice::from_raw_parts_mut(self.px.add(below), self.real.0 as usize) }
    }

    pub fn clear(&mut self, color: Color) {
        let value = color.premultiplied();
        (0..self.real.1).for_each(|y| self.row(y).fill(value));
    }

    /// Limits drawing to `area` while `draw` runs.
    pub fn clipped(&mut self, area: Rect, draw: impl FnOnce(&mut Self)) {
        let before = self.clip;
        self.clip = self.visible(self.grow(area));
        draw(self);
        self.clip = before;
    }

    /// Whole pixels touched by `area`, which is real, inside the clip.
    fn visible(&self, area: Rect) -> (i32, i32, i32, i32) {
        (
            (area.x.floor() as i32).max(self.clip.0),
            (area.y.floor() as i32).max(self.clip.1),
            (area.right().ceil() as i32).min(self.clip.2),
            (area.bottom().ceil() as i32).min(self.clip.3),
        )
    }

    /// Paints `color` wherever `coverage(x, y)` at the centre of a real pixel is above zero.
    fn shape(&mut self, area: Rect, color: Color, coverage: impl Fn(f32, f32) -> f32) {
        let (x0, y0, x1, y1) = self.visible(area);
        if x0 >= x1 {
            return;
        }
        let src = color.premultiplied();
        let mut line = vec![0; (x1 - x0) as usize];
        for y in y0..y1 {
            for (paint, x) in line.iter_mut().zip(x0..x1) {
                let c = coverage(x as f32 + 0.5, y as f32 + 0.5);
                *paint = if c > 0.003 { scale(src, (c.min(1.0) * 255.0 + 0.5) as i32 as u32) } else { 0 };
            }
            over_all(&mut self.row(y)[x0 as usize..x1 as usize], &line);
        }
    }

    pub fn fill(&mut self, r: Rect, radius: f32, color: Color) {
        let (r, radius) = (self.grow(r), radius * self.scale);
        let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        if color.a == 0 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let (x0, y0, x1, y1) = self.visible(r);
        let src = color.premultiplied();
        // Away from the rounded ends every pixel in a row has the same coverage.
        let ends = between(r.x + radius + 1.0, r.right() - radius - 1.0);
        // Between the corners only the two outermost pixels differ.
        let (straight, middle) = (between(r.y + radius + 1.0, r.bottom() - radius - 1.0), between(r.x + 1.0, r.right() - 1.0));
        for y in y0..y1 {
            let cy = y as f32 + 0.5;
            let (flat0, flat1) = if straight.contains(&y) { (middle.start, middle.end) } else { (ends.start, ends.end) };
            let vertical = (cy - r.y + 0.5).min(r.bottom() - cy + 0.5).clamp(0.0, 1.0);
            let row = self.row(y);
            let mut x = x0;
            while x < x1 {
                if x >= flat0 && x < flat1 {
                    let value = scale(src, (vertical * 255.0 + 0.5) as u32);
                    let end = flat1.min(x1);
                    let flat = &mut row[x as usize..end as usize];
                    if value >> 24 == 255 {
                        flat.fill(value);
                    } else {
                        flat.iter_mut().for_each(|p| over(p, value));
                    }
                    x = end;
                    continue;
                }
                let c = (0.5 - round_rect(r, radius, x as f32 + 0.5, cy)).clamp(0.0, 1.0);
                if c > 0.0 {
                    over(&mut row[x as usize], scale(src, (c * 255.0 + 0.5) as u32));
                }
                x += 1;
            }
        }
    }

    /// Fills `area` from left to right with lines of one real pixel. `line` gets how far one is from
    /// the left edge, and gives where it begins, how long it is, and its colour.
    pub fn lines(&mut self, area: Rect, line: impl Fn(f32) -> (f32, f32, Color)) {
        let (real, scale) = (self.grow(area), self.scale);
        self.exactly(|c| {
            for i in 0..real.w as i32 {
                let (top, long, color) = line(i as f32 / scale);
                c.fill(Rect::new(real.x + i as f32, top * scale, 1.0, long * scale), 0.0, color);
            }
        });
    }

    pub fn stroke(&mut self, r: Rect, radius: f32, width: f32, color: Color) {
        let (r, radius, width) = (self.grow(r), radius * self.scale, self.line_width(width));
        let half = width / 2.0;
        let line = |x: f32, y: f32| 0.5 - ((round_rect(r, radius, x, y) + half).abs() - half);
        // Four corners and the thin edges between them; the inside of a large outline has nothing to draw.
        let (band, thin) = (radius.max(width).ceil() + 1.0, width.ceil() + 1.0);
        if band * 2.0 >= r.w.min(r.h) {
            return self.shape(r, color, line);
        }
        let (top, bottom) = ((r.y + band).floor(), (r.bottom() - band).floor());
        let (left, right) = ((r.x + band).floor(), (r.right() - band).floor());
        let (upper, lower) = ((r.y + thin).ceil(), (r.bottom() - thin).floor());
        let (inner, outer) = ((r.x + thin).ceil(), (r.right() - thin).floor());
        for (x0, y0, x1, y1) in [
            (r.x, r.y, left, top),
            (left, r.y, right, upper),
            (right, r.y, r.right(), top),
            (r.x, top, inner, bottom),
            (outer, top, r.right(), bottom),
            (r.x, bottom, left, r.bottom()),
            (left, lower, right, r.bottom()),
            (right, bottom, r.right(), r.bottom()),
        ] {
            self.shape(Rect::new(x0, y0, x1 - x0, y1 - y0), color, line);
        }
    }

    pub fn shadow(&mut self, r: Rect, radius: f32, spread: f32, color: Color) {
        let (r, radius, spread) = (self.grow(r), radius * self.scale, spread * self.scale);
        let coverage = |x: f32, y: f32| {
            let t = (0.5 - round_rect(r, radius, x, y) / (spread * 2.0)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        // Beyond the corners a shadow only changes in one direction, so one row and one value per row do.
        let corner = radius.max(spread);
        let (flat_x, flat_y) = (between(r.x + corner, r.right() - corner), between(r.y + corner, r.bottom() - corner));
        if flat_x.is_empty() || flat_y.is_empty() {
            return self.shape(r.inset(-spread), color, coverage);
        }
        let (x0, y0, x1, y1) = self.visible(r.inset(-spread));
        if x0 >= x1 {
            return;
        }
        let (cx, cy) = r.centre();
        let src = color.premultiplied();
        let paint = |c: f32| if c > 0.003 { scale(src, (c.min(1.0) * 255.0 + 0.5) as i32 as u32) } else { 0 };
        let across = |line: &mut [u32], from: i32, y: f32| {
            line.iter_mut().zip(from..).for_each(|(p, x)| *p = paint(coverage(x as f32 + 0.5, y)));
        };
        let mut middle = vec![0; (x1 - x0) as usize];
        across(&mut middle, x0, cy);
        let mut line = middle.clone();
        let (flat0, flat1) = (flat_x.start.clamp(x0, x1), flat_x.end.clamp(x0, x1));
        for y in y0..y1 {
            let row = &mut self.row(y)[x0 as usize..x1 as usize];
            if flat_y.contains(&y) {
                over_all(row, &middle);
                continue;
            }
            let y = y as f32 + 0.5;
            let (left, rest) = line.split_at_mut((flat0 - x0) as usize);
            let (flat, right) = rest.split_at_mut((flat1 - flat0) as usize);
            across(left, x0, y);
            flat.fill(paint(coverage(cx, y)));
            across(right, flat1, y);
            over_all(row, &line);
        }
    }

    /// Part of a ring with round ends, clockwise from the top. `turn` is 0 to 1.
    pub fn ring(&mut self, cx: f32, cy: f32, radius: f32, width: f32, turn: f32, color: Color) {
        let [cx, cy, radius, width] = [cx, cy, radius, width].map(|long| long * self.scale);
        let half = width / 2.0;
        let sweep = turn.clamp(0.0, 1.0) * PI;
        let area = Rect::around(cx, cy, (radius + width) * 2.0, (radius + width) * 2.0);
        let (sin_mid, cos_mid) = sweep.sin_cos();
        let (inner, outer) = ((radius - half - 1.0).max(0.0), radius + half + 1.0);
        self.shape(area, color, |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let square = dx * dx + dy * dy;
            if square < inner * inner || square > outer * outer {
                return 0.0;
            }
            // Mirror around the middle of the arc, then measure to the nearer end.
            let along = dx * sin_mid - dy * cos_mid;
            let side = (dx * cos_mid + dy * sin_mid).abs();
            let length = square.sqrt();
            let distance = if side.atan2(along) <= sweep {
                (length - radius).abs()
            } else {
                let (dx, dy) = (side - radius * sin_mid, along - radius * cos_mid);
                (dx * dx + dy * dy).sqrt()
            };
            0.5 - (distance - half)
        });
    }

    /// A smooth line through evenly spaced `values` (0 to 1) with a fading fill below it.
    pub fn graph(&mut self, r: Rect, values: &[f32], width: f32, color: Color) {
        if values.len() < 2 {
            return;
        }
        let (r, width) = (self.grow(r), width * self.scale);
        let (x0, y0, x1, y1) = self.visible(r.inset(-width));
        let step = r.w / (values.len() - 1) as f32;
        let height = |x: f32| {
            let t = ((x - r.x) / step).clamp(0.0, (values.len() - 1) as f32);
            let i = (t as usize).min(values.len() - 2);
            let f = t - i as f32;
            r.bottom() - r.h * (values[i] + (values[i + 1] - values[i]) * f * f * (3.0 - 2.0 * f))
        };
        let (line, half) = (color.premultiplied(), width / 2.0);
        for x in x0..x1 {
            let cx = x as f32 + 0.5;
            let top = height(cx);
            let slope = height(cx + 0.5) - height(cx - 0.5);
            let flatten = 1.0 / (1.0 + slope * slope).sqrt();
            let first = (top - half / flatten - 1.0).max(y0 as f32) as i32;
            for y in first..y1 {
                let below = y as f32 + 0.5 - top;
                let c = (0.5 - (below.abs() * flatten - half)).clamp(0.0, 1.0);
                let fill = if below > 0.0 { 0.20 * (1.0 - below / (r.bottom() - top + 1.0)).max(0.0) } else { 0.0 };
                let a = c + fill * (1.0 - c);
                if a > 0.003 {
                    over(&mut self.row(y)[x as usize], scale(line, (a * 255.0) as u32));
                }
            }
        }
    }

    /// Stamps an 8-bit coverage mask of real pixels at the real pixel `x`, `y`.
    pub fn mask(&mut self, mask: &[u8], w: i32, x: i32, y: i32, color: Color) {
        let h = mask.len() as i32 / w.max(1);
        let src = color.premultiplied();
        let clip = self.clip;
        for my in (clip.1 - y).max(0)..(clip.3 - y).min(h) {
            let from = (clip.0 - x).max(0);
            let to = (clip.2 - x).min(w);
            if from >= to {
                return;
            }
            let covered = &mask[(my * w + from) as usize..(my * w + to) as usize];
            let row = &mut self.row(y + my)[(x + from) as usize..(x + to) as usize];
            for (p, c) in row.iter_mut().zip(covered).filter(|(_, c)| **c > 0) {
                over(p, scale(src, *c as u32));
            }
        }
    }

    /// Like `mask`, with a coverage of its own for the red, green and blue stripe of every pixel.
    pub fn mask_striped(&mut self, mask: &[[u8; 3]], w: i32, x: i32, y: i32, color: Color) {
        let ink = [color.rgb & 255, color.rgb >> 8 & 255, color.rgb >> 16 & 255];
        self.each(mask, w, x, y, |p, [r, g, b]| {
            if (*r | *g | *b) == 0 {
                return;
            }
            let part = [*b, *g, *r].map(|c| c as u32 * color.a as u32 / 255);
            let mix = |i: usize| ((*p >> (i * 8) & 255) * (255 - part[i]) + ink[i] * part[i] + 127) / 255;
            let below = *p >> 24;
            let a = below + (255 - below) * part[0].max(part[1]).max(part[2]) / 255;
            *p = a << 24 | mix(2) << 16 | mix(1) << 8 | mix(0);
        });
    }

    /// Lays ready real pixels over the picture, with their corner at the real pixel `x`, `y`.
    pub fn pixels_over(&mut self, px: &[u32], w: i32, x: i32, y: i32, opacity: f32) {
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        self.each(px, w, x, y, |p, src| over(p, scale(*src, alpha)));
    }

    /// Goes through what is visible of a picture that is `w` wide and lies at `x`, `y`.
    fn each<T>(&mut self, from: &[T], w: i32, x: i32, y: i32, mut paint: impl FnMut(&mut u32, &T)) {
        let (clip, h) = (self.clip, from.len() as i32 / w.max(1));
        let (left, right) = ((clip.0 - x).max(0), (clip.2 - x).min(w));
        if left >= right {
            return;
        }
        for line in (clip.1 - y).max(0)..(clip.3 - y).min(h) {
            let source = &from[(line * w + left) as usize..(line * w + right) as usize];
            let row = &mut self.row(y + line)[(x + left) as usize..(x + right) as usize];
            row.iter_mut().zip(source).for_each(|(p, src)| paint(p, src));
        }
    }

    /// Draws a mask into `r` at any size, for text and glyphs that grow and shrink.
    pub fn mask_scaled(&mut self, mask: &[u8], w: i32, r: Rect, color: Color) {
        let s = self.scale;
        self.mask_stretched(mask, w, Rect::new(r.x * s, r.y * s, r.w * s, r.h * s), color);
    }

    /// The same with `r` in real pixels.
    pub(crate) fn mask_stretched(&mut self, mask: &[u8], w: i32, r: Rect, color: Color) {
        let h = mask.len() as i32 / w.max(1);
        if h == 0 || r.w <= 0.0 {
            return;
        }
        let (across, down) = (w as f32 / r.w, h as f32 / r.h);
        let at = |x: i32, y: i32| {
            if x < 0 || y < 0 || x >= w || y >= h { 0.0 } else { mask[(y * w + x) as usize] as f32 }
        };
        self.shape(r, color, |x, y| {
            let (u, v) = ((x - r.x) * across - 0.5, (y - r.y) * down - 0.5);
            let (ui, vi) = (u.floor(), v.floor());
            let (fu, fv) = (u - ui, v - vi);
            let (ui, vi) = (ui as i32, vi as i32);
            let top = at(ui, vi) * (1.0 - fu) + at(ui + 1, vi) * fu;
            let low = at(ui, vi + 1) * (1.0 - fu) + at(ui + 1, vi + 1) * fu;
            (top * (1.0 - fv) + low * fv) / 255.0
        });
    }

    /// Fits the ready pixels of a square picture into `r`.
    pub fn stretched(&mut self, px: &[u32], size: i32, r: Rect, opacity: f32) {
        let r = self.grow(r);
        self.stamp(px, size as usize, r, r, 0.0, opacity);
    }

    pub fn sprite(&mut self, s: &Sprite, r: Rect, opacity: f32) {
        let r = self.grow(r);
        self.stamp(&s.px, s.size, r, r, 0.0, opacity);
    }

    /// Fits a sprite into `r` after turning it clockwise around its middle by `turn`, in radians.
    pub fn sprite_turned(&mut self, s: &Sprite, r: Rect, turn: f32, opacity: f32) {
        let [x, y, w, h] = [r.x, r.y, r.w, r.h].map(|long| long * self.scale);
        let (r, alpha) = (Rect::new(x, y, w, h), (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32);
        if alpha == 0 || w < 1.0 || h < 1.0 {
            return;
        }
        let ((sin, cos), (cx, cy)) = (turn.sin_cos(), r.centre());
        let (size, middle) = (s.size as i32, s.size as f32 / 2.0 - 0.5);
        let (across, down) = (s.size as f32 / w, s.size as f32 / h);
        let at = |x: i32, y: i32| if (0..size).contains(&x) && (0..size).contains(&y) { s.px[(y * size + x) as usize] } else { 0 };
        // Its corners reach this much farther out when it stands on one of them.
        let reach = (2f32.sqrt() - 1.0) / 2.0;
        let (x0, y0, x1, y1) = self.visible(Rect::new(x - w * reach, y - h * reach, w * (1.0 + reach * 2.0), h * (1.0 + reach * 2.0)));
        let mut line = vec![0; (x1 - x0).max(0) as usize];
        for y in y0..y1 {
            let dy = (y as f32 + 0.5 - cy) * down;
            for (p, x) in line.iter_mut().zip(x0..) {
                let dx = (x as f32 + 0.5 - cx) * across;
                let (u, v) = (dx * cos + dy * sin + middle, dy * cos - dx * sin + middle);
                let (left, top) = (u.floor(), v.floor());
                let (i, j) = (left as i32, top as i32);
                let mixed = blend([at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)], ((u - left) * 256.0) as u32, ((v - top) * 256.0) as u32);
                *p = scale(mixed, alpha);
            }
            over_all(&mut self.row(y)[x0 as usize..x1.max(x0) as usize], &line);
        }
    }

    /// Fills `frame` with the middle of a square picture, behind rounded corners.
    pub fn picture(&mut self, s: &Sprite, frame: Rect, radius: f32, opacity: f32) {
        let (frame, radius) = (self.grow(frame), radius * self.scale);
        let side = frame.w.max(frame.h);
        self.stamp(&s.px, s.size, Rect::around(frame.centre().0, frame.centre().1, side, side), frame, radius, opacity);
    }

    /// Fills `frame` with a picture of any shape that is kept in the middle of a square.
    pub fn cover(&mut self, s: &Sprite, frame: Rect, radius: f32, opacity: f32) {
        let (frame, radius) = (self.grow(frame), radius * self.scale);
        let middle = s.size / 2;
        let share = |at: &dyn Fn(usize) -> usize| (0..s.size).filter(|i| s.px[at(*i)] >> 24 > 0).count().max(1) as f32 / s.size.max(1) as f32;
        let side = (frame.w / share(&|x| middle * s.size + x)).max(frame.h / share(&|y| y * s.size + middle));
        self.stamp(&s.px, s.size, Rect::around(frame.centre().0, frame.centre().1, side, side), frame, radius, opacity);
    }

    fn stamp(&mut self, px: &[u32], size: usize, r: Rect, frame: Rect, radius: f32, opacity: f32) {
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        if alpha == 0 || r.w < 1.0 || px.is_empty() {
            return;
        }
        let ratio = size as f32 / r.w;
        let (x0, y0, x1, y1) = self.visible(frame);
        if x0 >= x1 {
            return;
        }
        let columns: Vec<Between> = (x0..x1).map(|x| Between::new(x, r.x, ratio, size)).collect();
        let ends = between(frame.x + radius + 1.0, frame.right() - radius - 1.0);
        let mut line = vec![0; columns.len()];
        for y in y0..y1 {
            let row = Between::new(y, r.y, ratio, size);
            let (above, below) = (&px[row.from * size..][..size], &px[row.to * size..][..size]);
            for (p, column) in line.iter_mut().zip(&columns) {
                *p = blend([above[column.from], above[column.to], below[column.from], below[column.to]], column.part, row.part);
            }
            if radius > 0.0 {
                for (p, x) in line.iter_mut().zip(x0..x1).filter(|(_, x)| !ends.contains(x)) {
                    let inside = 0.5 - round_rect(frame, radius, x as f32 + 0.5, y as f32 + 0.5);
                    *p = scale(*p, (inside.clamp(0.0, 1.0) * 255.0) as u32);
                }
            }
            if alpha < 255 {
                line.iter_mut().for_each(|p| *p = scale(*p, alpha));
            }
            over_all(&mut self.row(y)[x0 as usize..x1 as usize], &line);
        }
    }

    pub fn sprite_shadow(&mut self, s: &Sprite, r: Rect, drop: f32, color: Color) {
        if s.shadow.is_empty() {
            return;
        }
        let (r, drop) = (self.grow(r), drop * self.scale);
        let area = Rect::new(r.x - r.w / 2.0, r.y - r.h / 2.0 + drop, r.w * 2.0, r.h * 2.0);
        let ratio = s.size as f32 / area.w;
        let src = color.premultiplied();
        let (x0, y0, x1, y1) = self.visible(area);
        if x0 >= x1 {
            return;
        }
        let columns: Vec<Between> = (x0..x1).map(|x| Between::new(x, area.x, ratio, s.size)).collect();
        // A shadow is drawn larger than it is kept, so most rows lie between the same two as the last.
        let mut near = [(usize::MAX, vec![0u32; columns.len()]), (usize::MAX, vec![0u32; columns.len()])];
        let mut line = vec![0; columns.len()];
        for y in y0..y1 {
            let row = Between::new(y, area.y, ratio, s.size);
            if near[1].0 == row.from {
                near.swap(0, 1);
            }
            for ((kept, mixed), wanted) in near.iter_mut().zip([row.from, row.to]) {
                if *kept != wanted {
                    *kept = wanted;
                    let from = &s.shadow[wanted * s.size..][..s.size];
                    let mix = |column: &Between| from[column.from] as u32 * (256 - column.part) + from[column.to] as u32 * column.part;
                    mixed.iter_mut().zip(&columns).for_each(|(m, column)| *m = mix(column));
                }
            }
            for ((p, above), below) in line.iter_mut().zip(&near[0].1).zip(&near[1].1) {
                *p = scale(src, (above * (256 - row.part) + below * row.part + 32_768) >> 16);
            }
            over_all(&mut self.row(y)[x0 as usize..x1 as usize], &line);
        }
    }

    /// Rounds the corners and paints a window's shadow into the margin, `depth` strong.
    pub fn wrap(&mut self, radius: f32, depth: f32) {
        const SOFT: f32 = 38.0;
        const DROP: f32 = 12.0;
        let (m, (w, h), radius) = (self.margin, self.real, radius * self.scale);
        // A blurred box is what the blur does to its width times what it does to its height.
        let rise = |t: f32| {
            let t = (t / SOFT * 0.5 + 0.5).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let soft = |i: i32, long: i32, drop: f32| {
            let at = i as f32 + 0.5 - drop;
            rise(at) * rise(long as f32 - at)
        };
        let across: Vec<f32> = (-m..w + m).map(|x| soft(x, w, 0.0) * depth * 255.0).collect();
        let shade = |x: i32, down: f32| ((across[(x + m) as usize] * down + 0.5) as u32) << 24;
        for y in -m..h + m {
            let down = soft(y, h, DROP);
            let start = (y as isize) * (w + m * 2) as isize - m as isize;
            let row = unsafe { std::slice::from_raw_parts_mut(self.px.offset(start), (w + m * 2) as usize) };
            if (0..h).contains(&y) {
                let (left, rest) = row.split_at_mut(m as usize);
                left.iter_mut().zip(-m..).for_each(|(p, x)| *p = shade(x, down));
                rest[w as usize..].iter_mut().zip(w..).for_each(|(p, x)| *p = shade(x, down));
            } else {
                row.iter_mut().zip(-m..).for_each(|(p, x)| *p = shade(x, down));
            }
        }
        let (all, side) = (Rect::new(0.0, 0.0, w as f32, h as f32), (radius.ceil() as i32).min(w / 2).min(h / 2));
        for y in (0..side).chain(h - side..h) {
            let down = soft(y, h, DROP);
            for x in (0..side).chain(w - side..w) {
                let inside = (0.5 - round_rect(all, radius, x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                let p = &mut self.row(y)[x as usize];
                let window = scale(*p, (inside * 255.0 + 0.5) as u32);
                *p = shade(x, down);
                over(p, window);
            }
        }
    }

    /// All of it with its margin, line after line.
    #[cfg(not(windows))]
    pub(crate) fn whole(&self) -> &[u32] {
        &self.paper
    }

    /// Copies the picture, without its margin, to a window or another picture.
    #[cfg(windows)]
    pub fn show(&self, to: HDC) -> windows::core::Result<()> {
        unsafe { BitBlt(to, 0, 0, self.real.0, self.real.1, Some(self.dc), self.margin, self.margin, SRCCOPY) }
    }

    /// Copies only a part of the picture.
    #[cfg(windows)]
    pub fn show_part(&self, to: HDC, area: Rect) -> windows::core::Result<()> {
        let (x0, y0, x1, y1) = self.visible(self.grow(area));
        unsafe { BitBlt(to, x0, y0, (x1 - x0).max(0), (y1 - y0).max(0), Some(self.dc), x0 + self.margin, y0 + self.margin, SRCCOPY) }
    }

    /// Takes the corners off the whole picture.
    #[cfg(not(windows))]
    pub(crate) fn round_off(&mut self, radius: f32) {
        let (w, h) = self.real;
        let whole = Rect::new(0.0, 0.0, w as f32, h as f32);
        let radius = radius * self.scale;
        let side = (radius.ceil() as i32).min(w / 2).min(h / 2);
        for y in (0..side).chain(h - side..h) {
            for x in (0..side).chain(w - side..w) {
                let seen = 0.5 - round_rect(whole, radius, x as f32 + 0.5, y as f32 + 0.5);
                let p = &mut self.row(y)[x as usize];
                *p = scale(*p, (seen.clamp(0.0, 1.0) * 255.0 + 0.5) as u32);
            }
        }
    }

    /// Lets `draw` count like on a screen of another scale.
    pub fn scaled<T>(&mut self, scale: f32, draw: impl FnOnce(&mut Self) -> T) -> T {
        let before = (self.w, self.h, self.scale);
        let counted = |long: i32| (long as f32 / scale).ceil() as i32;
        (self.w, self.h, self.scale) = (counted(self.real.0), counted(self.real.1), scale);
        let result = scale::at(scale, || draw(self));
        (self.w, self.h, self.scale) = before;
        result
    }

    /// Takes a copy of `area`, to be moved over the new picture later.
    pub fn cut(&mut self, area: Rect) -> Cut {
        let (x0, y0, x1, y1) = self.visible(self.grow(area));
        if x0 >= x1 {
            return Cut { w: 0, from: (0, 0), px: Vec::new() };
        }
        let px = (y0..y1).flat_map(|y| self.row(y)[x0 as usize..x1 as usize].to_vec()).collect();
        Cut { w: (x1 - x0) as usize, from: (x0, y0), px }
    }

    pub fn paste(&mut self, cut: &Cut, x: i32, y: i32, opacity: f32) {
        self.lay(cut, (self.spot(x as f32) as i32, self.spot(y as f32) as i32), opacity);
    }

    /// Lays a copy over the place it was taken from.
    pub fn paste_back(&mut self, cut: &Cut, opacity: f32) {
        self.lay(cut, cut.from, opacity);
    }

    fn lay(&mut self, cut: &Cut, (x, y): (i32, i32), opacity: f32) {
        let (x0, y0, x1, y1) = self.clip;
        let (from, to) = ((x0 - x).max(0), (x1 - x).min(cut.w as i32));
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        if from >= to || alpha == 0 {
            return;
        }
        for (line, y) in cut.px.chunks_exact(cut.w).zip(y..).filter(|(_, y)| (y0..y1).contains(y)) {
            let (row, line) = (&mut self.row(y)[(x + from) as usize..(x + to) as usize], &line[from as usize..to as usize]);
            if alpha == 255 {
                row.copy_from_slice(line);
            } else {
                row.iter_mut().zip(line).for_each(|(p, src)| over(p, scale(*src, alpha)));
            }
        }
    }

    /// Writes a BMP; used by the `--shot` test modes.
    pub fn save(&self, path: &str) -> std::io::Result<()> {
        let (w, h) = self.real;
        let size = (w * h * 4) as u32;
        let mut out = Vec::with_capacity(size as usize + 54);
        out.extend(b"BM");
        for v in [size + 54, 0, 54, 40, w as u32, (-h) as u32, 0x0020_0001, 0, size, 0, 0, 0, 0] {
            out.extend(v.to_le_bytes());
        }
        self.pixels().iter().for_each(|p| out.extend(p.to_le_bytes()));
        std::fs::write(path, out)
    }
}

/// A copy of a part of a canvas.
pub struct Cut {
    w: usize,
    from: (i32, i32),
    px: Vec<u32>,
}

#[cfg(windows)]
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

/// Whole pixels whose centres lie between `from` and `to`.
fn between(from: f32, to: f32) -> std::ops::Range<i32> {
    (from - 0.5).ceil() as i32..(to - 0.5).floor() as i32 + 1
}

/// The two neighbours in a picture that a pixel on the screen lies between.
#[derive(Clone, Copy)]
struct Between {
    from: usize,
    to: usize,
    /// How far along it is, 0 to 256.
    part: u32,
}

impl Between {
    fn new(at: i32, start: f32, ratio: f32, size: usize) -> Self {
        let exact = (at as f32 + 0.5 - start) * ratio - 0.5;
        let whole = exact.floor();
        let inside = |i: i32| i.clamp(0, size as i32 - 1) as usize;
        Self { from: inside(whole as i32), to: inside(whole as i32 + 1), part: ((exact - whole) * 256.0 + 0.5) as u32 }
    }
}

/// Mixes four neighbours, all their channels at once. `right` and `down` go from 0 to 256.
#[inline(always)]
fn blend(around: [u32; 4], right: u32, down: u32) -> u32 {
    const LANES: u64 = 0x00FF_00FF_00FF_00FF;
    let both = (right * down + 128) >> 8;
    let shares = [256 + both - right - down, right - both, down - both, both];
    let sum = around.iter().zip(shares).fold(0x0080_0080_0080_0080, |sum, (p, share)| {
        sum + (((*p as u64) << 24 | *p as u64) & LANES) * share as u64
    });
    let mixed = sum >> 8 & LANES;
    (mixed >> 24 | mixed) as u32
}

/// Signed distance to a rounded rectangle; negative inside.
#[inline(always)]
fn round_rect(r: Rect, radius: f32, x: f32, y: f32) -> f32 {
    let (cx, cy) = r.centre();
    let qx = (x - cx).abs() - r.w / 2.0 + radius;
    let qy = (y - cy).abs() - r.h / 2.0 + radius;
    let (dx, dy) = (qx.max(0.0), qy.max(0.0));
    (dx * dx + dy * dy).sqrt() + qx.max(qy).min(0.0) - radius
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_sprite_is_whole_and_ends_up_where_it_should() {
        // Its upper left quarter is white, the rest is black.
        let px = (0..64 * 64).map(|i| if i / 64 < 32 && i % 64 < 32 { 0xFFFF_FFFF } else { 0xFF00_0000 }).collect();
        let (sprite, area) = (Sprite::new(64, px), Rect::new(20.0, 20.0, 64.0, 64.0));
        let draw = |turn: f32| {
            let mut c = Canvas::exact(104, 104);
            c.sprite_turned(&sprite, area, turn, 1.0);
            [(36, 36), (68, 36), (68, 68), (36, 68), (4, 4)].map(|(x, y)| c.pixels()[y * 104 + x])
        };
        const WHITE: u32 = 0xFFFF_FFFF;
        const BLACK: u32 = 0xFF00_0000;
        assert_eq!(draw(0.0), [WHITE, BLACK, BLACK, BLACK, 0]);
        assert_eq!(draw(PI / 2.0), [BLACK, WHITE, BLACK, BLACK, 0]);
        assert_eq!(draw(PI), [BLACK, BLACK, WHITE, BLACK, 0]);
    }

    #[test]
    fn outlines_in_strips_match_the_whole_shape() {
        for (r, radius, width) in [
            (Rect::new(10.3, 8.7, 120.5, 90.2), 18.0, 1.0),
            (Rect::new(4.0, 4.0, 150.0, 40.0), 25.0, 2.5),
            (Rect::new(-20.5, 30.0, 90.0, 200.0), 7.0, 3.0),
        ] {
            let (mut strips, mut whole) = (Canvas::new(170, 130), Canvas::new(170, 130));
            strips.stroke(r, radius, width, rgba(0x336699, 90));
            let half = width / 2.0;
            whole.shape(r, rgba(0x336699, 90), |x, y| 0.5 - ((round_rect(r, radius, x, y) + half).abs() - half));
            assert!(strips.pixels() == whole.pixels(), "{r:?} differs");
        }
    }

    #[test]
    fn quick_shadows_match_the_whole_shape() {
        for (r, radius, spread) in [
            (Rect::new(40.3, 38.7, 120.5, 90.2), 18.0, 30.0),
            (Rect::new(24.0, 24.0, 150.0, 80.0), 30.0, 8.0),
            (Rect::new(-20.5, 30.0, 190.0, 300.0), 7.0, 12.0),
            (Rect::new(50.0, 50.0, 30.0, 30.0), 15.0, 20.0),
        ] {
            let (mut quick, mut whole) = (Canvas::new(200, 160), Canvas::new(200, 160));
            quick.shadow(r, radius, spread, rgba(0x336699, 90));
            whole.shape(r.inset(-spread), rgba(0x336699, 90), |x, y| {
                let t = (0.5 - round_rect(r, radius, x, y) / (spread * 2.0)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            });
            assert!(quick.pixels() == whole.pixels(), "{r:?} differs");
        }
    }

    /// `cargo test --release -p kit drawing_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn drawing_cost() {
        let mut c = Canvas::new(1108, 286);
        let icon = Sprite::new(96, (0..96 * 96).map(|i| if i % 96 > 8 { 0xFF33_6699 } else { 0x4010_1010 }).collect()).with_shadow();
        let (panel, at) = (Rect::new(64.3, 64.2, 980.0, 158.0), Rect::new(200.4, 90.7, 60.0, 60.0));
        let mut time = |name: &str, draw: &dyn Fn(&mut Canvas)| {
            let start = std::time::Instant::now();
            (0..200).for_each(|_| draw(&mut c));
            println!("{name:14} {:7.1} us", start.elapsed().as_secs_f64() * 5000.0);
        };
        time("clear", &|c| c.clear(rgba(0, 0)));
        time("panel shadow", &|c| c.shadow(panel, 30.0, 34.0, rgba(0, 76)));
        time("panel", &|c| c.fill(panel, 30.0, rgb(0xF7F7F9)));
        time("panel fading", &|c| c.fill(panel, 30.0, rgba(0xF7F7F9, 100)));
        time("outline", &|c| c.stroke(panel, 30.0, 1.0, rgba(0, 22)));
        time("icon shadow", &|c| c.sprite_shadow(&icon, at, 4.0, rgba(0, 84)));
        time("icon", &|c| c.sprite(&icon, at, 1.0));
        time("picture", &|c| c.picture(&icon, Rect::new(100.0, 80.0, 160.0, 90.0), 9.0, 1.0));
        time("ring", &|c| c.ring(300.0, 140.0, 70.0, 10.0, 0.4, rgb(0xFF7A1A)));
        time("grown glyph", &|c| c.mask_scaled(&[200; 40 * 40], 40, Rect::new(400.3, 100.2, 26.0, 26.0), rgb(0)));
    }

    #[test]
    fn blending_reaches_all_neighbours_and_never_glows() {
        let around = [0xFF10_2030, 0x8040_8000, 0x0000_0000, 0xFFFF_FFFF];
        for (at, (right, down)) in [(0, 0), (256, 0), (0, 256), (256, 256)].into_iter().enumerate() {
            assert_eq!(blend(around, right, down), around[at]);
        }
        for right in 0..=256 {
            for down in 0..=256 {
                assert_eq!(blend([0xFFFF_FFFF; 4], right, down), 0xFFFF_FFFF);
                let p = blend(around, right, down);
                assert!([16, 8, 0].iter().all(|shift| p >> shift & 255 <= p >> 24), "{p:08X} at {right}, {down}");
            }
        }
    }

    #[test]
    fn a_margin_changes_nothing_inside_and_holds_the_shadow() {
        let (mut plain, mut wide) = (Canvas::new(90, 60), Canvas::with_margin(90, 60, 50, 1.0));
        for c in [&mut plain, &mut wide] {
            c.clear(rgb(0xF5F5F7));
            c.fill(Rect::new(10.0, 8.0, 60.0, 70.0), 9.0, rgb(0x336699));
        }
        let before: Vec<Vec<u32>> = (0..60).map(|y| wide.row(y).to_vec()).collect();
        assert!(before.concat() == plain.pixels());
        wide.wrap(8.0, 0.3);
        assert_eq!(wide.row(30), before[30], "the middle stays as it was");
        let dark = |c: &Canvas, x: isize, y: isize| unsafe { *c.px.offset(y * 190 + x) } >> 24;
        assert_eq!((dark(&wide, -50, 30), dark(&wide, 45, -50), dark(&wide, 139, 109)), (0, 0, 0), "it fades out inside the margin");
        assert!(dark(&wide, 45, 62) > dark(&wide, 45, 80) && dark(&wide, 45, 62) > dark(&wide, 45, -3));
        assert!(dark(&wide, 0, 0) < 60 && dark(&wide, 4, 4) == 255);
    }

    #[test]
    fn a_cut_can_be_pasted_half_outside() {
        let mut c = Canvas::new(40, 30);
        c.clear(rgb(0xFFFFFF));
        c.fill(Rect::new(10.0, 10.0, 10.0, 10.0), 0.0, rgb(0x336699));
        let cut = c.cut(Rect::new(10.0, 10.0, 10.0, 10.0));
        c.clear(rgb(0xFFFFFF));
        c.paste(&cut, -5, 25, 1.0);
        c.paste(&cut, 35, -5, 1.0);
        c.paste(&cut, 80, 80, 1.0);
        c.paste(&cut, 5, 5, 0.0);
        assert_eq!(c.pixels().iter().filter(|p| **p == 0xFF33_6699).count(), 50);
        assert_eq!((c.pixels()[25 * 40], c.pixels()[39]), (0xFF33_6699, 0xFF33_6699));
    }

    #[test]
    fn scaling_keeps_the_ends_exact() {
        assert_eq!(scale(0xFFAA_5511, 255), 0xFFAA_5511);
        assert_eq!(scale(0xFFAA_5511, 0), 0);
        assert_eq!(add(0x8010_FF80, 0x8020_0180), 0xFF30_FFFF);
    }

    #[test]
    fn opaque_fill_covers_the_middle_and_leaves_the_outside() {
        let mut c = Canvas::new(40, 40);
        c.clear(rgba(0, 0));
        c.fill(Rect::new(10.0, 10.0, 20.0, 20.0), 6.0, rgb(0x336699));
        assert_eq!(c.pixels()[20 * 40 + 20], 0xFF33_6699);
        assert_eq!(c.pixels()[5 * 40 + 5], 0);
        assert_eq!(c.pixels()[10 * 40 + 10], 0);
    }

    #[test]
    fn drawing_outside_the_canvas_is_ignored() {
        let mut c = Canvas::new(8, 8);
        c.clear(rgba(0, 0));
        let far = Rect::new(-50.0, -50.0, 20.0, 20.0);
        c.fill(far, 4.0, rgb(0));
        c.sprite(&Sprite::new(2, vec![!0; 4]), far, 1.0);
        c.mask(&[255; 16], 4, 100, 100, rgb(0));
        c.mask(&[255; 16], 4, -100, -100, rgb(0));
        assert!(c.pixels().iter().all(|p| *p == 0));
    }

    #[test]
    fn full_ring_closes() {
        let mut c = Canvas::new(60, 60);
        c.clear(rgba(0, 0));
        c.ring(30.0, 30.0, 20.0, 6.0, 1.0, rgb(0xFFFFFF));
        for (x, y) in [(30, 10), (50, 30), (30, 50), (10, 30)] {
            assert_eq!(c.pixels()[y * 60 + x] >> 24, 255, "gap at {x},{y}");
        }
        assert_eq!(c.pixels()[30 * 60 + 30], 0);
    }
}
