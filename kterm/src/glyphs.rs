//! Letters as small pictures that fit the cells of the grid.

use crate::boxes;
use crate::native::glyphs::Maker;
use kit::{Canvas, Color};
use std::collections::HashMap;
use std::rc::Rc;

pub use crate::native::glyphs::families;

/// What the letters look like.
#[derive(Clone, PartialEq, Debug)]
pub struct Type {
    pub family: String,
    /// The size in pixels.
    pub size: f32,
    pub weight: u16,
    pub bold: u16,
    /// How high a line is, compared with what the font asks for.
    pub line: f32,
    /// Pixels between letters.
    pub gap: f32,
    pub ligatures: bool,
    /// Every pixel has three stripes that are lit one by one.
    pub sharp: bool,
    /// Makes letters stronger, up to 1.
    pub strength: f32,
}

/// The size of a cell and where things are in it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Cell {
    pub w: i32,
    pub h: i32,
    pub baseline: f32,
    pub under: i32,
    pub strike: i32,
    pub line: i32,
}

impl Type {
    /// The coverage of a pixel, with the strength that was asked for.
    pub fn stronger(&self, a: u8) -> u8 {
        ((a as f32 / 255.0).powf(1.0 / (1.0 + self.strength * 1.2)) * 255.0 + 0.5) as u8
    }
}

impl Cell {
    /// For a font that says nothing of itself.
    pub fn guessed(kind: &Type) -> Self {
        let (w, h) = (kind.size * 0.6, kind.size * 1.25);
        Self { w: w.round().max(1.0) as i32, h: h.round() as i32, baseline: kind.size, under: h as i32 - 2, strike: h as i32 / 2, line: 1 }
    }
}

pub enum Ink {
    Grey(Vec<u8>),
    #[cfg_attr(not(windows), allow(dead_code))]
    Striped(Vec<[u8; 3]>),
    Coloured(Vec<u32>),
}

/// A picture and where it lies from the corner of its first cell.
pub struct Glyph {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub ink: Ink,
}

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const STYLES: usize = 4;
const MOST: usize = 24 << 20;

pub struct Glyphs {
    /// What was asked for.
    pub kind: Type,
    pub cell: Cell,
    maker: Maker,
    simple: Vec<Option<Rc<Glyph>>>,
    others: HashMap<(char, u8), Rc<Glyph>>,
    groups: HashMap<Box<str>, [Option<Rc<Glyph>>; STYLES]>,
    bytes: usize,
}

impl Glyphs {
    pub fn new(kind: Type) -> Self {
        let (maker, cell) = Maker::new(&kind);
        Self { kind, cell, maker, simple: vec![None; 128 * STYLES], others: HashMap::new(), groups: HashMap::new(), bytes: 0 }
    }

    /// One letter that takes `cells` of the grid.
    pub fn letter(&mut self, c: char, style: u8, cells: i32) -> Rc<Glyph> {
        let place = c as usize * STYLES + style as usize;
        let known = if c.is_ascii() { self.simple[place].as_ref() } else { self.others.get(&(c, style)) };
        if let Some(glyph) = known {
            return glyph.clone();
        }
        let glyph = Rc::new(match boxes::draw(c, self.cell.w * cells, self.cell.h) {
            Some(mask) => Glyph { x: 0, y: 0, w: self.cell.w * cells, ink: Ink::Grey(mask) },
            None => self.maker.draw(c.encode_utf8(&mut [0; 4]), style, cells).unwrap_or_else(Glyph::nothing),
        });
        self.make_room(&glyph);
        if c.is_ascii() {
            self.simple[place] = Some(glyph.clone());
        } else {
            self.others.insert((c, style), glyph.clone());
        }
        glyph
    }

    /// Several signs that the font may join, or a letter with accents.
    pub fn group(&mut self, text: &str, style: u8, cells: i32) -> Rc<Glyph> {
        if let Some(Some(glyph)) = self.groups.get(text).map(|styles| &styles[style as usize]) {
            return glyph.clone();
        }
        let glyph = Rc::new(self.maker.draw(text, style, cells).unwrap_or_else(Glyph::nothing));
        self.make_room(&glyph);
        self.groups.entry(text.into()).or_default()[style as usize] = Some(glyph.clone());
        glyph
    }

    fn make_room(&mut self, new: &Glyph) {
        let bytes = match &new.ink {
            Ink::Grey(mask) => mask.len(),
            Ink::Striped(mask) => mask.len() * 3,
            Ink::Coloured(px) => px.len() * 4,
        };
        if self.bytes > MOST {
            self.others.clear();
            self.groups.clear();
            self.bytes = 0;
        }
        self.bytes += bytes + size_of::<Glyph>();
    }
}

impl Glyph {
    fn nothing() -> Self {
        Self { x: 0, y: 0, w: 1, ink: Ink::Grey(vec![0]) }
    }

    pub fn paint(&self, c: &mut Canvas, x: i32, y: i32, color: Color) {
        let (x, y) = (x + self.x, y + self.y);
        match &self.ink {
            Ink::Grey(mask) => c.mask(mask, self.w, x, y, color),
            Ink::Striped(mask) => c.mask_striped(mask, self.w, x, y, color),
            Ink::Coloured(px) => c.pixels_over(px, self.w, x, y, color.a as f32 / 255.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font that should be here.
    fn font() -> &'static str {
        if cfg!(windows) { "Cascadia Code" } else { kit::text::fixed_font() }
    }

    fn kind(family: &str, sharp: bool) -> Type {
        Type { family: family.into(), size: 15.0, weight: 400, bold: 700, line: 1.0, gap: 0.0, ligatures: true, sharp, strength: 0.0 }
    }

    #[test]
    fn letters_have_ink_and_stay_near_their_cell() {
        for sharp in [false, true] {
            let mut glyphs = Glyphs::new(kind(font(), sharp));
            let cell = glyphs.cell;
            assert!((7..=11).contains(&cell.w) && (14..=22).contains(&cell.h), "{cell:?}");
            for (c, cells) in [('g', 1), ('M', 1), ('é', 1), ('漢', 2), ('🙂', 2), ('│', 1)] {
                let glyph = glyphs.letter(c, 0, cells);
                assert!(glyph.x >= -3 && glyph.x + glyph.w <= cell.w * cells + 3, "{c} {} {}", glyph.x, glyph.w);
                assert!(glyph.y >= -3 && matches!(&glyph.ink, Ink::Coloured(_)) == (c == '🙂'), "{c}");
            }
            assert_eq!(glyphs.letter(' ', 0, 1).w, 1);
        }
    }

    #[test]
    fn a_font_that_is_missing_gets_a_stand_in() {
        let mut glyphs = Glyphs::new(kind("No Such Font", false));
        let mut stand_in = Glyphs::new(kind(kit::text::fixed_font(), false));
        let widths = |glyphs: &mut Glyphs| ['i', 'M', 'w'].map(|c| glyphs.letter(c, 0, 1).w);
        assert_eq!(widths(&mut glyphs), widths(&mut stand_in));
        assert_eq!(glyphs.kind.family, "No Such Font");
    }

    #[test]
    fn joined_signs_differ_from_single_ones_only_with_ligatures() {
        let mut glyphs = Glyphs::new(kind(font(), false));
        let joined = glyphs.group("=>", 0, 2);
        let first = glyphs.letter('=', 0, 1);
        let (Ink::Grey(joined), Ink::Grey(first)) = (&joined.ink, &first.ink) else { panic!() };
        assert!(joined.len() > first.len());
    }

    #[test]
    fn fonts_for_terminals_are_listed_first() {
        let (all, count) = families();
        assert!(all[..count].iter().any(|name| name == kit::text::fixed_font()) && all[count..].iter().any(|name| name == kit::text::usual_font()));
    }
}
