//! What moves behind the letters without any file: snow, rain, stars, fireflies, bubbles, falling letters.
//! And the sparks that fly off the keyboard, and what makes a window look like an old screen.

use crate::glyphs::Glyphs;
use crate::look::Moving;
use kit::{rgb, Canvas, Color, Rect};
use std::f32::consts::TAU;

/// Pictures per second.
pub const BEAT: u32 = 30;

/// Numbers that look random, which is all that is needed here.
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }

    fn from(&mut self, low: f32, high: f32) -> f32 {
        low + self.roll() * (high - low)
    }
}

#[derive(Clone, Copy, Default)]
struct Bit {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    size: f32,
    /// Where it is in its own rhythm.
    beat: f32,
    life: f32,
}

pub struct Air {
    dice: Dice,
    bits: Vec<Bit>,
    of: Option<(&'static str, usize, (i32, i32))>,
    soft: Vec<u8>,
    clock: f32,
}

const SOFT: i32 = 24;
const RAINED: &str = "ｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜ0123456789";

impl Default for Air {
    fn default() -> Self {
        let middle = SOFT as f32 / 2.0;
        let soft = (0..SOFT * SOFT).map(|i| {
            let (x, y) = ((i % SOFT) as f32 + 0.5 - middle, (i / SOFT) as f32 + 0.5 - middle);
            let near = (1.0 - (x * x + y * y).sqrt() / middle).max(0.0);
            (near * near * 255.0) as u8
        });
        Self { dice: Dice(0x9E37_79B9), bits: Vec::new(), of: None, soft: soft.collect(), clock: 0.0 }
    }
}

impl Air {
    fn fill(&mut self, moving: &Moving, (w, h): (i32, i32)) {
        let room = (w * h) as f32 / 1e6;
        let usual = match moving.what {
            "snow" => 130.0,
            "rain" => 170.0,
            "stars" => 190.0,
            "fireflies" => 26.0,
            "bubbles" => 34.0,
            _ => w as f32 / 1e6 * 34_000.0 / room.max(0.05),
        };
        let count = (usual * room * moving.amount).clamp(1.0, 2500.0) as usize;
        if self.of == Some((moving.what, count, (w, h))) {
            return;
        }
        self.of = Some((moving.what, count, (w, h)));
        self.bits.clear();
        for _ in 0..count {
            let mut bit = self.born(moving.what, (w as f32, h as f32));
            bit.y = self.dice.from(-0.1, 1.0) * h as f32;
            self.bits.push(bit);
        }
    }

    fn born(&mut self, what: &str, (w, h): (f32, f32)) -> Bit {
        let dice = &mut self.dice;
        let far = dice.roll();
        let bit = Bit { x: dice.from(0.0, w), beat: dice.from(0.0, TAU), life: 1.0, size: far, ..Bit::default() };
        match what {
            "snow" => Bit { y: -6.0, dx: dice.from(-8.0, 8.0), dy: 18.0 + far * 42.0, size: 0.9 + far * 2.1, ..bit },
            "rain" => Bit { y: -40.0, dy: 520.0 + far * 620.0, size: 0.5 + far, ..bit },
            "stars" => Bit { y: dice.from(0.0, h), size: 0.5 + far * far * 1.3, dx: dice.from(0.4, 1.6), ..bit },
            "fireflies" => Bit { y: dice.from(0.0, h), dx: dice.from(-16.0, 16.0), dy: dice.from(-12.0, 12.0), size: 5.0 + far * 8.0, ..bit },
            "bubbles" => Bit { y: h + 30.0, dy: -(14.0 + far * 34.0), size: 4.0 + far * 15.0, ..bit },
            _ => Bit { y: dice.from(-0.8, -0.05) * h, dy: 70.0 + far * 190.0, size: dice.from(7.0, 24.0), ..bit },
        }
    }

    /// Moves everything on and draws it. `cell` is the size of a letter for those that fall.
    pub fn draw(&mut self, c: &mut Canvas, moving: &Moving, glyphs: &mut Glyphs, dt: f32) {
        self.fill(moving, (c.w, c.h));
        let (w, h) = (c.w as f32, c.h as f32);
        let dt = dt * moving.speed;
        self.clock += dt;
        let ink = rgb(moving.color);
        let mut bits = std::mem::take(&mut self.bits);
        for bit in &mut bits {
            bit.beat += dt;
            match moving.what {
                "snow" => {
                    bit.x = (bit.x + (bit.dx + (bit.beat * 0.9).sin() * 12.0) * dt).rem_euclid(w);
                    bit.y += bit.dy * dt;
                    dot(c, bit.x, bit.y, bit.size, ink.fade(0.35 + bit.size * 0.2));
                }
                "rain" => {
                    bit.y += bit.dy * dt;
                    let long = 10.0 + bit.size * 14.0;
                    c.fill(Rect::new(bit.x, bit.y - long, 0.7 + bit.size * 0.5, long), 0.0, ink.fade(0.12 + bit.size * 0.22));
                }
                "stars" => {
                    let shine = 0.35 + 0.65 * (0.5 + 0.5 * (bit.beat * bit.dx).sin());
                    dot(c, bit.x, bit.y, bit.size, ink.fade(shine * (0.4 + bit.size * 0.4)));
                }
                "fireflies" => {
                    let turn = (bit.beat * 0.7).sin();
                    bit.x = (bit.x + (bit.dx * (0.6 + turn * 0.6)) * dt).rem_euclid(w);
                    bit.y = (bit.y + (bit.dy + (bit.beat * 1.3).cos() * 9.0) * dt).rem_euclid(h);
                    let shine = (0.5 + 0.5 * (bit.beat * 1.7).sin()).powi(2);
                    let area = Rect::around(bit.x, bit.y, bit.size * 3.4, bit.size * 3.4);
                    c.mask_scaled(&self.soft, SOFT, area, ink.fade(shine * 0.55));
                    dot(c, bit.x, bit.y, 1.3, ink.fade(shine));
                }
                "bubbles" => {
                    bit.y += bit.dy * dt;
                    let x = bit.x + (bit.beat * 1.1).sin() * 7.0;
                    let area = Rect::around(x, bit.y, bit.size * 2.0, bit.size * 2.0);
                    c.fill(area, bit.size, ink.fade(0.16));
                    c.stroke(area, bit.size, 1.2, ink.fade(0.5));
                    dot(c, x - bit.size * 0.35, bit.y - bit.size * 0.4, bit.size * 0.16, ink.fade(0.8));
                }
                _ => {
                    bit.y += bit.dy * dt;
                    fall(c, bit, ink, glyphs);
                }
            }
            let is_gone = if bit.dy < 0.0 { bit.y < -40.0 } else { bit.y > h + bit.size * if moving.what == "falling letters" { glyphs.cell.h as f32 / c.scale } else { 20.0 } };
            if is_gone && !matches!(moving.what, "stars" | "fireflies") {
                *bit = self.born(moving.what, (w, h));
            }
        }
        self.bits = bits;
        if moving.what == "stars" {
            self.shoot(c, ink, (w, h));
        }
    }

    /// A shooting star every now and then.
    fn shoot(&self, c: &mut Canvas, ink: Color, (w, h): (f32, f32)) {
        const EVERY: f32 = 9.0;
        let (turn, at) = ((self.clock / EVERY).floor(), self.clock % EVERY / 0.7);
        if at < 1.0 {
            let start = ((turn * 0.618).fract() * w * 0.8, (turn * 0.383).fract() * h * 0.5);
            for i in 0..26 {
                let back = at - i as f32 * 0.012;
                if back > 0.0 {
                    dot(c, start.0 + back * 260.0, start.1 + back * 110.0, 1.2 - i as f32 * 0.035, ink.fade((1.0 - i as f32 / 26.0) * (1.0 - at * at)));
                }
            }
        }
    }
}

fn dot(c: &mut Canvas, x: f32, y: f32, radius: f32, color: Color) {
    let radius = radius.max(0.5);
    c.fill(Rect::around(x, y, radius * 2.0, radius * 2.0), radius, color);
}

fn fall(c: &mut Canvas, bit: &Bit, ink: Color, glyphs: &mut Glyphs) {
    let (w, h) = (glyphs.cell.w, glyphs.cell.h);
    let column = (bit.x * c.scale) as i32 / w;
    let head = (bit.y * c.scale / h as f32).floor() as i32;
    let count = RAINED.chars().count();
    for back in 0..bit.size as i32 {
        let row = head - back;
        if row < 0 || row * h > c.real_size().1 {
            continue;
        }
        // Every place has a letter of its own, and some of them change while they are lit.
        let change = if (row * 7 + column) % 5 == 0 { (bit.beat * 4.0) as i32 } else { 0 };
        let which = (row * 31 + column * 17 + change).unsigned_abs() as usize % count;
        let letter = RAINED.chars().nth(which).unwrap_or('0');
        let shine = if back == 0 { 0.95 } else { 0.5 * (1.0 - back as f32 / bit.size) };
        glyphs.letter(letter, 0, 1).paint(c, column * w, row * h, ink.fade(shine));
    }
}

/// Little lights that fly up from the cursor while someone types.
pub struct Sparks {
    dice: Dice,
    bits: Vec<Bit>,
}

impl Default for Sparks {
    fn default() -> Self {
        Self { dice: Dice(77), bits: Vec::new() }
    }
}

impl Sparks {
    pub fn fly(&mut self, x: f32, y: f32, strength: f32) {
        for _ in 0..(3.0 + strength * 12.0) as usize {
            let turn = self.dice.from(-2.7, -0.4);
            let fast = self.dice.from(40.0, 150.0 + strength * 160.0);
            self.bits.push(Bit { x, y, dx: turn.cos() * fast, dy: turn.sin() * fast, size: self.dice.from(0.8, 1.6 + strength), life: 1.0, beat: self.dice.from(1.4, 2.8) });
        }
        let most = 400;
        if self.bits.len() > most {
            self.bits.drain(..self.bits.len() - most);
        }
    }

    pub fn draw(&mut self, c: &mut Canvas, color: Color, dt: f32) -> bool {
        for bit in &mut self.bits {
            bit.dy += 340.0 * dt;
            bit.x += bit.dx * dt;
            bit.y += bit.dy * dt;
            bit.life -= dt * bit.beat;
            dot(c, bit.x, bit.y, bit.size * bit.life.max(0.0), color.fade(bit.life));
        }
        self.bits.retain(|bit| bit.life > 0.0);
        !self.bits.is_empty()
    }
}

/// Lets bright letters shine onto what is around them. `below` is the picture without the letters. Counts real pixels.
pub fn glow<'a>(c: &mut Canvas, area: Rect, strength: f32, below: impl Fn(usize) -> Option<&'a [u32]>, back: u32) {
    const PART: usize = 4;
    let (x0, y0) = (area.x.max(0.0) as usize, area.y.max(0.0) as usize);
    let (x1, y1) = ((area.right() as usize).min(c.w as usize), (area.bottom() as usize).min(c.h as usize));
    let (w, h) = (x1.saturating_sub(x0) / PART, y1.saturating_sub(y0) / PART);
    if w < 2 || h < 2 {
        return;
    }
    let mut light = vec![[0u16; 3]; w * h];
    for y in 0..h * PART {
        let under = below(y0 + y);
        let row = &c.line((y0 + y) as i32)[x0..x0 + w * PART];
        for (x, p) in row.iter().enumerate() {
            let under = under.map_or(back, |under| under[x0 + x]);
            if (*p ^ under) & 0xFF_FFFF != 0 {
                let sum = &mut light[y / PART * w + x / PART];
                [0, 8, 16].iter().zip(sum).for_each(|(shift, sum)| *sum += (*p >> shift & 255).saturating_sub(under >> shift & 255) as u16);
            }
        }
    }
    blur(&mut light, w, (4.0 * kit::scale::now()).round() as usize);
    let strength = (strength * 256.0 * 2.2 / (PART * PART) as f32) as u32;
    for y in 0..h * PART {
        let line = &light[y / PART * w..][..w];
        let next = &light[(y / PART + 1).min(h - 1) * w..][..w];
        let down = (y % PART) as u32;
        let row = &mut c.line((y0 + y) as i32)[x0..x0 + w * PART];
        for (x, four) in row.chunks_exact_mut(PART).enumerate() {
            let right = (x + 1).min(w - 1);
            if [line[x], line[right], next[x], next[right]].iter().all(|light| *light == [0; 3]) {
                continue;
            }
            for (i, p) in four.iter_mut().enumerate() {
                let across = i as u32;
                let mut out = *p & 0xFF00_0000;
                for k in 0..3 {
                    let upper = line[x][k] as u32 * (4 - across) + line[right][k] as u32 * across;
                    let lower = next[x][k] as u32 * (4 - across) + next[right][k] as u32 * across;
                    let more = (upper * (4 - down) + lower * down) / 16 * strength >> 8;
                    out |= ((*p >> (k * 8) & 255) + more).min(*p >> 24) << (k * 8);
                }
                *p = out;
            }
        }
    }
}

fn blur(light: &mut [[u16; 3]], w: usize, reach: usize) {
    let h = light.len() / w;
    let mut line: Vec<[u16; 3]> = Vec::new();
    let mut run = |light: &mut [[u16; 3]], start: usize, step: usize, count: usize| {
        line.clear();
        line.extend((0..count).map(|i| light[start + i * step]));
        let mut sum = [0u32; 3];
        let all = (reach * 2 + 1) as u32;
        let add = |sum: &mut [u32; 3], i: usize| (0..3).for_each(|k| sum[k] += line[i][k] as u32);
        (0..reach.min(count)).for_each(|i| add(&mut sum, i));
        for i in 0..count {
            if i + reach < count {
                add(&mut sum, i + reach);
            }
            light[start + i * step] = sum.map(|sum| (sum / all) as u16);
            if i >= reach {
                (0..3).for_each(|k| sum[k] -= line[i - reach][k] as u32);
            }
        }
    };
    for _ in 0..2 {
        (0..h).for_each(|y| run(light, y * w, 1, w));
        (0..w).for_each(|x| run(light, x, w, h));
    }
}

/// Darkens every third line and the edges, like a glass tube does. Counts real pixels.
pub fn age(c: &mut Canvas, area: Rect, lines: f32, edges: f32) {
    let (x0, y0) = (area.x.max(0.0) as i32, area.y.max(0.0) as i32);
    let (x1, y1) = ((area.right() as i32).min(c.w), (area.bottom() as i32).min(c.h));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let curve = |at: i32, from: i32, to: i32| {
        let away = (at - from) as f32 / (to - from) as f32 * 2.0 - 1.0;
        away * away
    };
    let across: Vec<u32> = (x0..x1).map(|x| (curve(x, x0, x1) * 256.0) as u32).collect();
    let (edges, scale) = ((edges * 200.0) as u32, kit::scale::now());
    for y in y0..y1 {
        let dark = [0.0, 0.5, 1.0][(y as f32 / scale) as usize % 3] * lines * 0.62;
        let whole = ((1.0 - dark) * 256.0) as u32;
        let down = (curve(y, y0, y1) * 256.0) as u32;
        let row = &mut c.line(y)[x0 as usize..x1 as usize];
        for (p, across) in row.iter_mut().zip(&across) {
            let away = (across + down) * (across + down) / 1024;
            let part = whole * (256 - (away * edges >> 8).min(256)) >> 8;
            let rb = ((*p & 0x00FF_00FF) * part >> 8) & 0x00FF_00FF;
            *p = *p & 0xFF00_0000 | rb | ((*p >> 8 & 255) * part >> 8) << 8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::Book;

    #[test]
    fn everything_that_moves_moves_and_leaves_no_window() {
        let look = Book::default().look("");
        let mut glyphs = Glyphs::new(look.kind.clone());
        for what in ["snow", "rain", "stars", "fireflies", "bubbles", "falling letters"] {
            let mut air = Air::default();
            for (w, h) in [(500, 300), (40, 30), (1, 1)] {
                let mut c = Canvas::new(w, h);
                let moving = Moving { what, amount: 1.0, speed: 1.0, color: 0xFFFFFF };
                let mut pictures = Vec::new();
                for _ in 0..90 {
                    c.clear(rgb(0));
                    air.draw(&mut c, &moving, &mut glyphs, 1.0 / 30.0);
                    pictures.push(c.pixels().iter().map(|p| *p as u64 & 255).sum::<u64>());
                }
                assert!(w < 100 || pictures.iter().any(|sum| *sum != pictures[0]) && pictures.iter().all(|sum| *sum > 0), "{what}");
            }
        }
    }

    #[test]
    fn glow_only_adds_light_and_age_only_takes_it() {
        let mut c = Canvas::new(80, 60);
        c.clear(rgb(0x101010));
        c.fill(Rect::new(30.0, 20.0, 8.0, 8.0), 0.0, rgb(0x40FF40));
        let before = c.pixels().to_vec();
        glow(&mut c, Rect::new(0.0, 0.0, 80.0, 60.0), 0.6, |_| None, 0x101010);
        assert!(c.pixels().iter().zip(&before).all(|(new, old)| (new >> 8 & 255) >= (old >> 8 & 255)));
        assert!(c.pixels()[24 * 80 + 42] >> 8 & 255 > 0x10 && c.pixels()[0] == before[0]);
        let before = c.pixels().to_vec();
        age(&mut c, Rect::new(0.0, 0.0, 80.0, 60.0), 0.5, 0.5);
        assert!(c.pixels().iter().zip(&before).all(|(new, old)| (new >> 8 & 255) <= (old >> 8 & 255) && new >> 24 == 255));
        glow(&mut c, Rect::new(-9.0, 3.0, 500.0, 2.0), 1.0, |_| None, 0);
        age(&mut c, Rect::new(200.0, 3.0, 500.0, 2.0), 1.0, 1.0);
    }
}
