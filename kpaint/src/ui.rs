//! What buttons, sliders and fields look like, and where on the window they are.

use crate::editor::Tool;
use crate::sets::Set;
use kit::{theme, Align, Canvas, Color, Input, Rect, Style, Text};
use std::collections::HashMap;

pub const TITLE: Style = Style::ui(15.0, 600);
pub const HEAD: Style = Style::ui(13.0, 600);
pub const PLAIN: Style = Style::ui(13.0, 400);
pub const SMALL: Style = Style::ui(12.0, 400);
pub const BUTTON: Style = Style::ui(12.5, 600);

/// Everything that can be clicked.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Hot {
    Menu(u8),
    Tab(usize),
    CloseTab(usize),
    NewTab,
    Minimise,
    Maximise,
    Close,
    Stage,
    Tool(Tool),
    Slide(Set),
    Number(Set),
    Switch(Set),
    List(Set),
    Row(Set, u8),
    // Colours
    Front,
    Back,
    Swap,
    Square,
    Hue,
    Alpha,
    Hex,
    Swatch(u8),
    // Layers
    Layer(usize),
    Eye(usize),
    Name(usize),
    LayerDo(u8),
    LayerHow,
    LayerSlide,
    LayerNumber,
    Step(usize),
    Undo,
    Redo,
    // Panels
    Knob(u8),
    KnobNumber(u8),
    KnobSwitch(u8),
    KnobPart(u8, u8),
    KnobList(u8),
    KnobAngle(u8),
    KnobSpot(u8),
    KnobColour(u8),
    KnobSeed(u8),
    Curve,
    CurvePart(u8),
    Level(u8),
    LevelAuto,
    Field(u8),
    Part(u8, u8),
    Tick(u8),
    Anchor(u8),
    Quality,
    Preview,
    Again,
    Cancel,
    Done,
    // Below
    ZoomSlide,
    ZoomNumber,
    ZoomOut,
    ZoomIn,
    Fit,
    Answer(u8),
}

#[derive(Default)]
pub struct Ui {
    pub text: Text,
    pub hot: Vec<(Rect, Hot)>,
    pub over: Option<Hot>,
    pub held: Option<Hot>,
    /// A field that is being written in.
    pub typing: Option<(Hot, Input)>,
    glow: HashMap<Hot, f32>,
    dt: f32,
    pub moving: bool,
}

impl Ui {
    pub fn begin(&mut self, dt: f32) {
        self.hot.clear();
        (self.dt, self.moving) = (dt, false);
        self.glow.retain(|hot, much| *much > 0.0 || self.over == Some(*hot));
    }

    pub fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    pub fn area(&self, hot: Hot) -> Rect {
        self.hot.iter().rev().find(|(_, own)| *own == hot).map_or(Rect::new(0.0, 0.0, 0.0, 0.0), |(area, _)| *area)
    }

    /// Makes a place clickable and says how much the mouse is felt there, from 0 to 1.
    pub fn add(&mut self, area: Rect, hot: Hot) -> f32 {
        self.hot.push((area, hot));
        let goal = (self.over == Some(hot) && self.held.is_none_or(|held| held == hot)) as u8 as f32;
        let much = self.glow.entry(hot).or_insert(0.0);
        *much += (goal - *much) * (1.0 - (-self.dt * 18.0).exp());
        if (*much - goal).abs() < 0.02 {
            *much = goal;
        } else {
            self.moving = true;
        }
        *much
    }

    fn ground(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot, on: bool) {
        let much = self.add(area, hot);
        if on {
            c.fill(area, radius, theme::tint(0.16));
        }
        if much > 0.0 {
            let color = if self.held == Some(hot) { theme::press() } else { theme::hover() };
            c.fill(area, radius, color.fade(much));
        }
    }

    pub fn glyph(&mut self, c: &mut Canvas, area: Rect, glyph: &str, size: f32, hot: Hot, on: bool) {
        self.ground(c, area, 7.0, hot, on);
        let (x, y) = area.centre();
        self.text.draw(c, glyph, Style::icon(size), (x, y), Align::Centre, if on { theme::accent() } else { theme::ink() });
    }

    /// The same, but nothing happens there now.
    pub fn dull(&mut self, c: &mut Canvas, area: Rect, glyph: &str, size: f32) {
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, theme::faint());
    }

    pub fn tool(&mut self, c: &mut Canvas, area: Rect, tool: Tool, on: bool) {
        self.ground(c, area, 9.0, Hot::Tool(tool), on);
        crate::icons::draw(c, tool, area.centre(), if on { theme::accent() } else { theme::ink() });
    }

    pub fn word(&mut self, c: &mut Canvas, area: Rect, words: &str, hot: Hot, on: bool) {
        self.ground(c, area, 7.0, hot, false);
        if on {
            c.fill(area, 7.0, theme::press());
        }
        self.text.draw(c, words, PLAIN, area.centre(), Align::Centre, theme::ink());
    }

    pub fn button(&mut self, c: &mut Canvas, area: Rect, words: &str, hot: Hot, strong: bool) {
        let much = self.add(area, hot);
        let (ground, ink) = if strong { (theme::accent(), theme::WHITE) } else { (theme::shade(12), theme::ink()) };
        c.fill(area, 9.0, ground);
        if much > 0.0 {
            c.fill(area, 9.0, theme::shade(if self.held == Some(hot) { 30 } else { 16 }).fade(much));
        }
        self.text.draw(c, words, BUTTON, area.centre(), Align::Centre, ink);
    }

    pub fn label(&mut self, c: &mut Canvas, words: &str, (x, y): (f32, f32)) -> f32 {
        self.text.draw(c, words, SMALL, (x, y), Align::Left, theme::muted())
    }

    /// A line with a knob at `part` of its length.
    pub fn slide(&mut self, c: &mut Canvas, area: Rect, part: f32, hot: Hot) {
        let much = self.add(Rect::new(area.x - 6.0, area.y, area.w + 12.0, area.h), hot);
        let y = area.centre().1;
        let x = area.x + 7.0 + (area.w - 14.0) * part.clamp(0.0, 1.0);
        c.fill(Rect::new(area.x, y - 2.0, area.w, 4.0), 2.0, theme::shade(26));
        c.fill(Rect::new(area.x, y - 2.0, x - area.x, 4.0), 2.0, theme::accent());
        self.knob(c, (x, y), 6.5 + much * 0.8);
    }

    pub fn knob(&mut self, c: &mut Canvas, (x, y): (f32, f32), radius: f32) {
        let area = Rect::around(x, y, radius * 2.0, radius * 2.0);
        c.shadow(area, radius, 4.0, kit::rgba(0x000000, 60));
        c.fill(area, radius, theme::WHITE);
        c.stroke(area, radius, 1.0, kit::rgba(0x000000, 26));
    }

    /// A number that can be clicked to write another one.
    pub fn number(&mut self, c: &mut Canvas, area: Rect, shown: &str, hot: Hot) {
        let much = self.add(area, hot);
        if self.typing.as_ref().is_some_and(|(own, _)| *own == hot) {
            return self.field(c, area, "", hot, "");
        }
        c.fill(area, 6.0, theme::shade(9).towards(theme::shade(20), much));
        self.text.draw(c, shown, SMALL, area.centre(), Align::Centre, theme::ink());
    }

    /// A field for words or numbers. `hint` is shown behind it.
    pub fn field(&mut self, c: &mut Canvas, area: Rect, shown: &str, hot: Hot, hint: &str) {
        self.add(area, hot);
        let is_open = self.typing.as_ref().is_some_and(|(own, _)| *own == hot);
        c.fill(area, 7.0, if is_open { theme::raised() } else { theme::shade(9) });
        if is_open {
            c.stroke(area, 7.0, 1.5, theme::accent());
        }
        let inner = Rect::new(area.x + 8.0, area.y, area.w - 16.0, area.h);
        let wide = if hint.is_empty() { 0.0 } else { self.text.draw(c, hint, SMALL, (inner.right(), area.centre().1), Align::Right, theme::muted()) + 6.0 };
        let inner = Rect { w: inner.w - wide, ..inner };
        match &self.typing {
            Some((own, input)) if *own == hot => input.draw(c, &mut self.text, SMALL, inner, theme::ink()),
            _ => _ = self.text.draw_fit(c, shown, SMALL, (inner.x, area.centre().1), inner.w, theme::ink()),
        }
    }

    pub fn list(&mut self, c: &mut Canvas, area: Rect, shown: &str, hot: Hot) {
        let much = self.add(area, hot);
        c.fill(area, 7.0, theme::shade(9).towards(theme::shade(20), much));
        self.text.draw_fit(c, shown, SMALL, (area.x + 9.0, area.centre().1), area.w - 28.0, theme::ink());
        self.text.draw(c, "\u{E70D}", Style::icon(8.0), (area.right() - 12.0, area.centre().1), Align::Centre, theme::muted());
    }

    pub fn switch(&mut self, c: &mut Canvas, (x, y): (f32, f32), on: bool, hot: Hot, area: Rect) {
        self.add(area, hot);
        let track = Rect::new(x, y - 8.0, 28.0, 16.0);
        c.fill(track, 8.0, if on { theme::accent() } else { theme::shade(40) });
        let at = if on { track.right() - 8.0 } else { track.x + 8.0 };
        c.fill(Rect::around(at, y, 12.0, 12.0), 6.0, theme::WHITE);
    }

    /// Several signs or words of which one is chosen.
    pub fn row(&mut self, c: &mut Canvas, area: Rect, all: &[&str], chosen: usize, icons: bool, hot: impl Fn(u8) -> Hot) {
        c.fill(area, 7.0, theme::shade(9));
        let wide = area.w / all.len() as f32;
        for (i, one) in all.iter().enumerate() {
            let own = Rect::new(area.x + wide * i as f32, area.y, wide, area.h);
            let much = self.add(own, hot(i as u8));
            if i == chosen {
                let up = own.inset(2.0);
                c.shadow(up, 5.0, 3.0, kit::rgba(0x000000, 30));
                c.fill(up, 5.0, theme::raised());
            } else if much > 0.0 {
                c.fill(own.inset(2.0), 5.0, theme::hover().fade(much));
            }
            let (style, ink) = (if icons { Style::icon(12.0) } else { SMALL }, if i == chosen { theme::accent() } else { theme::ink() });
            self.text.draw(c, one, style, own.centre(), Align::Centre, ink);
        }
    }

    /// A white sheet on the grey of the window.
    pub fn card(&self, c: &mut Canvas, area: Rect) {
        c.shadow(area, 14.0, 10.0, kit::rgba(0x000000, if theme::is_dark() { 0 } else { 16 }));
        c.fill(area, 14.0, theme::card());
        if theme::is_dark() {
            c.stroke(area, 14.0, 1.0, theme::line());
        }
    }

    /// A colour, over squares where it is transparent.
    pub fn colour(&self, c: &mut Canvas, area: Rect, radius: f32, colour: u32) {
        if colour >> 24 < 255 {
            c.fill(area, radius, theme::WHITE);
            c.clipped(area, |c| {
                let step = 6.0;
                for i in 0..((area.w / step).ceil() * (area.h / step).ceil()) as i32 {
                    let across = (area.w / step).ceil() as i32;
                    let (x, y) = (i % across, i / across);
                    if (x + y) % 2 == 0 {
                        c.fill(Rect::new(area.x + x as f32 * step, area.y + y as f32 * step, step, step), 0.0, kit::rgb(0xD5D5DA));
                    }
                }
            });
        }
        c.fill(area, radius, colour_of(colour));
        c.stroke(area, radius, 1.0, theme::shade(36));
    }
}

pub fn colour_of(colour: u32) -> Color {
    kit::rgba(colour & 0xFF_FFFF, (colour >> 24) as u8)
}

/// A number as people write it.
pub fn shown(value: f32, digits: usize, unit: &str) -> String {
    let text = format!("{value:.digits$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    format!("{}{unit}", if text == "-0" { "0" } else { text })
}

/// The first number in what somebody wrote.
pub fn number_in(text: &str) -> Option<f32> {
    let text = text.trim().replace(',', ".");
    let end = text.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+')).unwrap_or(text.len());
    text[..end].parse().ok().filter(|value: &f32| value.is_finite())
}

/// Long ranges are finer at their beginning, where it matters most.
fn power(from: f32, to: f32) -> f32 {
    if from >= 0.0 && to - from > 150.0 { 2.4 } else { 1.0 }
}

pub fn part_of(value: f32, from: f32, to: f32) -> f32 {
    ((value - from) / (to - from)).clamp(0.0, 1.0).powf(1.0 / power(from, to))
}

pub fn value_at(part: f32, from: f32, to: f32, digits: usize) -> f32 {
    let value = from + (to - from) * part.clamp(0.0, 1.0).powf(power(from, to));
    let by = 10f32.powi(digits as i32);
    (value * by).round() / by
}

/// How exactly a slider of this length can sensibly be set.
pub fn digits(from: f32, to: f32) -> usize {
    match to - from {
        long if long > 20.0 => 0,
        long if long > 3.5 => 1,
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_and_written() {
        assert_eq!((shown(3.0, 2, " px"), shown(0.50, 2, ""), shown(-0.2, 0, " %")), ("3 px".into(), "0.5".into(), "0 %".into()));
        assert_eq!((number_in(" 12,5 px"), number_in("-3"), number_in("x"), number_in("")), (Some(12.5), Some(-3.0), None, None));
        for (from, to) in [(1.0, 500.0), (-100.0, 100.0), (0.5, 3.0)] {
            for value in [from, from + (to - from) * 0.25, to] {
                let digits = digits(from, to);
                assert!((value_at(part_of(value, from, to), from, to, digits) - value).abs() <= 0.5 / 10f32.powi(digits as i32) + 1e-3, "{from} {to} {value}");
            }
        }
    }
}
