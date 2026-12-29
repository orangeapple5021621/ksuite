//! What Kcord looks like: the suite's look, or one of its own with something going on behind the conversation.

use kit::theme::{self, Colours, Look};
use kit::{rgb, rgba, Canvas, Color, Rect};
use std::time::Instant;

/// How long a moving picture stands, in milliseconds.
pub const BEAT: u32 = 50;
const COUNT: usize = 44;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Air {
    Still,
    Snow,
    Fireflies,
    Stars,
    Petals,
    Rain,
}

pub struct Theme {
    pub name: &'static str,
    look: Option<Look>,
    /// The ground from top to bottom.
    ground: Option<[Color; 3]>,
    air: Air,
}

const fn own(sheet: u32, side: u32, raised: u32, muted: u32, faint: u32, accent: u32) -> Option<Look> {
    Some(Look { is_dark: true, colours: Some(Colours { sheet: rgb(sheet), side: rgb(side), raised: rgb(raised), muted: rgb(muted), faint: rgb(faint), accent: rgb(accent) }) })
}

/// The looks came with Akeno, and so did their colours.
pub static THEMES: [Theme; 8] = [
    Theme { name: "K Suite", look: None, ground: None, air: Air::Still },
    Theme { name: "Light", look: Some(Look { is_dark: false, colours: None }), ground: None, air: Air::Still },
    Theme { name: "Dark", look: Some(Look { is_dark: true, colours: None }), ground: None, air: Air::Still },
    Theme { name: "Festive", look: own(0x162D4D, 0x1C375C, 0x26476F, 0xA9BFD9, 0x6F8BAC, 0x38BDF8), ground: Some([rgb(0x0C1A30), rgb(0x162D4D), rgb(0x24456E)]), air: Air::Snow },
    Theme { name: "Elf", look: own(0x0D2B1B, 0x133825, 0x1B4A31, 0x9DBFAC, 0x648A75, 0x34D399), ground: Some([rgb(0x071910), rgb(0x0D2B1B), rgb(0x123822)]), air: Air::Fireflies },
    Theme { name: "Space", look: own(0x090B22, 0x111432, 0x1D2147, 0xA0A4CC, 0x666B99, 0x8B7CF8), ground: Some([rgb(0x040510), rgb(0x090B22), rgb(0x111133)]), air: Air::Stars },
    Theme { name: "Sakura", look: own(0x241122, 0x321930, 0x452542, 0xCBA9C2, 0x8E6B86, 0xF472B6), ground: Some([rgb(0x160B16), rgb(0x241122), rgb(0x32182D)]), air: Air::Petals },
    Theme { name: "Cyber", look: own(0x09131D, 0x0E1D2B, 0x162D40, 0x93B3C4, 0x587789, 0x22D3EE), ground: Some([rgb(0x06090F), rgb(0x09131D), rgb(0x0C1C29)]), air: Air::Rain },
];

/// The look as a small sample: its ground, its text and its highlight.
pub fn samples(chosen: usize) -> Vec<(&'static str, [Color; 3], bool)> {
    let sample = |(i, theme): (usize, &Theme)| {
        let is_dark = theme.look.as_ref().map_or_else(kit::theme::is_dark, |look| look.is_dark);
        let own = theme.look.as_ref().and_then(|look| look.colours.as_ref());
        let ground = own.map_or(if is_dark { rgb(0x000000) } else { theme::WHITE }, |own| own.sheet);
        (theme.name, [ground, if is_dark { rgb(0xF5F5F7) } else { rgb(0x1D1D1F) }, own.map_or_else(kit::settings::accent, |own| own.accent)], i == chosen)
    };
    THEMES.iter().enumerate().map(sample).collect()
}

/// Something small in the air: where it is, from 0 to 1, and what makes it different from the others.
struct Bit {
    x: f32,
    y: f32,
    own: f32,
}

pub struct Scene {
    chosen: usize,
    is_moving: bool,
    bits: Vec<Bit>,
    before: Instant,
    /// Seconds in which something moved.
    at: f32,
}

/// The same numbers on every start, but without any order in them.
fn scattered(i: usize, salt: u32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x = (x ^ x >> 15).wrapping_mul(0x2C1B_3C6D);
    x = (x ^ x >> 12).wrapping_mul(0x297A_2D39);
    (x ^ x >> 15) as f32 / u32::MAX as f32
}

impl Scene {
    pub fn new(chosen: usize, is_moving: bool) -> Self {
        let mut scene = Self { chosen: 0, is_moving, bits: Vec::new(), before: Instant::now(), at: 0.0 };
        scene.choose(chosen);
        scene
    }

    pub fn chosen(&self) -> usize {
        self.chosen
    }

    pub fn choose(&mut self, chosen: usize) {
        self.chosen = chosen.min(THEMES.len() - 1);
        let theme = &THEMES[self.chosen];
        theme::wear(theme.look.as_ref());
        self.bits = if theme.air == Air::Still { Vec::new() } else { (0..COUNT).map(|i| Bit { x: scattered(i, 1), y: scattered(i, 2), own: scattered(i, 3) }).collect() };
    }

    pub fn set_moving(&mut self, on: bool) {
        self.is_moving = on;
    }

    /// Whether the window has to be drawn again and again.
    pub fn moves(&self) -> bool {
        self.is_moving && !self.bits.is_empty()
    }

    /// The colour of the ground at `part` of the height.
    fn colour(&self, part: f32) -> Color {
        match THEMES[self.chosen].ground {
            None => theme::sheet(),
            Some([top, _, low]) if part <= 0.0 || part >= 1.0 => if part <= 0.0 { top } else { low },
            Some([top, middle, low]) => if part < 0.5 { top.towards(middle, part * 2.0) } else { middle.towards(low, part * 2.0 - 1.0) },
        }
    }

    /// Lays the ground over `area`, as it is there in a window that is `h` high.
    pub fn cover(&self, c: &mut Canvas, area: Rect, h: f32, opacity: f32) {
        if THEMES[self.chosen].ground.is_none() {
            return c.fill(area, 0.0, theme::sheet().fade(opacity));
        }
        const STEP: f32 = 4.0;
        let mut y = (area.y / STEP).floor() * STEP;
        while y < area.bottom() {
            let (top, end) = (y.max(area.y), (y + STEP).min(area.bottom()));
            c.fill(Rect::new(area.x, top, area.w, end - top), 0.0, self.colour(y / h).fade(opacity));
            y += STEP;
        }
    }

    /// The ground of the whole window, with what is in the air.
    pub fn draw(&mut self, c: &mut Canvas, w: f32, h: f32) {
        self.cover(c, Rect::new(0.0, 0.0, w, h), h, 1.0);
        let past = self.before.elapsed().as_secs_f32().min(0.2);
        self.before = Instant::now();
        if self.is_moving {
            self.at += past;
        }
        let (at, air) = (self.at, THEMES[self.chosen].air);
        for (i, bit) in self.bits.iter().enumerate() {
            let dot = |c: &mut Canvas, x: f32, y: f32, size: f32, color: Color| c.fill(Rect::around(x, y, size, size), size / 2.0, color);
            let own = bit.own;
            let turn = own * std::f32::consts::TAU;
            // Falls, and begins again above.
            let fall = |speed: f32| (bit.y + at * speed).fract() * (h + 40.0) - 20.0;
            match air {
                Air::Still => {}
                Air::Snow => dot(c, bit.x * w + (at * 0.8 + turn).sin() * 14.0, fall(0.02 + own * 0.03), 2.0 + own * 3.5, rgba(0xFFFFFF, 50 + (own * 90.0) as u8)),
                Air::Fireflies => {
                    let glow = (0.5 + 0.5 * (at * (0.7 + own) + turn).sin()).powi(2);
                    let (x, y) = (bit.x * w + (at * 0.23 + turn).sin() * 40.0, bit.y * h + (at * 0.31 + turn * 2.0).cos() * 28.0);
                    dot(c, x, y, 11.0, rgb(0x6EE7B7).fade(glow * 0.12));
                    dot(c, x, y, 3.0, rgb(0xD9F99D).fade(glow * 0.75));
                }
                Air::Stars if i == 0 => {
                    // One of them falls now and then.
                    const EVERY: f32 = 9.0;
                    let (round, part) = ((at / EVERY).floor(), at % EVERY / 0.9);
                    if part < 1.0 {
                        let (x, y) = (scattered(round as usize, 7) * w * 0.7 + part * 260.0, scattered(round as usize, 8) * h * 0.4 + part * 110.0);
                        (0..14).for_each(|k| dot(c, x - k as f32 * 5.0, y - k as f32 * 2.1, 2.2, rgb(0xE0E7FF).fade((1.0 - part) * (1.0 - k as f32 / 14.0) * 0.8)));
                    }
                }
                Air::Stars => dot(c, bit.x * w, bit.y * h, 1.2 + own * 1.9, rgb(0xE0E7FF).fade(0.2 + 0.5 * (0.5 + 0.5 * (at * (0.6 + own * 1.6) + turn).sin()))),
                Air::Petals => {
                    let (x, y) = (bit.x * w + (at * 0.55 + turn).sin() * 34.0, fall(0.022 + own * 0.022));
                    let (sin, cos) = (at * 0.9 + turn).sin_cos();
                    let size = 4.5 + own * 3.0;
                    let color = rgb(0xF9A8D4).fade(0.22 + own * 0.25);
                    dot(c, x + cos * size * 0.35, y + sin * size * 0.35, size, color);
                    dot(c, x - cos * size * 0.35, y - sin * size * 0.35, size * 0.75, color);
                }
                Air::Rain => {
                    let (x, y) = ((bit.x * w / 26.0).floor() * 26.0 + 13.0, fall(0.05 + own * 0.09));
                    (0..6).for_each(|k| c.fill(Rect::new(x, y - k as f32 * 9.0, 1.5, 7.0), 0.0, rgb(0x22D3EE).fade((0.32 - k as f32 * 0.05) * (0.35 + own * 0.65))));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How well two colours can be told apart, from 1 to 21.
    fn contrast(a: Color, b: Color) -> f32 {
        let light = |color: Color| {
            let part = |x: u8| {
                let x = x as f32 / 255.0;
                if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            };
            let [r, g, b] = [16, 8, 0].map(|shift| part((color.premultiply(1.0) >> shift) as u8));
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_look_can_be_read() {
        for theme in THEMES.iter() {
            let (Some(own), Some(ground)) = (theme.look.as_ref().and_then(|look| look.colours.as_ref()), theme.ground) else { continue };
            for ground in ground.into_iter().chain([own.sheet, own.side, own.raised]) {
                assert!(contrast(rgb(0xF5F5F7), ground) > 7.0, "{}: ink", theme.name);
                assert!(contrast(own.muted, ground) > 4.5, "{}: muted, {}", theme.name, contrast(own.muted, ground));
                assert!(contrast(own.accent, ground) > 4.0, "{}: accent, {}", theme.name, contrast(own.accent, ground));
            }
        }
    }
}
