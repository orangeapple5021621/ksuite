//! Letters for the grid, from the fonts of the system.

use crate::glyphs::{Cell, Glyph, Ink, Type, BOLD, ITALIC};
use kit::glyphs::{about, draw, Face, Piece};
pub use kit::glyphs::families;

pub struct Maker {
    kind: Type,
    /// The font that is there for what was asked for.
    family: String,
    cell: Cell,
    /// How far a letter moves on in the font itself.
    advance: f32,
}

impl Maker {
    pub fn new(kind: &Type) -> (Self, Cell) {
        let is_there = kit::text::families().contains(&kind.family);
        let family = if is_there { kind.family.clone() } else { kit::text::fixed_font().into() };
        let (cell, advance) = match about(Face { family: &family, size: kind.size, weight: kind.weight, is_slanted: false }) {
            Some(own) => {
                let natural = own.up + own.down + own.gap;
                let h = (natural * kind.line).round().max(4.0);
                let baseline = (own.up + (h - own.up - own.down) / 2.0).round();
                let line = own.line.round().max(1.0);
                let cell = Cell {
                    w: (own.advance + kind.gap).round().max(2.0) as i32,
                    h: h as i32,
                    baseline,
                    under: (baseline + own.under).round().min(h - line) as i32,
                    strike: (baseline + own.strike).round() as i32,
                    line: line as i32,
                };
                (cell, own.advance)
            }
            None => (Cell::guessed(kind), kind.size * 0.6),
        };
        (Self { kind: kind.clone(), family, cell, advance }, cell)
    }

    pub fn draw(&mut self, text: &str, style: u8, cells: i32) -> Option<Glyph> {
        let weight = if style & BOLD > 0 { self.kind.bold } else { self.kind.weight };
        let mut face = Face { family: &self.family, size: self.kind.size, weight, is_slanted: style & ITALIC > 0 };
        let (room, first) = ((self.cell.w * cells) as f32, text.chars().next()?);
        if cells > 1 && text.is_ascii() {
            // The cells are whole pixels wide, the letters of the font are not.
            return self.join(draw(text, face, self.cell.w as f32 - self.advance, (0.0, self.cell.baseline)).1);
        }
        let (wide, pieces) = draw(text, face, 0.0, (0.0, self.cell.baseline));
        // Symbols of other fonts are often too wide. Those for private use are meant to be.
        if matches!(first as u32, 0xE000..=0xF8FF | 0xF0000..=0x10FFFF) {
            return self.join(pieces);
        }
        if wide > room * 1.08 {
            face.size *= room / wide;
            return self.join(draw(text, face, 0.0, (0.0, self.cell.baseline)).1);
        }
        let left = ((room - wide) / 2.0).max(0.0);
        self.join(if left < 0.1 { pieces } else { draw(text, face, 0.0, (left, self.cell.baseline)).1 })
    }

    /// Puts the pieces of a letter into one picture.
    fn join(&self, pieces: Vec<Piece>) -> Option<Glyph> {
        let (left, top) = (pieces.iter().map(|one| one.x).min()?, pieces.iter().map(|one| one.y).min()?);
        let (right, bottom) = (pieces.iter().map(|one| one.x + one.w).max()?, pieces.iter().map(|one| one.y + one.h).max()?);
        let (w, h) = (right - left, bottom - top);
        let place = |one: &Piece, i: usize| ((one.y - top) as usize + i / one.w as usize) * w as usize + (one.x - left) as usize + i % one.w as usize;
        let is_coloured = pieces.iter().any(|one| matches!(one.ink, kit::glyphs::Ink::Coloured(_)));
        let (mut grey, mut coloured) = (vec![0u8; if is_coloured { 0 } else { (w * h) as usize }], vec![0u32; if is_coloured { (w * h) as usize } else { 0 }]);
        for one in &pieces {
            match &one.ink {
                kit::glyphs::Ink::Grey(mask) if !is_coloured => mask.iter().enumerate().for_each(|(i, a)| {
                    let p = &mut grey[place(one, i)];
                    *p = (*p).max(self.kind.stronger(*a));
                }),
                kit::glyphs::Ink::Grey(mask) => mask.iter().enumerate().for_each(|(i, a)| {
                    let p = &mut coloured[place(one, i)];
                    *p = (*p).max(*a as u32 * 0x0101_0101);
                }),
                kit::glyphs::Ink::Coloured(px) => px.iter().enumerate().filter(|(_, new)| **new >> 24 > 0).for_each(|(i, new)| coloured[place(one, i)] = *new),
            }
        }
        Some(Glyph { x: left, y: top, w, ink: if is_coloured { Ink::Coloured(coloured) } else { Ink::Grey(grey) } })
    }
}
