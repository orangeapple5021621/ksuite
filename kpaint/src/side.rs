//! The column on the right: colours, layers and what was done.

use crate::blend::{from_hsv, light, to_hsv, Blend};
use crate::sizes::thumb;
use crate::ui::*;
use crate::view::{Paint, Target};
use kit::{theme, Align, Canvas, Rect, Style};

pub const WIDE: f32 = 256.0;
const EDGE: f32 = 14.0;
const LAYER: f32 = 46.0;
const STEP: f32 = 26.0;

pub const LAYER_WORK: [(&str, &str); 6] = [("\u{E710}", "New layer"), ("\u{E8C8}", "Duplicate layer"), ("\u{E74A}", "Move up"), ("\u{E74B}", "Move down"), ("\u{F0AE}", "Merge down (Ctrl+M)"), ("\u{E74D}", "Delete layer")];

/// Small pictures of layers, made again when something was done.
#[derive(Default)]
pub struct Thumbs {
    key: (usize, usize, usize, usize),
    pub all: Vec<(usize, usize, Vec<u32>)>,
}

/// A square of colours with one hue, and the place of a colour in it.
#[derive(Default)]
pub struct Square {
    hue: f32,
    size: (usize, usize),
    px: Vec<u32>,
}

impl Paint {
    /// What the square of colours changes now.
    pub fn target(&self) -> u32 {
        let o = &self.taste.options;
        match self.aims_at {
            Target::Front => o.front,
            Target::Back => o.back,
            Target::Knob(at) => self.knob_colour(at),
        }
    }

    pub fn set_target(&mut self, colour: u32) {
        let o = &mut self.taste.options;
        match self.aims_at {
            Target::Front => o.front = colour,
            Target::Back => o.back = colour,
            Target::Knob(at) => return self.set_knob_colour(at, colour),
        }
        self.changed_tool();
    }

    /// Keeps the hue where a colour has none of its own.
    pub fn hsv(&mut self) -> [f32; 3] {
        let colour = self.target() | 0xFF00_0000;
        if from_hsv(self.hue) != colour {
            let new = to_hsv(colour);
            self.hue = [if new[1] > 0.0 && new[2] > 0.0 { new[0] } else { self.hue[0] }, if new[2] > 0.0 { new[1] } else { self.hue[1] }, new[2]];
        }
        self.hue
    }

    pub fn drag_colour(&mut self, hot: Hot, x: f32, y: f32) {
        let area = self.ui.area(hot);
        let (u, v) = (((x - area.x) / area.w).clamp(0.0, 1.0), ((y - area.y) / area.h).clamp(0.0, 1.0));
        let [hue, full, bright] = self.hsv();
        let alpha = self.target() & 0xFF00_0000;
        self.hue = match hot {
            Hot::Square => [hue, u, 1.0 - v],
            Hot::Hue => [u * 5.999, full, bright],
            _ => {
                let colour = self.target() & 0xFF_FFFF | ((u * 255.0 + 0.5) as u32) << 24;
                return self.set_target(colour);
            }
        };
        let colour = from_hsv(self.hue) & 0xFF_FFFF | alpha;
        self.set_target(colour);
    }

    /// The square, and below it the hue and how solid the colour is.
    pub fn picker(&mut self, c: &mut Canvas, (x, y): (f32, f32), wide: f32, tall: f32, alpha: bool) -> f32 {
        let [hue, full, bright] = self.hsv();
        let square = Rect::new(x, y, wide, tall);
        self.ui.add(square, Hot::Square);
        let real = c.grow(square);
        let size = (real.w as usize, real.h as usize);
        if self.square.hue != hue || self.square.size != size {
            let px = (0..size.0 * size.1).map(|i| from_hsv([hue, (i % size.0) as f32 / (size.0 - 1) as f32, 1.0 - (i / size.0) as f32 / (size.1 - 1) as f32]));
            self.square = Square { hue, size, px: px.collect() };
        }
        c.pixels_over(&self.square.px, size.0 as i32, real.x as i32, real.y as i32, 1.0);
        c.stroke(square, 0.0, 1.0, theme::shade(30));
        let at = (x + full * wide, y + (1.0 - bright) * tall);
        let ring = Rect::around(at.0, at.1, 13.0, 13.0);
        c.clipped(square.inset(-7.0), |c| {
            c.stroke(ring, 6.5, 2.5, if light(self.target()) > 150.0 { kit::rgb(0x202024) } else { theme::WHITE });
        });
        let bar = Rect::new(x, y + tall + 9.0, wide, 12.0);
        self.bar(c, bar, Hot::Hue, hue / 5.999, |t| from_hsv([t * 5.999, 1.0, 1.0]));
        if !alpha {
            return tall + 21.0;
        }
        let colour = self.target();
        let bar = Rect::new(x, y + tall + 28.0, wide, 12.0);
        self.bar(c, bar, Hot::Alpha, (colour >> 24) as f32 / 255.0, |t| {
            let square = crate::blend::lay(0xFFFF_FFFF, 0x3000_0000);
            crate::blend::lay(square, colour & 0xFF_FFFF | ((t * 255.0) as u32) << 24)
        });
        tall + 40.0
    }

    fn bar(&mut self, c: &mut Canvas, area: Rect, hot: Hot, part: f32, colour: impl Fn(f32) -> u32) {
        self.ui.add(area.inset(-3.0), hot);
        c.lines(area, |x| {
            let end = (area.h / 2.0 - (x + 0.5).min(area.w - x - 0.5)).max(0.0);
            let less = area.h / 2.0 - ((area.h / 2.0).powi(2) - end * end).max(0.0).sqrt();
            (area.y + less, area.h - less * 2.0, colour_of(colour((x / (area.w - 1.0)).min(1.0))))
        });
        self.ui.knob(c, (area.x + 6.0 + (area.w - 12.0) * part, area.centre().1), 7.0);
    }

    pub fn colours(&mut self, c: &mut Canvas, card: Rect) {
        self.ui.card(c, card);
        let (x, y, wide) = (card.x + EDGE, card.y + EDGE, card.w - EDGE * 2.0);
        let (front, back) = (self.taste.options.front, self.taste.options.back);
        // The one that is meant lies on top.
        let places = [(Hot::Front, front, Rect::new(x, y, 27.0, 27.0), Target::Front), (Hot::Back, back, Rect::new(x + 15.0, y + 13.0, 27.0, 27.0), Target::Back)];
        let order = if self.aims_at == Target::Back { [0, 1] } else { [1, 0] };
        for (hot, colour, area, target) in order.map(|at| places[at]) {
            self.ui.add(area, hot);
            c.fill(area.inset(-2.0), 8.0, theme::card());
            self.ui.colour(c, area, 7.0, colour);
            if self.aims_at == target {
                c.stroke(area.inset(-2.0), 8.5, 1.8, theme::accent());
            }
        }
        self.ui.glyph(c, Rect::new(x + 50.0, y + 8.0, 26.0, 26.0), "\u{E8AB}", 13.0, Hot::Swap, false);
        let target = self.target();
        let hex = if target >> 24 == 255 { format!("{:06X}", target & 0xFF_FFFF) } else { format!("{target:08X}") };
        self.ui.field(c, Rect::new(x + wide - 128.0, y + 7.0, 128.0, 28.0), &hex, Hot::Hex, "hex");
        let down = self.picker(c, (x, y + 52.0), wide, card.h - Self::COLOURS + 112.0, true) + 64.0;
        let step = wide / 12.0;
        for (i, colour) in self.taste.colours.clone().into_iter().enumerate() {
            let area = Rect::new(x + (i % 12) as f32 * step + 1.0, y + down + (i / 12) as f32 * step + 1.0, step - 2.0, step - 2.0);
            let much = self.ui.add(area, Hot::Swatch(i as u8));
            self.ui.colour(c, area.inset(-much), 4.5, colour);
        }
    }

    pub const COLOURS: f32 = 290.0;

    /// Brings the small pictures up to date; the longer side of each has `long` pixels.
    fn thumbs(&mut self, long: usize) {
        let editor = &self.tabs[self.at].editor;
        let picture = &editor.picture;
        let key = (self.tabs[self.at].id, picture.step(), picture.state.layers.iter().map(|layer| layer.id as usize).fold(7, |sum, id| sum * 31 + id), long);
        if self.thumbs.key != key && !editor.is_busy() {
            let (w, h) = (picture.state.w, picture.state.h);
            self.thumbs.key = key;
            self.thumbs.all = picture.state.layers.iter().map(|layer| thumb(|x, y| layer.plane.at(x, y), (w, h), long)).collect();
        }
    }

    pub fn layers(&mut self, c: &mut Canvas, card: Rect) {
        self.thumbs((40.0 * c.scale) as usize);
        self.ui.card(c, card);
        let (x, wide) = (card.x + EDGE, card.w - EDGE * 2.0);
        self.ui.text.draw(c, "Layers", HEAD, (x, card.y + 21.0), Align::Left, theme::ink());
        let state = &self.tabs[self.at].editor.picture.state;
        let (at, count) = (state.at, state.layers.len());
        let (how, strength) = (state.layer().how, state.layer().strength);
        let names: Vec<(String, bool)> = state.layers.iter().map(|layer| (layer.name.clone(), layer.visible)).collect();
        let y = card.y + 38.0;
        self.ui.list(c, Rect::new(x, y, 104.0, 26.0), how.name(), Hot::LayerHow);
        self.ui.slide(c, Rect::new(x + 114.0, y, wide - 114.0 - 46.0, 26.0), strength as f32 / 255.0, Hot::LayerSlide);
        self.ui.number(c, Rect::new(x + wide - 40.0, y + 2.0, 40.0, 22.0), &shown(strength as f32 / 2.55, 0, "%"), Hot::LayerNumber);
        let list = Rect::new(card.x + 6.0, y + 34.0, card.w - 12.0, card.bottom() - y - 34.0 - 38.0);
        let most = (count as f32 * LAYER - list.h).max(0.0);
        self.layer_scroll = self.layer_scroll.clamp(0.0, most);
        let scroll = self.layer_scroll;
        c.clipped(list, |c| {
            for (row, i) in (0..count).rev().enumerate() {
                let area = Rect::new(list.x, list.y + row as f32 * LAYER - scroll, list.w, LAYER - 2.0);
                if area.bottom() < list.y || area.y > list.bottom() {
                    continue;
                }
                let seen = Rect::new(area.x, area.y.max(list.y), area.w, area.bottom().min(list.bottom()) - area.y.max(list.y));
                let much = self.ui.add(seen, Hot::Layer(i));
                if i == at {
                    c.fill(area, 9.0, theme::tint(0.14));
                } else if much > 0.0 {
                    c.fill(area, 9.0, theme::hover().fade(much));
                }
                let (name, visible) = &names[i];
                let eye = Rect::new(area.x + 4.0, area.y + 9.0, 26.0, 26.0);
                if eye.y > list.y - 20.0 {
                    self.ui.glyph(c, eye, if *visible { "\u{E7B3}" } else { "\u{ED1A}" }, 13.0, Hot::Eye(i), false);
                }
                let frame = c.grow(Rect::new(area.x + 34.0, area.y + 4.0, 44.0, 36.0));
                if let Some((w, h, px)) = self.thumbs.all.get(i) {
                    let (tx, ty) = (frame.x + ((frame.w - *w as f32) / 2.0).round(), frame.y + ((frame.h - *h as f32) / 2.0).round());
                    c.exactly(|c| {
                        self.ui.colour(c, Rect::new(tx, ty, *w as f32, *h as f32), 0.0, 0);
                        c.pixels_over(px, *w as i32, tx as i32, ty as i32, if *visible { 1.0 } else { 0.4 });
                    });
                }
                let words = Rect::new(area.x + 86.0, area.y + 9.0, area.w - 92.0, 26.0);
                if self.ui.typing.as_ref().is_some_and(|(hot, _)| *hot == Hot::Name(i)) {
                    self.ui.field(c, words, name, Hot::Name(i), "");
                } else {
                    let ink = if *visible { theme::ink() } else { theme::faint() };
                    self.ui.text.draw_fit(c, name, if i == at { BUTTON } else { PLAIN }, (words.x, words.centre().1), words.w, ink);
                }
            }
        });
        let step = wide / LAYER_WORK.len() as f32;
        for (i, (glyph, _)) in LAYER_WORK.iter().enumerate() {
            let area = Rect::new(x + i as f32 * step + (step - 30.0) / 2.0, card.bottom() - 35.0, 30.0, 28.0);
            let can = match i {
                2 => at + 1 < count,
                3 | 4 => at > 0,
                5 => count > 1,
                _ => true,
            };
            if can {
                self.ui.glyph(c, area, glyph, 13.0, Hot::LayerDo(i as u8), false);
            } else {
                self.ui.dull(c, area, glyph, 13.0);
            }
        }
    }

    /// The layer whose row is at a height, for dragging.
    pub fn layer_at(&self, y: f32) -> usize {
        let count = self.tabs[self.at].editor.picture.state.layers.len();
        let list = self.ui.hot.iter().find(|(_, hot)| matches!(hot, Hot::Layer(i) if i + 1 == count)).map_or(y, |(area, _)| area.y);
        count - 1 - (((y - list) / LAYER).max(0.0) as usize).min(count - 1)
    }

    pub fn history(&mut self, c: &mut Canvas, card: Rect) {
        self.ui.card(c, card);
        let x = card.x + EDGE;
        self.ui.text.draw(c, "History", HEAD, (x, card.y + 21.0), Align::Left, theme::ink());
        let picture = &self.tabs[self.at].editor.picture;
        let now = picture.step();
        let steps: Vec<(String, &'static str)> = picture.steps().map(|(name, glyph)| (name.to_string(), glyph)).collect();
        for (i, (glyph, hot, can)) in [("\u{E7A7}", Hot::Undo, now > 0), ("\u{E7A6}", Hot::Redo, now + 1 < steps.len())].into_iter().enumerate() {
            let area = Rect::new(card.right() - EDGE - 60.0 + i as f32 * 32.0, card.y + 7.0, 28.0, 28.0);
            if can { self.ui.glyph(c, area, glyph, 13.0, hot, false) } else { self.ui.dull(c, area, glyph, 13.0) }
        }
        let list = Rect::new(card.x + 6.0, card.y + 40.0, card.w - 12.0, card.h - 48.0);
        let most = (steps.len() as f32 * STEP - list.h).max(0.0);
        // Follows what is being done, until somebody scrolls.
        if self.seen_step != (self.at, now, steps.len()) {
            self.seen_step = (self.at, now, steps.len());
            let top = now as f32 * STEP;
            self.step_scroll = self.step_scroll.clamp(top + STEP - list.h, top.max(0.0));
        }
        self.step_scroll = self.step_scroll.clamp(0.0, most);
        let scroll = self.step_scroll;
        c.clipped(list, |c| {
            let first = (scroll / STEP) as usize;
            for (i, (name, glyph)) in steps.iter().enumerate().skip(first).take((list.h / STEP) as usize + 2) {
                let area = Rect::new(list.x, list.y + i as f32 * STEP - scroll, list.w, STEP - 1.0);
                let seen = Rect::new(area.x, area.y.max(list.y), area.w, (area.bottom().min(list.bottom()) - area.y.max(list.y)).max(0.0));
                let much = self.ui.add(seen, Hot::Step(i));
                if i == now {
                    c.fill(area, 7.0, theme::tint(0.14));
                } else if much > 0.0 {
                    c.fill(area, 7.0, theme::hover().fade(much));
                }
                let ink = if i > now { theme::faint() } else { theme::ink() };
                self.ui.text.draw(c, glyph, Style::icon(11.0), (area.x + 18.0, area.centre().1), Align::Centre, if i == now { theme::accent() } else { ink });
                self.ui.text.draw_fit(c, name, if i == now { BUTTON } else { SMALL }, (area.x + 34.0, area.centre().1), area.w - 40.0, ink);
            }
        });
    }
}

/// The names of all ways to blend, for a list.
pub fn blends() -> impl Iterator<Item = &'static str> {
    Blend::ALL.iter().map(|(_, name, _)| *name)
}
