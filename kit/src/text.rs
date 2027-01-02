//! Text turned into cached coverage masks. `letters` knows how the system draws them.

use crate::canvas::{Canvas, Color, Rect};
use crate::fonts::{Borrowed, Face};
use crate::letters::Letters;
use crate::scale;
use std::collections::HashMap;
use std::rc::Rc;

/// Room around a mask for glyphs that lean outside their box.
pub(crate) const PAD: i32 = 3;
const CACHE_LIMIT: usize = 600;
/// Bytes of masks and cuts that are kept, for texts that are very long.
const CACHE_BYTES: usize = 24 << 20;

pub(crate) const LETTERS: &str = "Segoe UI Variable Text";
pub(crate) const HEADLINES: &str = "Segoe UI Variable Display";
pub(crate) const ICONS: &str = "Segoe Fluent Icons";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Style {
    pub(crate) family: &'static str,
    tenths: u16,
    pub(crate) weight: u16,
    /// Every line is equally high, whatever letters it has.
    pub(crate) even: bool,
    pub(crate) slanted: bool,
    /// How wide the letters are, from 1 over 5, as usual, to 9.
    pub(crate) stretch: u8,
    /// How large it really is, in percent.
    grown: u16,
    /// Only the soft edge around the letters.
    halo: bool,
}

impl Style {
    pub const fn ui(size: f32, weight: u16) -> Self {
        let family = if size >= 20.0 { HEADLINES } else { LETTERS };
        Self { weight, ..Self::family(family, size) }
    }

    pub const fn icon(size: f32) -> Self {
        Self::family(ICONS, size)
    }

    pub const fn family(family: &'static str, size: f32) -> Self {
        Self { family, tenths: (size * 10.0) as u16, weight: 400, even: false, slanted: false, stretch: 5, grown: 100, halo: false }
    }

    /// For text of many lines.
    pub const fn lines(family: &'static str, size: f32) -> Self {
        Self { even: true, ..Self::family(family, size) }
    }

    /// One face of a family.
    pub fn of(family: &'static str, face: &Face, size: f32) -> Self {
        Self { weight: face.weight, stretch: face.stretch, slanted: face.is_slanted, ..Self::family(family, size) }
    }

    pub const fn slanted(self) -> Self {
        Self { slanted: true, ..self }
    }

    fn at(self, scale: f32) -> Self {
        Self { grown: (scale * 100.0).round() as u16, ..self }
    }

    /// The size of the letters in real pixels.
    pub(crate) fn size(self) -> f32 {
        self.tenths as f32 / 10.0 * (self.grown as f32 / 100.0)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

/// In real pixels.
#[derive(Default)]
pub(crate) struct Mask {
    pub w: i32,
    pub h: i32,
    /// Room around the letters.
    pub pad: i32,
    pub advance: f32,
    pub a: Vec<u8>,
}

impl Mask {
    /// The letters blurred and made strong again: solid close to them, and gone a little farther out.
    fn halo(&self, size: f32) -> Self {
        const PASSES: i32 = 3;
        if self.a.is_empty() {
            return Self::default();
        }
        let reach = (size * 0.11 + 1.6).round() as i32;
        let more = reach * PASSES;
        let (w, h) = (self.w + more * 2, self.h + more * 2);
        let mut a = vec![0; (w * h) as usize];
        for (line, y) in self.a.chunks_exact(self.w as usize).zip(more..) {
            a[(y * w + more) as usize..][..line.len()].copy_from_slice(line);
        }
        for _ in 0..PASSES {
            blur(&mut a, (h, w), (w, 1), reach);
            blur(&mut a, (w, h), (1, w), reach);
        }
        // A thin line gets weaker by as much as it was spread.
        let stronger = (reach * 5) as u32;
        a.iter_mut().for_each(|a| *a = (*a as u32 * stronger / 2).min(255) as u8);
        Self { w, h, pad: self.pad + more, advance: self.advance, a }
    }
}

/// Gives every value the average of those up to `reach` away along lines of `long` values that are `step` apart.
fn blur(a: &mut [u8], (lines, long): (i32, i32), (next, step): (i32, i32), reach: i32) {
    let mut before = vec![0; long as usize];
    for line in 0..lines {
        let at = |i: i32| (line * next + i * step) as usize;
        before.iter_mut().zip(0..).for_each(|(kept, i)| *kept = a[at(i)] as i32);
        let value = |i: i32| before.get(i as usize).copied().unwrap_or(0);
        let mut sum: i32 = (0..reach).map(value).sum();
        for i in 0..long {
            sum += value(i + reach) - if i > reach { value(i - reach - 1) } else { 0 };
            a[at(i)] = (sum / (reach * 2 + 1)) as u8;
        }
    }
}

/// What was worked out for a text once and is needed again with the next frame.
struct Known<T> {
    texts: HashMap<Style, HashMap<Box<str>, Rc<T>>>,
    count: usize,
    bytes: usize,
}

impl<T> Known<T> {
    fn new() -> Self {
        Self { texts: HashMap::new(), count: 0, bytes: 0 }
    }

    fn get(&self, text: &str, style: Style) -> Option<Rc<T>> {
        self.texts.get(&style)?.get(text).cloned()
    }

    fn keep(&mut self, text: &str, style: Style, value: T, bytes: usize) -> Rc<T> {
        if self.count >= CACHE_LIMIT || self.bytes >= CACHE_BYTES {
            *self = Self::new();
        }
        self.count += 1;
        self.bytes += bytes;
        let value = Rc::new(value);
        self.texts.entry(style).or_default().insert(text.into(), value.clone());
        value
    }
}

pub use crate::letters::{families, fixed_font, usual_font};

/// A place where a text can be cut, in bytes, and the width up to there.
pub type Cut = (usize, f32);

pub struct Text {
    letters: Letters,
    masks: Known<Mask>,
    cuts: Known<Vec<Cut>>,
}

impl Text {
    pub fn new() -> Self {
        Self { letters: Letters::new(), masks: Known::new(), cuts: Known::new() }
    }

    /// Lets a style ask for the font of a file, by the name that is returned.
    pub fn borrow(&mut self, font: &Borrowed) -> &'static str {
        // A window shows one or a few fonts in its life, so their names may stay.
        let family = Box::leak(font.own_name().into_boxed_str());
        self.letters.borrow(family, font);
        (self.masks, self.cuts) = (Known::new(), Known::new());
        family
    }

    fn mask(&mut self, text: &str, style: Style) -> Rc<Mask> {
        if let Some(mask) = self.masks.get(text, style) {
            return mask;
        }
        let mask = if style.halo { self.mask(text, Style { halo: false, ..style }).halo(style.size()) } else { self.letters.rasterise(text, style).unwrap_or_default() };
        let bytes = mask.a.len();
        self.masks.keep(text, style, mask, bytes)
    }

    /// Everywhere `text` can be cut without breaking a character, from its start to its end.
    pub fn cuts(&mut self, text: &str, style: Style) -> Rc<Vec<Cut>> {
        let style = style.at(scale::now());
        if let Some(cuts) = self.cuts.get(text, style) {
            return cuts;
        }
        let cuts = self.letters.measure(text, style, scale::now()).unwrap_or_else(|_| vec![(0, 0.0)]);
        let bytes = cuts.len() * size_of::<Cut>();
        self.cuts.keep(text, style, cuts, bytes)
    }

    /// Where each line starts, in bytes, when `text` is broken between words to fit `width`.
    pub fn rows(&mut self, text: &str, style: Style, width: f32) -> Vec<u32> {
        let scale = scale::now();
        self.letters.broken(text, style.at(scale), width * scale).unwrap_or_else(|_| vec![0])
    }

    pub fn width(&mut self, text: &str, style: Style) -> f32 {
        let scale = scale::now();
        self.mask(text, style.at(scale)).advance / scale
    }

    /// Draws one line centred on `y` and returns its width.
    pub fn draw(&mut self, c: &mut Canvas, text: &str, style: Style, (x, y): (f32, f32), align: Align, color: Color) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let mask = self.mask(text, style.at(c.scale));
        let (x, y) = (x * c.scale, y * c.scale);
        let left = match align {
            Align::Left => x,
            Align::Centre => x - mask.advance / 2.0,
            Align::Right => x - mask.advance,
        };
        c.mask(&mask.a, mask.w, left.round() as i32 - mask.pad, (y - mask.h as f32 / 2.0).round() as i32, color);
        mask.advance / c.scale
    }

    /// Draws a soft edge for a line that `draw` puts in the same place, so that it can be read on any background.
    pub fn draw_halo(&mut self, c: &mut Canvas, text: &str, style: Style, at: (f32, f32), align: Align, color: Color) {
        self.draw(c, text, Style { halo: true, ..style }, at, align, color);
    }

    /// Draws one line grown by `zoom` around its left end, smoothly at any size.
    pub fn draw_zoomed(&mut self, c: &mut Canvas, text: &str, style: Style, (x, y): (f32, f32), zoom: f32, align: Align, color: Color) {
        if text.is_empty() {
            return;
        }
        // Twice the size gives clean edges both when shrinking and when growing.
        let mask = self.mask(text, Style { tenths: style.tenths * 2, ..style }.at(c.scale));
        let (x, y) = (x * c.scale, y * c.scale);
        let half = zoom / 2.0;
        let left = match align {
            Align::Left => x,
            Align::Centre => x - mask.advance * half / 2.0,
            Align::Right => x - mask.advance * half,
        };
        let area = Rect::new(left - PAD as f32 * half, y - mask.h as f32 * half / 2.0, mask.w as f32 * half, mask.h as f32 * half);
        c.mask_stretched(&mask.a, mask.w, area, color);
    }

    /// Like `draw`, but shortens the text with an ellipsis to fit `width`.
    pub fn draw_fit(&mut self, c: &mut Canvas, text: &str, style: Style, at: (f32, f32), width: f32, color: Color) -> f32 {
        let short = self.fit(text, style, width);
        self.draw(c, &short, style, at, Align::Left, color)
    }

    pub fn fit(&mut self, text: &str, style: Style, width: f32) -> String {
        if self.cuts(text, style).last().is_none_or(|(_, whole)| *whole <= width) {
            return text.to_string();
        }
        format!("{}…", text[..self.prefix(text, "…", style, width)].trim_end())
    }

    /// The text in lines of that width, `most` of them at the most.
    pub fn in_lines(&mut self, text: &str, style: Style, width: f32, most: usize) -> Vec<String> {
        if text.is_empty() || self.width(text, style) <= width {
            return vec![text.into()];
        }
        let starts: Vec<usize> = self.rows(text, style, width).into_iter().map(|start| start as usize).collect();
        let ends = starts.iter().skip(1).copied().chain([text.len()]);
        let mut lines: Vec<String> = starts.iter().zip(ends).map(|(from, to)| text[*from..to].trim_end().to_string()).collect();
        if lines.len() > most {
            lines.truncate(most - 1);
            lines.push(self.fit(&text[starts[most - 1]..], style, width));
        }
        lines
    }

    /// How many bytes of `text` fit into `width` when `end` follows them.
    pub fn prefix(&mut self, text: &str, end: &str, style: Style, width: f32) -> usize {
        let room = width - self.cuts(end, style).last().map_or(0.0, |(_, whole)| *whole);
        let cuts = self.cuts(text, style);
        let fitting = cuts.partition_point(|(_, so_far)| *so_far <= room);
        cuts[fitting.saturating_sub(1)].0
    }
}

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_leaves_ink_and_long_text_is_shortened() {
        let mut text = Text::new();
        let style = Style::ui(13.0, 400);
        assert!(text.mask("Hello", style).a.iter().any(|a| *a > 200));
        let short = text.fit("a very long file name that cannot fit.txt", style, 90.0);
        assert!(short.ends_with('…') && text.width(&short, style) <= 91.0);
        assert_eq!(text.fit("ok", style, 90.0), "ok");
    }

    #[test]
    fn a_halo_lies_evenly_around_its_text() {
        let mut text = Text::new();
        for style in [Style::ui(13.0, 400), Style::ui(30.0, 650)] {
            let (plain, halo) = (text.mask("Hello", style), text.mask("Hello", Style { halo: true, ..style }));
            let more = halo.pad - plain.pad;
            assert!((halo.w, halo.h) == (plain.w + more * 2, plain.h + more * 2) && halo.advance == plain.advance);
            for (i, _) in plain.a.iter().enumerate().filter(|(_, a)| **a > 200) {
                let (x, y) = (i as i32 % plain.w + more, i as i32 / plain.w + more);
                assert!(halo.a[(y * halo.w + x) as usize] > 200, "too thin at {x}, {y}");
            }
            assert!(halo.a[..halo.w as usize].iter().all(|a| *a < 40), "cut off at the top");
        }
    }

    #[test]
    fn cuts_never_split_a_character() {
        let mut text = Text::new();
        let style = Style::ui(13.0, 400);
        for line in ["", "plain", "naïve façade", "e\u{301}te\u{301}", "日本語の名前", "a 👨‍👩‍👧 b", "office fi"] {
            let cuts = text.cuts(line, style);
            assert!(cuts.iter().all(|(at, _)| line.is_char_boundary(*at)), "{line}");
            assert_eq!(cuts.last().unwrap().0, line.len(), "{line}");
            assert!((cuts.last().unwrap().1 - text.width(line, style)).abs() < 0.6, "{line}");
            for width in [0.0, 12.0, 30.0] {
                let end = text.prefix(line, "…", style, width);
                assert!(end == 0 || text.width(&line[..end], style) <= width + 0.6, "{line} at {width}");
            }
        }
    }
}
