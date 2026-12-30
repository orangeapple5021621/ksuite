//! What was drawn on a picture. It stays a list until the picture is saved, so everything can be taken back.

use crate::grab::{both, is_empty, Shot};
use crate::shape::{distance, Cover};
use kit::{rgb, Align, Canvas, Style, Text};
use windows::Win32::Foundation::RECT;

type Spot = (f32, f32);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Pen,
    Marker,
    Arrow,
    Line,
    Box,
    Oval,
    Text,
    Number,
    Hide,
    Rubber,
    Crop,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Mark {
    pub tool: Tool,
    /// The way of a pen, or the two ends of everything else, in the pixels of the picture.
    pub spots: Vec<Spot>,
    pub colour: u32,
    pub wide: f32,
    pub words: String,
    /// The number, or what the hiding of a place begins with.
    pub number: u32,
}

/// Covers a picture for the eye without hiding what is below it, or paints over it.
#[derive(Clone, Copy)]
enum Paint {
    Over,
    Tint,
}

impl Mark {
    /// Everything it paints lies in here.
    pub fn area(&self, text: &mut Text) -> RECT {
        let room = match self.tool {
            Tool::Arrow => self.wide * 4.0,
            Tool::Number => self.wide * 4.0,
            Tool::Hide => 0.0,
            _ => self.wide / 2.0,
        } + 2.0;
        let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in &self.spots {
            (left, top, right, bottom) = (left.min(*x), top.min(*y), right.max(*x), bottom.max(*y));
        }
        if self.tool == Tool::Text {
            let (w, h) = self.text_size(text);
            (right, bottom) = (left + w, top + h);
        }
        if self.spots.is_empty() {
            return RECT::default();
        }
        RECT { left: (left - room).floor() as i32, top: (top - room).floor() as i32, right: (right + room).ceil() as i32, bottom: (bottom + room).ceil() as i32 }
    }

    fn style(&self) -> Style {
        Style::ui(self.letters(), 600)
    }

    /// How large the letters of a text are.
    pub fn letters(&self) -> f32 {
        self.wide * 4.5 + 6.0
    }

    pub fn line_height(&self) -> f32 {
        (self.letters() * 1.35).ceil()
    }

    fn text_size(&self, text: &mut Text) -> (f32, f32) {
        let style = self.style();
        kit::scale::at(1.0, || {
            let wide = self.words.split('\n').map(|line| text.width(line, style)).fold(0.0, f32::max);
            (wide + self.letters(), self.line_height() * self.words.split('\n').count() as f32)
        })
    }

    /// Where the next letter comes, for the caret.
    pub fn caret(&self, text: &mut Text) -> (f32, f32) {
        let last = self.words.split('\n').next_back().unwrap_or_default();
        let (x, y) = self.spots[0];
        let wide = kit::scale::at(1.0, || text.width(last, self.style()));
        (x + wide, y + self.line_height() * (self.words.split('\n').count() - 1) as f32)
    }

    /// How far a place is from what was painted.
    pub fn far(&self, at: Spot, text: &mut Text) -> f32 {
        let ends = |a: Spot, b: Spot| distance(at, a, b) - self.wide / 2.0;
        match self.tool {
            Tool::Pen | Tool::Marker => self.spots.windows(2).map(|pair| ends(pair[0], pair[1])).fold(distance(at, self.spots[0], self.spots[0]), f32::min),
            Tool::Arrow | Tool::Line => ends(self.spots[0], self.spots[1]),
            _ => {
                let area = self.area(text);
                let apart = |low: i32, high: i32, at: f32| (low as f32 - at).max(at - high as f32).max(0.0);
                apart(area.left, area.right, at.0).hypot(apart(area.top, area.bottom, at.1))
            }
        }
    }

    /// Too small to have been meant.
    pub fn is_nothing(&self) -> bool {
        match self.tool {
            Tool::Text => self.words.trim().is_empty(),
            Tool::Number => false,
            Tool::Pen | Tool::Marker => self.spots.is_empty(),
            _ => self.spots.len() < 2 || (self.spots[0].0 - self.spots[1].0).hypot(self.spots[0].1 - self.spots[1].1) < 3.0,
        }
    }

    pub fn paint(&self, shot: &mut Shot, text: &mut Text) {
        let whole = RECT { left: 0, top: 0, right: shot.w, bottom: shot.h };
        if self.spots.is_empty() {
            return;
        }
        match self.tool {
            Tool::Pen | Tool::Marker => {
                let way = smooth(&self.spots);
                let mut cover = Cover::around(&way, self.wide, whole);
                match way[..] {
                    [only] => cover.segment(only, only, self.wide),
                    _ => way.windows(2).for_each(|pair| cover.segment(pair[0], pair[1], self.wide)),
                }
                lay(shot, &cover, self.colour, if self.tool == Tool::Marker { Paint::Tint } else { Paint::Over });
            }
            Tool::Line if self.spots.len() > 1 => {
                let mut cover = Cover::around(&self.spots, self.wide, whole);
                cover.segment(self.spots[0], self.spots[1], self.wide);
                lay(shot, &cover, self.colour, Paint::Over);
            }
            Tool::Arrow if self.spots.len() > 1 => {
                let shape = arrow(self.spots[0], self.spots[1], self.wide);
                let mut cover = Cover::around(&shape, 2.0, whole);
                cover.inside(&shape);
                lay(shot, &cover, self.colour, Paint::Over);
            }
            Tool::Box | Tool::Oval if self.spots.len() > 1 => {
                let way = if self.tool == Tool::Box { corners(self.spots[0], self.spots[1]) } else { oval(self.spots[0], self.spots[1]) };
                let mut cover = Cover::around(&way, self.wide, whole);
                way.windows(2).for_each(|pair| cover.segment(pair[0], pair[1], self.wide));
                lay(shot, &cover, self.colour, Paint::Over);
            }
            Tool::Hide if self.spots.len() > 1 => self.hide(shot),
            Tool::Text => {
                let area = self.area(text);
                let (style, high) = (self.style(), self.line_height());
                write(shot, area, |c| {
                    for (i, line) in self.words.split('\n').enumerate() {
                        let at = (self.spots[0].0 - area.left as f32, self.spots[0].1 - area.top as f32 + (i as f32 + 0.5) * high);
                        text.draw(c, line, style, at, Align::Left, rgb(self.colour));
                    }
                });
            }
            Tool::Number => {
                let ((x, y), round) = (self.spots[0], self.round());
                let mut cover = Cover::around(&[(x, y)], round * 2.0, whole);
                cover.segment((x, y), (x, y), round * 2.0);
                lay(shot, &cover, self.colour, Paint::Over);
                let area = self.area(text);
                let ink = if is_light(self.colour) { 0x16171A } else { 0xFF_FFFF };
                write(shot, area, |c| {
                    let at = (x - area.left as f32, y - area.top as f32 - round * 0.03);
                    text.draw(c, &self.number.to_string(), Style::ui(round * 1.15, 700), at, Align::Centre, rgb(ink));
                });
            }
            _ => {}
        }
    }

    fn round(&self) -> f32 {
        self.wide * 2.2 + 7.0
    }

    /// Coarse squares, none of which has quite the colour that was there: nobody can work out what was below.
    fn hide(&self, shot: &mut Shot) {
        let (a, b) = (self.spots[0], self.spots[1]);
        let area = RECT { left: a.0.min(b.0) as i32, top: a.1.min(b.1) as i32, right: a.0.max(b.0).ceil() as i32, bottom: a.1.max(b.1).ceil() as i32 };
        let area = both(area, RECT { left: 0, top: 0, right: shot.w, bottom: shot.h });
        if is_empty(area) {
            return;
        }
        let side = (self.wide * 3.0).max(14.0) as i32;
        let mut chance = self.number | 1;
        for top in (area.top..area.bottom).step_by(side as usize) {
            for left in (area.left..area.right).step_by(side as usize) {
                let part = both(RECT { left, top, right: left + side, bottom: top + side }, area);
                let (mut sums, mut count) = ([0u32; 3], 0);
                for p in (part.top..part.bottom).flat_map(|y| &shot.row(y)[part.left as usize..part.right as usize]) {
                    sums = [sums[0] + (p & 255), sums[1] + (p >> 8 & 255), sums[2] + (p >> 16 & 255)];
                    count += 1;
                }
                let colour = sums.iter().enumerate().fold(0xFF00_0000, |colour, (i, sum)| {
                    chance ^= chance << 13;
                    chance ^= chance >> 17;
                    chance ^= chance << 5;
                    let off = (chance % 25) as i32 - 12;
                    colour | ((sum / count.max(1)) as i32 + off).clamp(0, 255) as u32 >> 3 << 3 << (i * 8)
                });
                for y in part.top..part.bottom {
                    shot.px[(y * shot.w) as usize..][part.left as usize..part.right as usize].fill(colour);
                }
            }
        }
    }
}

pub fn is_light(colour: u32) -> bool {
    (colour >> 16 & 255) * 299 + (colour >> 8 & 255) * 587 + (colour & 255) * 114 > 170_000
}

fn lay(shot: &mut Shot, cover: &Cover, colour: u32, how: Paint) {
    for y in 0..cover.h {
        let row = &mut shot.px[((cover.y + y) * shot.w + cover.x) as usize..][..cover.w as usize];
        for (p, seen) in row.iter_mut().zip(&cover.mask[(y * cover.w) as usize..]).filter(|(_, seen)| **seen > 0) {
            *p = mixed(*p, colour, *seen as u32, how);
        }
    }
}

fn mixed(p: u32, colour: u32, seen: u32, how: Paint) -> u32 {
    let below = p >> 24;
    let channel = |shift: u32| {
        let (from, to) = (p >> shift & 255, colour >> shift & 255);
        let to = if matches!(how, Paint::Tint) { from * to / 255 } else { to };
        // Where nothing was below, the new colour is all there is.
        let from = if below == 0 { to } else { from };
        (from * (255 - seen) + to * seen + 127) / 255 << shift
    };
    (below + (255 - below) * seen / 255) << 24 | channel(16) | channel(8) | channel(0)
}

/// Draws letters onto the picture.
fn write(shot: &mut Shot, area: RECT, draw: impl FnOnce(&mut Canvas)) {
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    if w <= 0 || h <= 0 || w > 20_000 || h > 20_000 {
        return;
    }
    let mut canvas = Canvas::exact(w, h);
    kit::scale::at(1.0, || draw(&mut canvas));
    let seen = both(area, RECT { left: 0, top: 0, right: shot.w, bottom: shot.h });
    for y in seen.top..seen.bottom {
        for x in seen.left..seen.right {
            let ink = canvas.pixels()[((y - area.top) * w + x - area.left) as usize];
            let part = ink >> 24;
            if part > 0 {
                let whole = [16, 8, 0].iter().fold(0, |all, shift| all | ((ink >> shift & 255) * 255 / part).min(255) << shift);
                let p = &mut shot.px[(y * shot.w + x) as usize];
                *p = mixed(*p, whole, part, Paint::Over);
            }
        }
    }
}

/// Rounds the corners between places that the mouse reported.
fn smooth(spots: &[Spot]) -> Vec<Spot> {
    if spots.len() < 3 {
        return spots.to_vec();
    }
    let half = |a: Spot, b: Spot| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let mut way = vec![spots[0]];
    for three in spots.windows(3) {
        let (from, over, to) = (half(three[0], three[1]), three[1], half(three[1], three[2]));
        let steps = (((to.0 - from.0).hypot(to.1 - from.1)) / 4.0).ceil().clamp(1.0, 24.0) as i32;
        way.extend((0..steps).map(|i| {
            let t = i as f32 / steps as f32;
            let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
            (from.0 * a + over.0 * b + to.0 * c, from.1 * a + over.1 * b + to.1 * c)
        }));
    }
    way.push(spots[spots.len() - 1]);
    way
}

/// Grows from its tail towards a pointed head.
fn arrow(from: Spot, to: Spot, wide: f32) -> Vec<Spot> {
    let long = (to.0 - from.0).hypot(to.1 - from.1).max(0.01);
    let (along, across) = (((to.0 - from.0) / long, (to.1 - from.1) / long), (-(to.1 - from.1) / long, (to.0 - from.0) / long));
    let head = (wide * 4.2).min(long * 0.7);
    let at = |far: f32, off: f32| (from.0 + along.0 * far + across.0 * off, from.1 + along.1 * far + across.1 * off);
    let neck = long - head * 0.82;
    vec![at(0.0, wide * 0.18), at(neck, wide * 0.55), at(long - head, head * 0.52), at(long, 0.0), at(long - head, -head * 0.52), at(neck, -wide * 0.55), at(0.0, -wide * 0.18)]
}

fn corners(a: Spot, b: Spot) -> Vec<Spot> {
    vec![a, (b.0, a.1), b, (a.0, b.1), a]
}

fn oval(a: Spot, b: Spot) -> Vec<Spot> {
    let (cx, cy, w, h) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, (b.0 - a.0).abs() / 2.0, (b.1 - a.1).abs() / 2.0);
    let steps = ((w + h) / 4.0).clamp(24.0, 240.0) as i32;
    (0..=steps).map(|i| i as f32 / steps as f32 * std::f32::consts::TAU).map(|turn| (cx + w * turn.cos(), cy + h * turn.sin())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn mark(tool: Tool, spots: &[Spot]) -> Mark {
        Mark { tool, spots: spots.to_vec(), colour: 0xE5_3935, wide: 6.0, words: "Hello".into(), number: 7 }
    }

    fn paper() -> Shot {
        Shot { w: 200, h: 120, px: vec![0xFFFF_FFFF; 200 * 120] }
    }

    #[test]
    fn marks_paint_only_inside_their_area() {
        let mut text = Text::new();
        for tool in [Tool::Pen, Tool::Marker, Tool::Arrow, Tool::Line, Tool::Box, Tool::Oval, Tool::Text, Tool::Number, Tool::Hide] {
            let (mut shot, mark) = (paper(), mark(tool, &[(50.0, 40.0), (120.0, 90.0)]));
            mark.paint(&mut shot, &mut text);
            let area = mark.area(&mut text);
            let mut touched = 0;
            for (i, p) in shot.px.iter().enumerate().filter(|(_, p)| **p != 0xFFFF_FFFF) {
                let (x, y) = (i as i32 % 200, i as i32 / 200);
                assert!(x >= area.left && x < area.right && y >= area.top && y < area.bottom, "{tool:?} at {x} {y}, not in {area:?}");
                assert_eq!(p >> 24, 255);
                touched += 1;
            }
            assert!(touched > 60, "{tool:?} painted {touched}");
        }
    }

    #[test]
    fn marks_reach_over_the_edge() {
        let mut text = Text::new();
        for tool in [Tool::Pen, Tool::Arrow, Tool::Oval, Tool::Text, Tool::Number, Tool::Hide] {
            mark(tool, &[(-50.0, -40.0), (500.0, 300.0)]).paint(&mut paper(), &mut text);
            mark(tool, &[(900.0, 900.0), (950.0, 990.0)]).paint(&mut paper(), &mut text);
        }
    }

    #[test]
    fn what_is_hidden_is_gone() {
        let mut shot = paper();
        (0..shot.px.len()).filter(|i| i % 3 == 0).for_each(|i| shot.px[i] = 0xFF00_0000);
        let mut other = shot.clone();
        let mut hide = mark(Tool::Hide, &[(0.0, 0.0), (200.0, 120.0)]);
        hide.paint(&mut shot, &mut Text::new());
        let colours: std::collections::HashSet<u32> = shot.px.iter().copied().collect();
        assert!(colours.len() < 200, "{}", colours.len());
        hide.number = 99;
        hide.paint(&mut other, &mut Text::new());
        assert_ne!(shot, other, "the same colours every time could be looked up");
    }

    #[test]
    fn a_marker_leaves_letters_readable() {
        assert_eq!((mixed(0xFF00_0000, 0xFF_EB3B, 255, Paint::Tint), mixed(0xFFFF_FFFF, 0xFF_EB3B, 255, Paint::Tint)), (0xFF00_0000, 0xFFFF_EB3B));
        assert_eq!((mixed(0, 0x12_3456, 255, Paint::Over), mixed(0, 0x12_3456, 128, Paint::Over)), (0xFF12_3456, 0x8012_3456));
        assert!(is_light(0xFF_EB3B) && !is_light(0x1E_88E5));
    }

    #[test]
    fn the_rubber_finds_what_it_touches() {
        let mut text = Text::new();
        let line = mark(Tool::Line, &[(10.0, 10.0), (110.0, 10.0)]);
        assert!(line.far((60.0, 12.0), &mut text) < 1.0 && line.far((60.0, 40.0), &mut text) > 20.0);
        assert!(mark(Tool::Text, &[(20.0, 20.0)]).far((30.0, 30.0), &mut text) == 0.0);
        assert!(mark(Tool::Box, &[(5.0, 5.0), (6.0, 6.0)]).is_nothing() && !line.is_nothing());
    }
}
