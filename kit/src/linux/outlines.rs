//! Text as outlines, for what is drawn larger or turned.

use super::letters::{family, shop, LINE};
use cosmic_text::{Attrs, Buffer, CacheKeyFlags, Metrics, Shaping, Style, Weight, Wrap};
use swash::zeno::{Command, Vector};

pub type Point = (f32, f32);

/// How a pen moves: to a place without drawing, in a straight line, or in a curve that two other places pull at.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
}

/// Letters that are drawn as one, and the bytes of the text that they stand for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cell {
    pub from: usize,
    pub to: usize,
    pub x: f32,
    pub w: f32,
    /// In a language that is read from right to left.
    pub is_back: bool,
}

pub struct Look<'a> {
    pub family: &'a str,
    pub size: f32,
    pub is_bold: bool,
    pub is_slanted: bool,
    /// More room after every letter, in parts of their size.
    pub apart: f32,
}

/// One line of text. Its upper left corner is 0, 0.
#[derive(Default)]
pub struct Line {
    pub w: f32,
    pub h: f32,
    pub cells: Vec<Cell>,
    pub steps: Vec<Step>,
    /// Where a line under the text or through it begins, and how thick it is.
    pub under: (f32, f32),
    pub strike: (f32, f32),
}

pub fn outline(text: &str, look: &Look) -> Line {
    let size = look.size.max(1.0);
    let high = size * LINE;
    let own = family(look.family);
    let shop = &mut *shop();
    let mut buffer = Buffer::new_empty(Metrics::new(size, high));
    buffer.set_wrap(Wrap::None);
    buffer.set_size(None, None);
    let weight = if look.is_bold { Weight::BOLD } else { Weight::NORMAL };
    let slant = if look.is_slanted { Style::Italic } else { Style::Normal };
    let attrs = Attrs::new().family(own).weight(weight).style(slant).letter_spacing(look.apart);
    buffer.set_text(&text.replace(['\n', '\r'], " "), &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(&mut shop.fonts, false);
    let base = size * 1.05;
    let mut line = Line { h: high, under: (base + size * 0.1, size * 0.06), strike: (base - size * 0.3, size * 0.06), ..Line::default() };
    let Some(run) = buffer.layout_runs().next() else { return line };
    let base = run.line_y;
    if let Some(font) = run.glyphs.first().and_then(|first| shop.fonts.get_font(first.font_id, first.font_weight)) {
        let about = font.metrics();
        let part = size / about.units_per_em.max(1) as f32;
        if let Some(own) = about.underline {
            line.under = (base - own.offset * part, own.thickness * part);
        }
        if let Some(own) = about.strikeout {
            line.strike = (base - own.offset * part, own.thickness * part);
        }
    }
    for glyph in run.glyphs {
        line.w = line.w.max(glyph.x + glyph.w);
        match line.cells.last_mut() {
            // One more drawing for the same letters, such as an accent.
            Some(last) if last.from == glyph.start => last.w += glyph.w,
            _ => line.cells.push(Cell { from: glyph.start, to: glyph.end, x: glyph.x, w: glyph.w, is_back: glyph.level.is_rtl() }),
        }
        let mut key = glyph.physical((0.0, 0.0), 1.0).cache_key;
        key.flags |= CacheKeyFlags::DISABLE_HINTING;
        let (left, down) = (glyph.x + glyph.x_offset * size, base - glyph.y - glyph.y_offset * size);
        let at = |p: Vector| (left + p.x, down - p.y);
        let Some(drawn) = shop.drawn.get_outline_commands_uncached(&mut shop.fonts, key) else { continue };
        let mut last = (0.0, 0.0);
        for command in drawn.iter() {
            let step = match *command {
                Command::MoveTo(to) => Step::Move(at(to)),
                Command::LineTo(to) => Step::Line(at(to)),
                Command::CurveTo(a, b, to) => Step::Curve(at(a), at(b), at(to)),
                Command::QuadTo(pull, to) => {
                    let (pull, to) = (at(pull), at(to));
                    let toward = |from: Point| (from.0 + (pull.0 - from.0) * 2.0 / 3.0, from.1 + (pull.1 - from.1) * 2.0 / 3.0);
                    Step::Curve(toward(last), toward(to), to)
                }
                Command::Close => continue,
            };
            last = match step {
                Step::Move(to) | Step::Line(to) | Step::Curve(_, _, to) => to,
            };
            line.steps.push(step);
        }
    }
    line
}
