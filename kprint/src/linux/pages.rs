//! What is on each page, for the window and for the printer alike.

use crate::page::{in_rows, laid, placed, row_height, Paper, Row, BORDER, LETTERS};
use crate::printer::Choices;
use crate::work::{Picture, Work};
use kit::glyphs::{self, Face, Ink};
use kit::sheets::{self, Sheet};
use std::path::{Path, PathBuf};
use super::pictures;
use windows::Win32::Foundation::RECT;

/// Something on a page, in its dots.
pub enum Mark {
    Text(Text),
    Box { x: f32, y: f32, w: f32, h: f32, ink: u32 },
    /// A part of a picture, and where it goes.
    Picture { file: PathBuf, picture: Picture, from: RECT, to: RECT },
}

pub struct Text {
    pub text: String,
    pub font: String,
    pub size: f32,
    pub weight: u16,
    pub is_slanted: bool,
    /// Starts at `x` and stands on the line `y`.
    pub x: f32,
    pub y: f32,
    pub ink: u32,
}

impl Text {
    fn plain(text: String, font: &str, size: f32, (x, y): (f32, f32), ink: u32) -> Mark {
        Mark::Text(Self { text, font: font.into(), size, weight: 400, is_slanted: false, x, y, ink })
    }

    /// The same letters in another size.
    pub fn face(&self, by: f32) -> Face<'_> {
        Face { family: &self.font, size: self.size * by, weight: self.weight, is_slanted: self.is_slanted }
    }
}

pub struct Pages {
    pub paper: Paper,
    /// The rows of each page of a text.
    rows: Vec<Vec<Row>>,
    pub count: usize,
}

fn face(family: &str, size: f32) -> Face<'_> {
    Face { family, size, weight: 400, is_slanted: false }
}

fn width(text: &str, family: &str, size: f32) -> f32 {
    glyphs::set(text, face(family, size)).iter().map(|letter| letter.w).sum()
}

/// How many letters there is room for.
fn fitting(text: &[u16], family: &str, size: f32, wide: i32) -> usize {
    // No paper is so wide that more would fit.
    const MOST: usize = 800;
    let text = String::from_utf16_lossy(&text[..text.len().min(MOST)]);
    let mut letters = glyphs::set(&text, face(family, size));
    letters.sort_by_key(|letter| letter.from);
    let (mut end, mut all) = (0, 0.0);
    for letter in &letters {
        all += letter.w;
        if all > wide as f32 {
            return text[..letter.from].encode_utf16().count();
        }
        end = end.max(letter.to);
    }
    text[..end].encode_utf16().count()
}

impl Pages {
    pub fn new(work: &Work, paper: Paper, choices: &Choices) -> Self {
        let mut rows = Vec::new();
        let count = match work {
            Work::Pictures(all) => all.len(),
            Work::Sheets(all) => all.len(),
            Work::Text { lines, font } => {
                let size = dots(&paper, LETTERS);
                rows = in_rows(lines, &paper, choices.numbers, |text, wide| fitting(text, font, size, wide));
                rows.len()
            }
        };
        Self { paper, rows, count }
    }

    /// No picture is read larger than `most`.
    pub fn marks(&self, work: &Work, page: usize, title: &str, choices: &Choices, most: u32) -> Result<Vec<Mark>, String> {
        /// How far under the top of a row its letters stand, in parts of their size.
        const DOWN: f32 = 1.1;
        const QUIET: u32 = 0x707070;
        match work {
            Work::Pictures(all) => {
                let (file, frame) = &all[page];
                let picture = pictures::open(file, *frame, most)?;
                let (from, to) = placed((picture.w, picture.h), picture.inches, choices.size, &self.paper);
                Ok(vec![Mark::Picture { file: file.clone(), picture, from, to }])
            }
            Work::Sheets(all) => on_sheet(&all[page], &self.paper, most),
            Work::Text { lines, font } => {
                let (room, row, size) = (self.paper.within(BORDER), row_height(&self.paper), dots(&self.paper, LETTERS));
                let (left, top) = (room.left as f32, room.top as f32);
                let mut marks: Vec<Mark> = self.rows[page].iter().enumerate().filter(|(_, (_, part))| !part.is_empty()).map(|(i, (line, part))| {
                    Text::plain(String::from_utf16_lossy(&lines[*line][part.clone()]), font, size, (left, top + (i as i32 * row) as f32 + size * DOWN), 0)
                }).collect();
                if choices.numbers {
                    let (font, size) = (kit::text::usual_font(), dots(&self.paper, LETTERS - 1));
                    let y = (room.bottom - row) as f32 + size * DOWN;
                    let number = format!("{} / {}", page + 1, self.count);
                    let x = room.right as f32 - width(&number, font, size);
                    marks.push(Text::plain(title.chars().take(80).collect(), font, size, (left, y), QUIET));
                    marks.push(Text::plain(number, font, size, (x, y), QUIET));
                }
                Ok(marks)
            }
        }
    }
}

/// What another program has put on a sheet, where it comes on this paper.
fn on_sheet(file: &Path, paper: &Paper, most: u32) -> Result<Vec<Mark>, String> {
    let sheet = Sheet::open(file).map_err(|error| kit::paper::why(&error))?;
    let to = laid(pictures::size_of(&sheet), paper);
    let (across, down) = ((to.right - to.left) as f32 / sheet.w, (to.bottom - to.top) as f32 / sheet.h);
    let place = |x: f32, y: f32| (to.left as f32 + x * across, to.top as f32 + y * down);
    let mark = |mark| Ok(match mark {
        sheets::Mark::Text { text, font, size, weight, is_slanted, x, y, ink } => {
            let (x, y) = place(x, y);
            Mark::Text(Text { text, font, size: size * down, weight, is_slanted, x, y, ink })
        }
        sheets::Mark::Box { x, y, w, h, ink } => {
            let (x, y) = place(x, y);
            Mark::Box { x, y, w: w * across, h: h * down, ink }
        }
        sheets::Mark::Picture { file, x, y, w, h } => {
            let picture = pictures::open(&file, 0, most)?;
            let ((left, top), (right, bottom)) = (place(x, y), place(x + w, y + h));
            let to = RECT { left: left.round() as i32, top: top.round() as i32, right: right.round().max(left.round() + 1.0) as i32, bottom: bottom.round().max(top.round() + 1.0) as i32 };
            Mark::Picture { from: RECT { left: 0, top: 0, right: picture.w, bottom: picture.h }, file, picture, to }
        }
    });
    sheet.marks.into_iter().map(mark).collect()
}

fn dots(paper: &Paper, points: i32) -> f32 {
    points as f32 * paper.dots.1 as f32 / 72.0
}

/// Draws a page on white, `w` and `h` pixels large.
pub fn draw(marks: &[Mark], paper: &Paper, (w, h): (usize, usize)) -> Vec<u32> {
    let mut px = vec![0xFF_FFFFu32; w * h];
    let (across, down) = (w as f32 / paper.whole.0 as f32, h as f32 / paper.whole.1 as f32);
    for mark in marks {
        match mark {
            Mark::Box { x, y, w: wide, h: high, ink } => {
                // Thin lines are still seen in a small picture of the page.
                let part = |from: f32, long: f32, by: f32, most: usize| {
                    let start = (from * by).round().max(0.0) as usize;
                    start.min(most)..(((from + long) * by).round().max(0.0) as usize).max(start + 1).min(most)
                };
                let columns = part(*x, *wide, across, w);
                part(*y, *high, down, h).for_each(|row| px[row * w..][columns.clone()].fill(*ink));
            }
            Mark::Text(text) => {
                let ink = text.ink;
                for piece in glyphs::draw(&text.text, text.face(down), 0.0, (text.x * across, text.y * down)).1 {
                    let mix = |px: &mut [u32], at: usize| {
                        let (colour, a) = match &piece.ink {
                            Ink::Grey(strength) => ([16, 8, 0].map(|shift| (ink >> shift & 255) * strength[at] as u32), strength[at] as u32),
                            Ink::Coloured(own) => ([16, 8, 0].map(|shift| (own[at] >> shift & 255) * 255), own[at] >> 24),
                        };
                        let (x, y) = (piece.x + (at % piece.w as usize) as i32, piece.y + (at / piece.w as usize) as i32);
                        if (0..w as i32).contains(&x) && (0..h as i32).contains(&y) {
                            let under = &mut px[y as usize * w + x as usize];
                            *under = [16, 8, 0].iter().zip(colour).fold(0, |all, (shift, own)| all << 8 | ((own + (*under >> shift & 255) * (255 - a) + 127) / 255).min(255));
                        }
                    };
                    (0..(piece.w * piece.h) as usize).for_each(|at| mix(&mut px, at));
                }
            }
            Mark::Picture { picture, from, to, .. } => {
                let (left, right) = ((to.left as f32 * across).round() as i32, (to.right as f32 * across).round() as i32);
                let (top, bottom) = ((to.top as f32 * down).round() as i32, (to.bottom as f32 * down).round() as i32);
                for y in top.max(0)..bottom.min(h as i32) {
                    let row = (from.top + (y - top) * (from.bottom - from.top) / (bottom - top)).clamp(0, picture.h - 1);
                    for x in left.max(0)..right.min(w as i32) {
                        let column = (from.left + (x - left) * (from.right - from.left) / (right - left)).clamp(0, picture.w - 1);
                        px[y as usize * w + x as usize] = picture.px[(row * picture.w + column) as usize] & 0xFF_FFFF;
                    }
                }
            }
        }
    }
    px
}
