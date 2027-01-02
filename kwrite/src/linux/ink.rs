//! Draws the text: what stands in each row, for the window and for paper alike, and the letters as pictures.

use super::lay::{face, is_order, known, mark_of, size_of, strokes, Ground, Line, Whole};
use super::text::{Paper, Para, Spot};
use crate::model::{Kind, Look, Picture};
use kit::glyphs::{self, Piece};
use kit::pictures::Flat;
use kit::{rgb, theme, Canvas, Rect};
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

const FRAME: u32 = 0x404040;
const EMPTY: u32 = 0xE6E6E6;
/// Half a point.
const THIN: f32 = 10.0;
const LINK: u32 = 0x0B57D0;
const BLACK: u32 = 0;

/// Something that stands on the paper, in twentieths of a point.
pub enum Bit<'a> {
    /// Starts at `x` and stands on the line `y`.
    Text { text: Cow<'a, str>, look: &'a Look, x: f32, y: f32, ink: u32 },
    Box { x: f32, y: f32, w: f32, h: f32, ink: u32 },
    Picture { picture: &'a Rc<Picture>, x: f32, y: f32 },
}

pub fn of_ground(ground: &Ground) -> Vec<Bit<'static>> {
    let Ground { x, y, w, h, frame, is_open } = *ground;
    let mut bits = Vec::new();
    if let Some(ink) = frame.back {
        bits.push(Bit::Box { x, y, w, h, ink });
    }
    if frame.has_frame {
        let mut line = |x: f32, y: f32, w: f32, h: f32| bits.push(Bit::Box { x, y, w, h, ink: FRAME });
        line(x - THIN / 2.0, y, THIN, h);
        line(x + w - THIN / 2.0, y, THIN, h);
        if !frame.goes_on {
            line(x - THIN / 2.0, y - THIN / 2.0, w + THIN, THIN);
        }
        if !is_open {
            line(x - THIN / 2.0, y + h - THIN / 2.0, w + THIN, THIN);
        }
    }
    bits
}

/// The ground behind marked letters of a row.
pub fn of_markers<'a>(para: &Para, line: &Line, (left, top): (f32, f32)) -> Vec<Bit<'a>> {
    let marked = line.parts.iter().filter_map(|part| Some((part, para.runs[part.run].look.back?)));
    marked.map(|(part, ink)| Bit::Box { x: left + part.x, y: top, w: part.w, h: line.high, ink }).collect()
}

/// The letters and pictures of a row, whose upper left corner is given.
pub fn of_line<'a>(para: &'a Para, line: &Line, mark: Option<f32>, (left, top): (f32, f32)) -> Vec<Bit<'a>> {
    let (mut bits, down) = (Vec::new(), top + line.base);
    if let (Some(x), Some(text)) = (mark, mark_of(&para.form)) {
        let look = para.runs.first().map_or(&*para.bare, |run| &run.look);
        bits.push(Bit::Text { text: text.into(), look, x: left + x, y: down, ink: look.ink.unwrap_or(BLACK) });
    }
    for part in &line.parts {
        let (run, x, y) = (&para.runs[part.run], left + part.x, down - part.up);
        let look = &*run.look;
        if look.hidden {
            continue;
        }
        if let Some(picture) = &run.picture {
            bits.push(Bit::Picture { picture, x, y: down - picture.h as f32 });
            continue;
        }
        let ink = look.ink.unwrap_or(if look.link.is_some() { LINK } else { BLACK });
        let text = para.text[part.from..part.to].trim_matches(is_order);
        if !text.trim().is_empty() {
            bits.push(Bit::Text { text: text.into(), look, x, y, ink });
        }
        let (under, through) = strokes(look);
        // What ends a row is not underlined, a tab is.
        let shown = part.from + para.text[part.from..part.to].trim_end_matches(|c| c != '\t' && is_order(c)).len();
        let w = part.stops.iter().rfind(|(at, _)| *at <= shown).map_or(part.w, |(_, x)| (x - part.x).abs().min(part.w));
        for (is_on, (at, thick)) in [(look.under || look.link.is_some(), under), (look.through, through)] {
            if is_on {
                bits.push(Bit::Box { x, y: y + at, w: if shown == part.to { part.w } else { w }, h: thick, ink });
            }
        }
    }
    bits
}

/// What can be drawn of a picture.
pub fn can_show(picture: &Picture) -> bool {
    matches!(picture.kind, Kind::Png | Kind::Jpeg)
}

#[derive(PartialEq, Eq, Hash)]
struct Key {
    text: String,
    font: &'static str,
    size: u32,
    bold: bool,
    italic: bool,
    /// How far into a pixel it begins, in quarters.
    part: u8,
}

/// Letters and pictures that were drawn already.
#[derive(Default)]
pub struct Ink {
    letters: HashMap<Key, Rc<Vec<Piece>>>,
    pictures: HashMap<(*const Picture, i32, i32), Option<Rc<Vec<u32>>>>,
    bytes: usize,
}

impl Ink {
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    fn make_room(&mut self, more: usize) {
        const MOST: usize = 96 << 20;
        self.bytes += more;
        if self.bytes > MOST {
            self.forget();
            self.bytes = more;
        }
    }

    fn pieces(&mut self, text: &str, look: &Look, size: f32, part: u8) -> Rc<Vec<Piece>> {
        let key = Key { text: text.into(), font: known(&look.font), size: size.to_bits(), bold: look.bold, italic: look.italic, part };
        if let Some(known) = self.letters.get(&key) {
            return known.clone();
        }
        let pieces = Rc::new(glyphs::draw(text, face(look, size), 0.0, (part as f32 / 4.0, 0.0)).1);
        self.make_room(pieces.iter().map(|piece| (piece.w * piece.h) as usize + 64).sum());
        self.letters.insert(key, pieces.clone());
        pieces
    }

    fn picture(&mut self, picture: &Rc<Picture>, w: i32, h: i32) -> Option<Rc<Vec<u32>>> {
        let key = (Rc::as_ptr(picture), w, h);
        if let Some(known) = self.pictures.get(&key) {
            return known.clone();
        }
        let drawn = can_show(picture).then(|| kit::pictures::read(&picture.bytes)).flatten().map(|flat| Rc::new(scaled(&flat, w as usize, h as usize)));
        self.make_room((w * h * 4) as usize);
        self.pictures.insert(key, drawn.clone());
        drawn
    }

    fn put(&mut self, c: &mut Canvas, bit: &Bit, (left, top): (f32, f32), by: f32) {
        match bit {
            Bit::Text { text, look, x, y, ink } => {
                let x = left + x * by;
                let part = ((x - x.floor()) * 4.0) as u8;
                let (x, y) = (x.floor() as i32, (top + y * by).round() as i32);
                for piece in self.pieces(text, look, size_of(look) * by, part).iter() {
                    match &piece.ink {
                        glyphs::Ink::Grey(strength) => c.mask(strength, piece.w, x + piece.x, y + piece.y, rgb(*ink)),
                        glyphs::Ink::Coloured(px) => c.pixels_over(px, piece.w, x + piece.x, y + piece.y, 1.0),
                    }
                }
            }
            Bit::Box { x, y, w, h, ink } => {
                let (x0, y0) = ((left + x * by).round(), (top + y * by).round());
                let (x1, y1) = ((left + (x + w) * by).round().max(x0 + 1.0), (top + (y + h) * by).round().max(y0 + 1.0));
                c.fill(Rect::new(x0, y0, x1 - x0, y1 - y0), 0.0, rgb(*ink));
            }
            Bit::Picture { picture, x, y } => {
                let (x, y) = ((left + x * by).round() as i32, (top + y * by).round() as i32);
                let (w, h) = (((picture.w as f32 * by).round() as i32).clamp(1, 20_000), ((picture.h as f32 * by).round() as i32).clamp(1, 20_000));
                match self.picture(picture, w, h) {
                    Some(px) => c.pixels_over(&px, w, x, y, 1.0),
                    None => c.fill(Rect::new(x as f32, y as f32, w as f32, h as f32), 0.0, rgb(EMPTY)),
                }
            }
        }
    }

    /// Draws everything that is seen in `area`, which like `corner`, the upper left end of the text, is in real pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, c: &mut Canvas, paper: &Paper, whole: &Whole, area: [i32; 4], corner: (f32, f32), by: f32, has_caret: bool) {
        let [x, y, w, h] = area.map(|long| long as f32);
        let (from, to) = ((y - corner.1) / by, (y + h - corner.1) / by);
        let (first, last) = paper.chosen();
        c.exactly(|c| c.clipped(Rect::new(x, y, w, h), |c| {
            for block in whole.blocks.iter().filter(|block| block.y < to && block.y + block.high > from) {
                let grounds = block.grounds.iter().filter(|ground| ground.frame.back.is_some()).chain(&block.grounds);
                grounds.flat_map(of_ground).for_each(|bit| self.put(c, &bit, corner, by));
                for i in block.paras.clone() {
                    let (put, para) = (&whole.puts[i], &paper.all[i]);
                    for (number, line) in put.laid.lines.iter().enumerate() {
                        let at = (put.x, put.y + line.top);
                        if at.1 > to || at.1 + line.high < from {
                            continue;
                        }
                        of_markers(para, line, at).iter().for_each(|bit| self.put(c, bit, corner, by));
                        if first != last {
                            show_chosen(c, line, i, (first, last), at, corner, by);
                        }
                        let mark = put.laid.mark.as_ref().filter(|_| number == 0).map(|(_, x)| *x);
                        of_line(para, line, mark, at).iter().for_each(|bit| self.put(c, bit, corner, by));
                    }
                }
            }
            if has_caret && first == last {
                let (x, y, high) = whole.caret(paper.caret, paper.leans_back);
                let wide = (by * 15.0).round().max(1.0);
                c.fill(Rect::new((corner.0 + x * by).round() - (wide / 2.0).floor(), (corner.1 + y * by).round(), wide, (high * by).round()), 0.0, rgb(BLACK));
            }
        }));
    }
}

fn show_chosen(c: &mut Canvas, line: &Line, para: usize, (first, last): (Spot, Spot), (left, top): (f32, f32), corner: (f32, f32), by: f32) {
    /// What stands for the end of a line that is chosen as well.
    const END: f32 = 90.0;
    let (from, to) = (first.max(Spot::new(para, line.from)), last.min(Spot::new(para, line.to)));
    if from > to || (from == to && line.to > line.from) || first > from || last < to || last == Spot::new(para, line.from) {
        return;
    }
    let goes_on = last.para > para && to.at == line.to;
    let (a, b) = (line.x_of(from.at), line.x_of(to.at));
    let (a, b) = (a.min(b), a.max(b) + if goes_on { END } else { 0.0 });
    let area = Rect::new((corner.0 + (left + a) * by).round(), (corner.1 + top * by).round(), ((b - a) * by).round(), (line.high * by).ceil());
    c.fill(area, 0.0, theme::tint(0.3));
}

/// Which of the old pixels make up each new one, and how much of it.
fn weights(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let step = from as f32 / to as f32;
    let reach = step.max(1.0);
    (0..to).map(|i| {
        let middle = (i as f32 + 0.5) * step - 0.5;
        let first = (middle - reach).ceil().max(0.0) as usize;
        let last = ((middle + reach).floor() as usize).min(from - 1);
        let mut parts: Vec<f32> = (first..=last.max(first)).map(|j| (1.0 - (j as f32 - middle).abs() / reach).max(0.0)).collect();
        let sum: f32 = parts.iter().sum();
        if sum > 0.0 { parts.iter_mut().for_each(|part| *part /= sum) } else { parts = vec![1.0] }
        (first.min(from - 1), parts)
    }).collect()
}

/// A picture in another size, with what is clear multiplied in.
fn scaled(flat: &Flat, w: usize, h: usize) -> Vec<u32> {
    let parts = |px: u32| {
        let a = (px >> 24) as f32 / 255.0;
        [(px >> 16 & 255) as f32 * a, (px >> 8 & 255) as f32 * a, (px & 255) as f32 * a, a * 255.0]
    };
    let add = |to: &mut [f32; 4], from: [f32; 4], part: f32| to.iter_mut().zip(from).for_each(|(to, from)| *to += from * part);
    let (across, down) = (weights(flat.w, w), weights(flat.h, h));
    let mut narrow = vec![[0f32; 4]; w * flat.h];
    for (row, line) in narrow.chunks_exact_mut(w).zip(flat.px.chunks_exact(flat.w)) {
        for (to, (first, own)) in row.iter_mut().zip(&across) {
            own.iter().zip(&line[*first..]).for_each(|(part, px)| add(to, parts(*px), *part));
        }
    }
    let mut out = Vec::with_capacity(w * h);
    for (first, own) in &down {
        for x in 0..w {
            let mut sum = [0f32; 4];
            own.iter().enumerate().for_each(|(i, part)| add(&mut sum, narrow[(first + i) * w + x], *part));
            let [r, g, b, a] = sum.map(|part| (part + 0.5) as u32);
            out.push(a.min(255) << 24 | r.min(255) << 16 | g.min(255) << 8 | b.min(255));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::lay;
    use crate::native::text::tests::paper;

    #[test]
    fn letters_land_on_the_paper() {
        let (paper, mut ink) = (paper("Hello"), Ink::default());
        let whole = lay::whole(&paper, 9000.0);
        let mut canvas = Canvas::exact(300, 60);
        canvas.clear(rgb(0xFFFFFF));
        ink.draw(&mut canvas, &paper, &whole, [0, 0, 300, 60], (10.0, 5.0), 0.1, true);
        let is_dark = |x: usize, y: usize| canvas.pixels()[y * 300 + x] & 0xFF < 0x80;
        let dark: Vec<(usize, usize)> = (0..60).flat_map(|y| (0..300).map(move |x| (x, y))).filter(|(x, y)| is_dark(*x, *y)).collect();
        assert!(dark.len() > 100 && dark.iter().all(|(x, _)| (8..90).contains(x)), "{}", dark.len());
        assert!(ink.letters.len() == 1);
    }

    #[test]
    fn a_picture_keeps_its_colours_in_every_size() {
        let flat = Flat { w: 4, h: 2, px: [[0xFFFF0000u32; 2], [0xFF0000FF; 2], [0xFFFF0000; 2], [0xFF0000FF; 2]].concat(), dpi: 96.0 };
        let small = scaled(&flat, 2, 1);
        assert!(small[0] >> 16 & 255 > 200 && small[1] & 255 > 200 && small.iter().all(|px| px >> 24 == 255), "{small:x?}");
        let large = scaled(&flat, 40, 20);
        assert_eq!((large[0], large[39]), (0xFFFF0000, 0xFF0000FF));
        assert!(scaled(&Flat { px: vec![0x00FFFFFF; 8], ..flat }, 3, 3).iter().all(|px| *px == 0));
    }
}
