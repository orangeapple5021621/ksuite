//! What every adjustment and effect has in common: its settings, the pixels it gets, and how it goes through them.

use crate::area::{rows, Area};
use crate::blend::{dry, join, part, split, wet};
use crate::path::Point;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Knob {
    Slide { name: &'static str, from: f32, to: f32, start: f32, unit: &'static str },
    Switch { name: &'static str, start: bool },
    Choice { name: &'static str, of: &'static [&'static str], start: usize },
    /// Degrees, against the clock, from the right.
    Angle { name: &'static str, start: f32 },
    /// A place in the picture; the middle is 0, the edges are 1 and -1. Takes two numbers.
    Spot { name: &'static str },
    Colour { name: &'static str, start: Start },
    /// Another arrangement at every click.
    Seed,
    Curves,
    Levels,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Start {
    Front,
    Back,
    Own(u32),
}

pub const fn slide(name: &'static str, from: f32, to: f32, start: f32, unit: &'static str) -> Knob {
    Knob::Slide { name, from, to, start, unit }
}

impl Knob {
    /// How many numbers it needs.
    pub fn count(&self) -> usize {
        match self {
            Self::Spot { .. } => 2,
            Self::Curves => 0,
            Self::Levels => 5,
            _ => 1,
        }
    }

    fn start(&self, front: u32, back: u32) -> Vec<f32> {
        match *self {
            Self::Slide { start, .. } | Self::Angle { start, .. } => vec![start],
            Self::Switch { start, .. } => vec![start as u8 as f32],
            Self::Choice { start, .. } => vec![start as f32],
            Self::Spot { .. } => vec![0.0; 2],
            // 24 bits fit into this kind of number exactly.
            Self::Colour { start, .. } => vec![(match start {
                Start::Front => front,
                Start::Back => back,
                Start::Own(colour) => colour,
            } & 0xFF_FFFF) as f32],
            Self::Seed => vec![1.0],
            Self::Curves => Vec::new(),
            Self::Levels => vec![0.0, 1.0, 255.0, 0.0, 255.0],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Adjust,
    Blur,
    Sharpen,
    Distort,
    Art,
    Photo,
    Object,
    Draw,
}

impl Group {
    pub const EFFECTS: [(Self, &str, &str); 7] = [
        (Self::Blur, "Blur", "\u{E727}"),
        (Self::Sharpen, "Sharpen and noise", "\u{E9F5}"),
        (Self::Distort, "Distort", "\u{E809}"),
        (Self::Art, "Artistic", "\u{E790}"),
        (Self::Photo, "Photo", "\u{E722}"),
        (Self::Object, "Object", "\u{F158}"),
        (Self::Draw, "Draw", "\u{E9D9}"),
    ];
}

pub struct Effect {
    pub name: &'static str,
    pub group: Group,
    pub glyph: &'static str,
    pub knobs: &'static [Knob],
    /// How many pixels around the chosen part it looks at.
    pub around: i32,
    pub run: fn(&Job) -> Vec<u32>,
}

/// The settings of an effect: numbers in the order of its knobs, and the lines of curves.
#[derive(Clone, PartialEq, Debug)]
pub struct Values {
    pub n: Vec<f32>,
    /// For everything, red, green and blue; from 0 to 1.
    pub curves: [Vec<Point>; 4],
}

impl Values {
    pub fn of(effect: &Effect, front: u32, back: u32) -> Self {
        Self { n: effect.knobs.iter().flat_map(|knob| knob.start(front, back)).collect(), curves: std::array::from_fn(|_| vec![(0.0, 0.0), (1.0, 1.0)]) }
    }
}

pub struct Job<'a> {
    pub px: &'a [u32],
    pub w: usize,
    pub h: usize,
    /// The part of `px` that is wanted.
    pub own: Area,
    pub values: &'a Values,
    pub stop: &'a AtomicBool,
}

pub type Wide = [f32; 4];

pub fn wide(p: u32) -> Wide {
    split(wet(p)).map(|c| c as f32)
}

/// Back to a pixel that is not multiplied with its alpha.
pub fn narrow(p: Wide) -> u32 {
    let a = (p[3] + 0.5).clamp(0.0, 255.0);
    let c = |i: usize| (p[i] + 0.5).clamp(0.0, a) as u32;
    dry(join([c(0), c(1), c(2), a as u32]))
}

pub fn byte(x: f32) -> u32 {
    (x + 0.5).clamp(0.0, 255.0) as u32
}

/// Other colours, the same transparency.
pub fn with_colours(p: u32, [b, g, r]: [f32; 3]) -> u32 {
    join([byte(b), byte(g), byte(r), p >> 24])
}

pub fn between(a: f32, b: f32, at: f32) -> f32 {
    a + (b - a) * at
}

/// 0 up to `from`, 1 after `to`, and an even change between them.
pub fn ease(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A number from 0 to 1 that looks like chance, but is always the same for a place.
pub fn chance(x: i32, y: i32, seed: u32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    n = (n ^ n >> 15).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ n >> 12).wrapping_mul(0x297A_2D39);
    (n ^ n >> 15) as f32 / u32::MAX as f32
}

/// Chance that changes smoothly from place to place.
pub fn drift(x: f32, y: f32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (ix, iy) = (ix as i32, iy as i32);
    let soft = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let corner = |dx: i32, dy: i32| {
        let (sin, cos) = (chance(ix + dx, iy + dy, seed) * std::f32::consts::TAU).sin_cos();
        cos * (fx - dx as f32) + sin * (fy - dy as f32)
    };
    let top = between(corner(0, 0), corner(1, 0), soft(fx));
    let low = between(corner(0, 1), corner(1, 1), soft(fx));
    (between(top, low, soft(fy)) * 0.75 + 0.5).clamp(0.0, 1.0)
}

/// What lies beyond the edge of a picture.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Last,
    Around,
    Mirror,
    Clear,
}

pub const EDGES: Knob = Knob::Choice { name: "At the edges", of: &["Last pixel", "From the other side", "Mirrored", "Transparent"], start: 0 };

impl Job<'_> {
    pub fn n(&self, at: usize) -> f32 {
        self.values.n[at]
    }

    pub fn on(&self, at: usize) -> bool {
        self.n(at) > 0.5
    }

    pub fn colour(&self, at: usize) -> u32 {
        self.n(at) as u32 | 0xFF00_0000
    }

    pub fn is_over(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn edge(&self, at: usize) -> Edge {
        [Edge::Last, Edge::Around, Edge::Mirror, Edge::Clear][self.n(at) as usize]
    }

    /// The place of a spot, in pixels.
    pub fn spot(&self, at: usize) -> Point {
        let half = |from: i32, to: i32, n: f32| (from + to) as f32 / 2.0 + n * (to - from) as f32 / 2.0;
        (half(self.own.x0, self.own.x1, self.n(at)), half(self.own.y0, self.own.y1, self.n(at + 1)))
    }

    /// Half of the shorter side.
    pub fn half(&self) -> f32 {
        self.own.w().min(self.own.h()) as f32 / 2.0
    }

    pub fn at(&self, x: i32, y: i32) -> u32 {
        self.px[y.clamp(0, self.h as i32 - 1) as usize * self.w + x.clamp(0, self.w as i32 - 1) as usize]
    }

    fn beyond(&self, x: i32, y: i32, edge: Edge) -> u32 {
        let Area { x0, y0, x1, y1 } = self.own;
        if self.own.has(x, y) {
            return self.at(x, y);
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let mirror = |x: i32, long: i32| {
            let at = x.rem_euclid(long * 2);
            if at < long { at } else { long * 2 - 1 - at }
        };
        match edge {
            Edge::Last => self.at(x, y),
            Edge::Around => self.at(x0 + (x - x0).rem_euclid(w), y0 + (y - y0).rem_euclid(h)),
            Edge::Mirror => self.at(x0 + mirror(x - x0, w), y0 + mirror(y - y0, h)),
            Edge::Clear => 0,
        }
    }

    /// Between the pixels, for a place where the middle of the first is 0.5. Multiplied with alpha.
    pub fn sample(&self, x: f32, y: f32, edge: Edge) -> u32 {
        crate::sizes::between(|x, y| self.beyond(x, y, edge), x - 0.5, y - 0.5)
    }

    /// A new pixel for each old one.
    pub fn each(&self, change: impl Fn(u32) -> u32 + Sync) -> Vec<u32> {
        self.every(|x, y| {
            let p = self.at(x, y);
            if p >> 24 == 0 { p } else { change(p) }
        })
    }

    /// A new pixel for each place.
    pub fn every(&self, change: impl Fn(i32, i32) -> u32 + Sync) -> Vec<u32> {
        let mut out = vec![0; self.own.count()];
        rows(&mut out, self.own.w(), |y, row| {
            if !self.is_over() {
                row.iter_mut().zip(self.own.x0..).for_each(|(p, x)| *p = change(x, self.own.y0 + y as i32));
            }
        });
        out
    }

    /// Every channel through a table of its own, in the order blue, green, red.
    pub fn tables(&self, tables: &[[u8; 256]; 3]) -> Vec<u32> {
        self.each(|p| {
            let [b, g, r, a] = split(p);
            join([tables[0][b as usize] as u32, tables[1][g as usize] as u32, tables[2][r as usize] as u32, a])
        })
    }

    pub fn table(&self, change: impl Fn(f32) -> f32) -> Vec<u32> {
        let table = std::array::from_fn(|at| byte(change(at as f32 / 255.0) * 255.0) as u8);
        self.tables(&[table; 3])
    }

    /// Takes every pixel from another place, with four looks for each.
    pub fn warp(&self, edge: Edge, from: impl Fn(f32, f32) -> Point + Sync) -> Vec<u32> {
        self.every(|x, y| {
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0.375, 0.125), (0.875, 0.375), (0.125, 0.625), (0.625, 0.875)] {
                let (sx, sy) = from(x as f32 + dx, y as f32 + dy);
                sum.iter_mut().zip(split(self.sample(sx, sy, edge))).for_each(|(sum, c)| *sum += c);
            }
            dry(join(sum.map(|c| (c + 2) / 4)))
        })
    }

    /// All pixels multiplied with their alpha, for sums and averages.
    pub fn wides(&self) -> Vec<Wide> {
        let mut all = vec![[0.0; 4]; self.px.len()];
        rows(&mut all, self.w, |y, row| row.iter_mut().zip(&self.px[y * self.w..]).for_each(|(out, p)| *out = wide(*p)));
        all
    }

    /// The wanted part of a field as large as the pixels.
    pub fn from_field<T: Copy + Sync>(&self, field: &[T], pixel: impl Fn(i32, i32, T) -> u32 + Sync) -> Vec<u32> {
        self.every(|x, y| pixel(x, y, field[y as usize * self.w + x as usize]))
    }

    pub fn blurred(&self, sigma: f32) -> Vec<Wide> {
        let mut all = self.wides();
        if !self.is_over() {
            crate::blur::soften_colours(&mut all, self.w, sigma);
        }
        all
    }

    /// A number for every pixel, such as how bright or how solid it is.
    pub fn field(&self, of: impl Fn(u32) -> f32 + Sync) -> Vec<f32> {
        let mut all = vec![0.0; self.px.len()];
        rows(&mut all, self.w, |y, row| row.iter_mut().zip(&self.px[y * self.w..]).for_each(|(out, p)| *out = of(*p)));
        all
    }
}

/// `new` over `old`, by a strength up to 1, where `old` stays as solid as it is.
pub fn tint(old: u32, new: u32, strength: f32) -> u32 {
    let at = byte(strength * 255.0);
    let ([b, g, r, a], [nb, ng, nr, _]) = (split(old), split(new));
    let one = |old: u32, new: u32| part(old * (255 - at)) + part(new * at);
    join([one(b, nb).min(255), one(g, ng).min(255), one(r, nr).min(255), a])
}

pub fn all() -> impl Iterator<Item = &'static Effect> {
    crate::adjust::ALL.iter().chain(crate::effects::ALL)
}

pub fn find(name: &str) -> Option<&'static Effect> {
    all().find(|effect| effect.name == name)
}

#[cfg(test)]
pub fn try_out(name: &str, px: &[u32], w: usize, change: impl Fn(&mut Values)) -> Vec<u32> {
    let effect = find(name).unwrap_or_else(|| panic!("{name}"));
    let mut values = Values::of(effect, 0xFF20_40FF, 0xFFFF_E080);
    change(&mut values);
    let h = px.len() / w;
    (effect.run)(&Job { px, w, h, own: Area::of(w, h), values: &values, stop: &AtomicBool::new(false) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::light;

    /// A picture with a bit of everything: colours, edges, a hole.
    fn sample() -> (Vec<u32>, usize) {
        let (w, h) = (90, 70);
        let px = (0..w * h).map(|i| {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            let hole = (x - 60).pow(2) + (y - 35).pow(2) < 200;
            let line = x % 20 == 0;
            if hole { 0 } else if line { 0xFF10_1010 } else { 0xFF00_0000 | ((x * 2) as u32) << 16 | ((y * 3) as u32) << 8 | 0x60 }
        });
        (px.collect(), w)
    }

    #[test]
    fn all_of_them_run_at_every_end_of_their_settings() {
        let (px, w) = sample();
        let names: Vec<&str> = all().map(|effect| effect.name).collect();
        assert!(names.len() > 60, "{}", names.len());
        assert!((1..names.len()).all(|at| !names[at..].contains(&names[at - 1])));
        for effect in all() {
            for end in 0..3 {
                let out = try_out(effect.name, &px, w, |values| {
                    let mut at = 0;
                    for knob in effect.knobs {
                        match *knob {
                            Knob::Slide { from, to, start, .. } => values.n[at] = [from, start, to][end],
                            Knob::Choice { of, start, .. } => values.n[at] = [0, start, of.len() - 1][end] as f32,
                            Knob::Switch { start, .. } => values.n[at] = [0.0, start as u8 as f32, 1.0][end],
                            Knob::Angle { start, .. } => values.n[at] = [-180.0, start, 180.0][end],
                            Knob::Spot { .. } => values.n[at..at + 2].fill([-1.0, 0.0, 1.0][end]),
                            _ => {}
                        }
                        at += knob.count();
                    }
                });
                assert_eq!(out.len(), px.len(), "{}", effect.name);
            }
        }
    }

    #[test]
    fn only_the_chosen_part_is_made() {
        let (px, w) = sample();
        let own = Area::new(10, 5, 40, 25);
        for effect in all() {
            let values = Values::of(effect, 0xFF20_40FF, 0xFFFF_E080);
            let out = (effect.run)(&Job { px: &px, w, h: px.len() / w, own, values: &values, stop: &AtomicBool::new(false) });
            assert_eq!(out.len(), own.count(), "{}", effect.name);
        }
    }

    #[test]
    fn the_simple_ones_do_what_they_say() {
        let (px, w) = sample();
        assert_eq!(try_out("Invert colors", &try_out("Invert colors", &px, w, |_| ()), w, |_| ()), px);
        let nothing = [("Brightness and contrast", 0), ("Hue and saturation", 0), ("Exposure", 0), ("Curves", 0), ("Levels", 0)];
        for (name, _) in nothing {
            let out = try_out(name, &px, w, |_| ());
            assert!(out.iter().zip(&px).all(|(a, b)| split(*a).iter().zip(split(*b)).all(|(a, b)| a.abs_diff(b) <= 1)), "{name} changes nothing at first");
        }
        let grey = try_out("Black and white", &px, w, |_| ());
        assert!(grey.iter().all(|p| p >> 24 == 0 || (p & 255) == (p >> 8 & 255)));
        assert!(grey.iter().zip(&px).all(|(a, b)| a >> 24 == 0 || (light(*a) - light(*b)).abs() < 1.5));
        let two = try_out("Threshold", &px, w, |_| ());
        assert!(two.iter().all(|p| p >> 24 == 0 || *p == 0xFF00_0000 || *p == 0xFFFF_FFFF));
    }

    #[test]
    fn blurs_leave_an_even_colour_alone() {
        let px = vec![0xFF33_66AA; 60 * 40];
        for effect in all().filter(|effect| matches!(effect.group, Group::Blur | Group::Sharpen) && !effect.name.contains("noise") && !effect.name.contains("grain")) {
            let out = try_out(effect.name, &px, 60, |_| ());
            assert!(out.iter().all(|p| split(*p).iter().zip(split(px[0])).all(|(a, b)| a.abs_diff(b) <= 1)), "{} {:x}", effect.name, out[0]);
        }
    }
}
