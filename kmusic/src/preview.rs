//! A small picture of Spotify in a look, drawn by us, so that a look is seen before anything is changed.

use crate::dress::{self, light, Palette};
use crate::look::Look;
use kit::{rgb, theme, Align, Canvas, Rect, Sprite, Style, Text};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// How wide the picture is that all sizes here are meant for.
const WIDE: f32 = 316.0;
/// How high it is for its width.
pub const SHAPE: f32 = 0.66;
/// How wide Spotify's window is that the small one stands for.
const REAL: f32 = 1360.0;
const SHARP: i32 = 480;
const SONGS: [&str; 5] = ["Orange skies", "Slow morning", "Paper boats", "Long way home", "Northern lights"];

type Layers = Option<(Rc<Sprite>, Rc<Sprite>)>;

/// The pictures that looks want, read one after the other beside the window.
struct Pictures {
    known: HashMap<String, Option<Sprite>>,
    ask: Sender<String>,
    read: Receiver<(String, Option<Sprite>)>,
}

pub struct Preview {
    pictures: Pictures,
    /// What lies behind the panels, sharp and frosted, for looks that were drawn before.
    layers: HashMap<String, Layers>,
    covers: [Sprite; SONGS.len()],
}

impl Pictures {
    fn new(window: HWND, message: u32) -> Self {
        let ((ask, asked), (tell, read)) = (channel::<String>(), channel());
        let window = window.0 as isize;
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            for name in asked {
                let first = dress::pictures(&Look::of(&[("behind", "my own"), ("picture", &name)])).into_iter().next();
                let picture = first.and_then(|file| kit::icon::thumbnail(&file.to_string_lossy(), SHARP));
                let _ = tell.send((name, picture));
                let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), message, WPARAM(0), LPARAM(0)) };
            }
        });
        Self { known: HashMap::new(), ask, read }
    }

    fn get(&mut self, name: &str) -> Option<&Sprite> {
        if !self.known.contains_key(name) {
            self.known.insert(name.into(), None);
            let _ = self.ask.send(name.into());
        }
        self.known.get(name)?.as_ref()
    }
}

impl Preview {
    pub fn new(window: HWND, message: u32) -> Self {
        const HUES: [(u32, u32); SONGS.len()] = [(0xFF7A1A, 0x7B2FF7), (0x2BC0E4, 0xEAECC6), (0xF9D976, 0xF39F86), (0x134E5E, 0x71B280), (0x5B247A, 0x1BCEDF)];
        Self { pictures: Pictures::new(window, message), layers: HashMap::new(), covers: HUES.map(|(from, to)| cover(from, to)) }
    }

    /// Takes in pictures that were read since. Returns true if there were any.
    pub fn arrived(&mut self) -> bool {
        let new: Vec<_> = self.pictures.read.try_iter().collect();
        if !new.is_empty() {
            self.layers.clear();
        }
        new.into_iter().map(|(name, picture)| self.pictures.known.insert(name, picture)).count() > 0
    }

    /// Waits for a picture, for drawings that nobody looks at while they are made.
    pub fn wait(&mut self, look: &Look) {
        if look.get("behind") == "my own" && self.pictures.get(look.get("picture")).is_none() {
            if let Ok((name, picture)) = self.pictures.read.recv_timeout(std::time::Duration::from_secs(3)) {
                self.pictures.known.insert(name, picture);
            }
        }
    }

    /// Looks at the picture once more, as the file may be another one by now.
    pub fn forget(&mut self, picture: &str) {
        self.pictures.known.remove(picture);
        self.layers.clear();
    }

    fn layers(&mut self, look: &Look, palette: &Palette, size: (usize, usize)) -> Layers {
        const MOST: usize = 60;
        let key = format!("{size:?}{}", look.text());
        if let Some(known) = self.layers.get(&key) {
            return known.clone();
        }
        let made = self.behind(look, palette, size).map(|px| {
            let frosted = softened(&px, size.0, look.number("frosted") * size.0 as f32 / REAL);
            (Rc::new(squared(&px, size)), Rc::new(squared(&frosted, size)))
        });
        if self.layers.len() > MOST {
            self.layers.clear();
        }
        self.layers.insert(key, made.clone());
        made
    }

    fn behind(&mut self, look: &Look, palette: &Palette, size: (usize, usize)) -> Option<Vec<u32>> {
        let mut px = match look.get("behind") {
            "two colours" => gradient(size, dress::two_colours(look), look.number("direction")),
            "the cover" => fitted(&self.covers[0], size, "fill", palette.page),
            "my own" => fitted(self.pictures.get(look.get("picture"))?, size, look.get("fit"), palette.page),
            _ => return None,
        };
        if look.get("behind") != "two colours" {
            px = softened(&px, size.0, look.number("blur") * size.0 as f32 / REAL);
        }
        let (bright, full) = (look.number("brightness") / 100.0, look.number("colourfulness") / 100.0);
        for p in &mut px {
            let parts = [16, 8, 0].map(|shift| (*p >> shift & 255) as f32);
            let grey = parts[0] * 0.213 + parts[1] * 0.715 + parts[2] * 0.072;
            *p = parts.iter().fold(255, |all, part| all << 8 | ((grey + (part - grey) * full) * bright).clamp(0.0, 255.0) as u32);
        }
        Some(px)
    }

    pub fn draw(&mut self, c: &mut Canvas, text: &mut Text, area: Rect, look: &Look, font: Option<&'static str>) {
        let u = area.w / WIDE;
        let mut p = dress::palette(look);
        if look.is("accent from the cover") && !look.is_original() {
            p.accent = 0xE0559A;
        }
        let (round, gap) = (look.number("rounding") * 0.36 * u, (1.0 + look.number("gap") * 0.34) * u);
        let real = c.grow(area);
        let layers = self.layers(look, &p, (real.w.round() as usize, real.h.round() as usize));
        let solid = if layers.is_some() { look.number("solid") / 100.0 } else { 1.0 };
        c.fill(area, 12.0, rgb(p.page));
        if let Some((sharp, _)) = &layers {
            c.cover(sharp, area, 12.0, 1.0);
        }
        let edge = match look.get("edges") {
            "none" => None,
            "strong" => Some((1.5, 0.26)),
            "dashed" => Some((1.0, 0.36)),
            _ => Some((1.0, 0.09)),
        };
        let panel = |c: &mut Canvas, r: Rect, round: f32| {
            if let Some((_, frosted)) = layers.as_ref().filter(|_| solid < 1.0) {
                let inside = r.inset(round * 0.3);
                c.clipped(inside, |c| c.cover(frosted, area, 0.0, 1.0));
            }
            c.fill(r, round, rgb(p.card).fade(solid));
            if let Some((wide, strong)) = edge {
                c.stroke(r, round, wide, rgb(p.ink).fade(strong));
            }
        };
        let pill = |c: &mut Canvas, x: f32, y: f32, long: f32, high: f32, ink: u32, strong: f32| c.fill(Rect::new(x, y - high / 2.0, long, high), high / 2.0, rgb(ink).fade(strong));
        let cover_round = |side: f32| match look.get("covers") {
            "square" => 0.0,
            "round" => side / 2.0,
            _ => round.min(4.0 * u),
        };

        let top = area.y + 15.0 * u;
        c.fill(Rect::around(area.x + WIDE * u * 0.5 - 52.0 * u, top, 15.0 * u, 15.0 * u), 7.5 * u, rgb(p.card));
        c.fill(Rect::around(area.x + WIDE * u * 0.5 + 6.0 * u, top, 92.0 * u, 15.0 * u), 7.5 * u, rgb(p.card));
        pill(c, area.x + WIDE * u * 0.5 - 30.0 * u, top, 38.0 * u, 2.6 * u, p.quiet, 0.6);
        c.fill(Rect::around(area.right() - 16.0 * u, top, 13.0 * u, 13.0 * u), 6.5 * u, rgb(p.accent));

        let is_floating = look.get("player") == "floating";
        let player = 31.0 * u;
        let bottom = area.bottom() - player - if is_floating { 8.0 * u } else { 0.0 };
        let left = Rect::new(area.x + gap, area.y + 29.0 * u, 74.0 * u, bottom - area.y - 29.0 * u);
        let main = Rect::new(left.right() + gap, left.y, area.right() - left.right() - gap * 2.0, left.h);
        panel(c, left, round);
        panel(c, main, round);

        let step = 20.0 * u;
        for i in 0..((left.h - 6.0 * u) / step) as usize {
            let (y, side) = (left.y + 13.0 * u + i as f32 * step, 13.0 * u);
            c.picture(&self.covers[(i + 1) % SONGS.len()], Rect::around(left.x + 12.0 * u, y, side, side), cover_round(side), 1.0);
            pill(c, left.x + 23.0 * u, y - 3.0 * u, [36.0, 28.0, 40.0, 24.0, 32.0][i % 5] * u, 3.0 * u, p.ink, 0.85);
            pill(c, left.x + 23.0 * u, y + 3.0 * u, [20.0, 26.0, 18.0, 22.0, 16.0][i % 5] * u, 2.4 * u, p.quiet, 0.8);
        }

        let side = 46.0 * u;
        let art = Rect::new(main.x + 10.0 * u, main.y + 10.0 * u, side, side);
        c.picture(&self.covers[0], art, cover_round(side), 1.0);
        let grown = look.number("size") / 100.0;
        let style = |size: f32, weight: u16| {
            let weight = if look.is("thick") { 700 } else { weight };
            font.map_or(Style::ui(size * grown, weight), |font| Style::family(font, size * grown))
        };
        c.clipped(main, |c| {
            let x = art.right() + 9.0 * u;
            text.draw(c, "Late drive", style(20.0 * u, 700), (x, art.y + 15.0 * u), Align::Left, rgb(p.ink));
            text.draw(c, "Your playlist, 12 songs", style(8.0 * u, 400), (x, art.y + 32.0 * u), Align::Left, rgb(p.quiet));
            let play = Rect::around(main.right() - 18.0 * u, art.bottom() - 8.0 * u, 20.0 * u, 20.0 * u);
            c.fill(play, 10.0 * u, rgb(p.accent));
            let on = if light(p.accent) > 0.72 { rgb(0x000000) } else { theme::WHITE };
            text.draw(c, "\u{F5B0}", Style::icon(8.0 * u), (play.centre().0 + 0.5 * u, play.centre().1), Align::Centre, on);
            for (i, song) in SONGS.iter().enumerate() {
                let y = art.bottom() + 16.0 * u + i as f32 * 17.0 * u;
                if y + 8.0 * u > main.bottom() {
                    break;
                }
                let side = 12.0 * u;
                c.picture(&self.covers[i], Rect::around(main.x + 16.0 * u, y, side, side), cover_round(side), 1.0);
                text.draw(c, song, style(8.0 * u, 500), (main.x + 27.0 * u, y - 0.5 * u), Align::Left, rgb(if i == 0 { p.accent } else { p.ink }));
                pill(c, main.x + main.w * 0.55, y, [40.0, 30.0, 46.0, 34.0, 38.0][i] * u, 2.6 * u, p.quiet, 0.7);
                pill(c, main.right() - 24.0 * u, y, 12.0 * u, 2.6 * u, p.quiet, 0.7);
            }
        });

        let bar = if is_floating { Rect::new(area.x + 12.0 * u, bottom + 3.0 * u, area.w - 24.0 * u, player - 1.0 * u) } else { Rect::new(area.x, bottom, area.w, player) };
        if is_floating {
            panel(c, bar, (round * 1.3).min(bar.h / 2.0));
        }
        let (y, side) = (bar.centre().1, 19.0 * u);
        c.picture(&self.covers[0], Rect::around(bar.x + 17.0 * u, y, side, side), if look.is("turning cover") { side / 2.0 } else { cover_round(side) }, 1.0);
        pill(c, bar.x + 32.0 * u, y - 3.0 * u, 34.0 * u, 3.0 * u, p.ink, 0.85);
        pill(c, bar.x + 32.0 * u, y + 3.5 * u, 22.0 * u, 2.4 * u, p.quiet, 0.8);
        let middle = bar.centre().0;
        c.fill(Rect::around(middle, y - 4.0 * u, 11.0 * u, 11.0 * u), 5.5 * u, rgb(p.ink));
        pill(c, middle - 46.0 * u, y + 7.5 * u, 92.0 * u, 2.4 * u, p.quiet, 0.4);
        pill(c, middle - 46.0 * u, y + 7.5 * u, 38.0 * u, 2.4 * u, p.accent, 1.0);
        pill(c, bar.right() - 44.0 * u, y, 32.0 * u, 2.4 * u, p.quiet, 0.6);
    }
}

/// A cover for a song that doesn't exist: two colours and a sun.
fn cover(from: u32, to: u32) -> Sprite {
    const SIDE: usize = 96;
    let px = (0..SIDE * SIDE).map(|i| {
        let (x, y) = ((i % SIDE) as f32 / SIDE as f32, (i / SIDE) as f32 / SIDE as f32);
        let ground = rgb(from).towards(rgb(to), (x * 0.4 + y * 0.6).clamp(0.0, 1.0));
        let far = ((x - 0.62).powi(2) + (y - 0.4).powi(2)).sqrt();
        let sun = ((0.24 - far) * SIDE as f32 + 0.5).clamp(0.0, 1.0);
        0xFF00_0000 | ground.towards(rgb(0xFFFFFF), sun * 0.55).rgb
    });
    Sprite::new(SIDE, px.collect())
}

fn gradient((w, h): (usize, usize), [from, to]: [u32; 2], direction: f32) -> Vec<u32> {
    // As in style sheets: up is 0, and it turns to the right.
    let (dx, dy) = (direction.to_radians().sin(), -direction.to_radians().cos());
    let long = (w as f32 * dx).abs() + (h as f32 * dy).abs();
    (0..w * h).map(|i| {
        let (x, y) = ((i % w) as f32 - w as f32 / 2.0, (i / w) as f32 - h as f32 / 2.0);
        0xFF00_0000 | rgb(from).towards(rgb(to), ((x * dx + y * dy) / long + 0.5).clamp(0.0, 1.0)).rgb
    }).collect()
}

/// The part of a sprite that has a picture, as x, y, width and height. Pictures sit in the middle of a square.
fn shape(s: &Sprite) -> [f32; 4] {
    let middle = s.size / 2;
    let count = |at: &dyn Fn(usize) -> usize| (0..s.size).filter(|i| s.px[at(*i)] >> 24 > 0).count().max(1) as f32;
    let (w, h) = (count(&|x| middle * s.size + x), count(&|y| y * s.size + middle));
    [(s.size as f32 - w) / 2.0, (s.size as f32 - h) / 2.0, w, h]
}

fn fitted(s: &Sprite, (w, h): (usize, usize), fit: &str, ground: u32) -> Vec<u32> {
    let [left, top, wide, high] = shape(s);
    let (across, down) = (w as f32 / wide, h as f32 / high);
    let (sx, sy) = match fit {
        "stretch" => (across, down),
        "whole" => (across.min(down), across.min(down)),
        // As large as it is in the real window.
        "tile" => (0.25, 0.25),
        _ => (across.max(down), across.max(down)),
    };
    let is_tile = fit == "tile";
    (0..w * h).map(|i| {
        let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        let (x, y) = if is_tile { ((x / sx) % wide, (y / sy) % high) } else { ((x - w as f32 / 2.0) / sx + wide / 2.0, (y - h as f32 / 2.0) / sy + high / 2.0) };
        if x < 0.0 || y < 0.0 || x >= wide || y >= high {
            return 0xFF00_0000 | ground;
        }
        let [px, py] = [left + x, top + y].map(|at| (at as usize).min(s.size - 1));
        0xFF00_0000 | s.px[py * s.size + px]
    }).collect()
}

/// Three soft passes in both directions look like a real blur.
fn softened(px: &[u32], w: usize, blur: f32) -> Vec<u32> {
    let reach = (blur * 0.9).round() as usize;
    if reach == 0 || w == 0 {
        return px.to_vec();
    }
    let h = px.len() / w;
    let mut out = px.to_vec();
    for _ in 0..3 {
        out = pass(&out, h, w, w, 1, reach);
        out = pass(&out, w, h, 1, w, reach);
    }
    out
}

/// One pass along lines: `next` leads from line to line, `step` along one of them.
fn pass(px: &[u32], lines: usize, long: usize, next: usize, step: usize, reach: usize) -> Vec<u32> {
    let mut out = vec![0; px.len()];
    let parts = |p: u32| [p >> 16 & 255, p >> 8 & 255, p & 255];
    for line in 0..lines {
        let at = |i: isize| parts(px[line * next + i.clamp(0, long as isize - 1) as usize * step]);
        let mut sum = [0u32; 3];
        for i in -(reach as isize)..=reach as isize {
            at(i).iter().zip(&mut sum).for_each(|(part, sum)| *sum += part);
        }
        let count = reach as u32 * 2 + 1;
        for i in 0..long {
            out[line * next + i * step] = sum.iter().fold(255, |all, sum| all << 8 | (sum + count / 2) / count);
            let (old, new) = (at(i as isize - reach as isize), at(i as isize + reach as isize + 1));
            (0..3).for_each(|n| sum[n] = sum[n] + new[n] - old[n]);
        }
    }
    out
}

/// Puts a picture into the middle of a square, as sprites are.
fn squared(px: &[u32], (w, h): (usize, usize)) -> Sprite {
    let side = w.max(h);
    let mut all = vec![0; side * side];
    let (left, top) = ((side - w) / 2, (side - h) / 2);
    for (y, line) in px.chunks_exact(w).enumerate() {
        all[(top + y) * side + left..][..w].copy_from_slice(line);
    }
    Sprite::new(side, all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blurring_keeps_the_light_and_the_size() {
        let mut px = vec![0xFF000000; 40 * 20];
        for (x, y) in (16..24).flat_map(|x| (6..14).map(move |y| (x, y))) {
            px[y * 40 + x] = 0xFFFFFFFF;
        }
        let soft = softened(&px, 40, 3.0);
        let sum = |px: &[u32]| px.iter().map(|p| p & 255).sum::<u32>() as f32;
        assert!(soft.len() == 800 && soft[10 * 40 + 20] & 255 < 230 && soft[10 * 40 + 13] & 255 > 10);
        assert!((sum(&soft) / sum(&px) - 1.0).abs() < 0.05);
        assert_eq!(softened(&[0xFF336699; 50], 10, 4.0), vec![0xFF336699; 50]);
    }

    #[test]
    fn pictures_fit_like_they_do_in_spotify() {
        // Twice as wide as high, red on the left and blue on the right.
        let picture: Vec<u32> = (0..20 * 10).map(|i| if i % 20 < 10 { 0xFFFF0000 } else { 0xFF0000FF }).collect();
        let s = squared(&picture, (20, 10));
        assert_eq!(shape(&s), [0.0, 5.0, 20.0, 10.0]);
        let whole = fitted(&s, (20, 20), "whole", 0x00FF00);
        assert_eq!((whole[0], whole[10 * 20], whole[10 * 20 + 19]), (0xFF00FF00, 0xFFFF0000, 0xFF0000FF));
        for fit in ["fill", "stretch", "tile"] {
            assert!(!fitted(&s, (20, 20), fit, 0x00FF00).contains(&0xFF00FF00), "{fit} leaves nothing empty");
        }
    }

    #[test]
    fn colours_run_the_way_they_should() {
        let down = gradient((4, 10), [0x000000, 0xFFFFFF], 180.0);
        assert!(down[0] & 255 < 30 && down[39] & 255 > 225 && down[0] == down[3]);
        let right = gradient((10, 4), [0x000000, 0xFFFFFF], 90.0);
        assert!(right[0] & 255 < 30 && right[9] & 255 > 225 && right[0] == right[30]);
    }
}
