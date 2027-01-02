//! What is to be printed: pictures, one on each page, a text, or sheets that another program has laid out.

use crate::native;
use kit::paper::text_of;
use std::io::{Error, Result};
use std::path::{Path, PathBuf};

pub enum Work {
    /// Files, and which picture of each.
    Pictures(Vec<(PathBuf, u32)>),
    Text { lines: Vec<Vec<u16>>, font: String },
    /// Drawings of whole sheets, as Write makes them.
    Sheets(Vec<PathBuf>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Pictures,
    Text,
    Sheets,
}

pub fn kind_of(files: &[PathBuf]) -> Kind {
    match files.first() {
        Some(file) if is_sheet(file) => Kind::Sheets,
        _ if files.iter().any(|file| is_picture(file)) => Kind::Pictures,
        _ => Kind::Text,
    }
}

/// A picture, with the lines from the top to the bottom, on white.
pub struct Picture {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    /// How large it is on paper, in inches.
    pub inches: (f32, f32),
}

const PICTURES: [&str; 14] = ["png", "jpg", "jpeg", "jfif", "bmp", "dib", "gif", "tif", "tiff", "webp", "heic", "avif", "ico", "jxr"];

pub fn is_picture(file: &Path) -> bool {
    file.extension().is_some_and(|kind| PICTURES.iter().any(|known| kind.eq_ignore_ascii_case(known)))
}

pub fn is_sheet(file: &Path) -> bool {
    file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case(native::SHEET))
}

impl Work {
    pub fn open(files: &[PathBuf], font: &str) -> Result<Self> {
        if kind_of(files) == Kind::Sheets {
            return Ok(Self::Sheets(files.to_vec()));
        }
        let pictures: Vec<&PathBuf> = files.iter().filter(|file| is_picture(file)).collect();
        if pictures.is_empty() {
            let mut lines = Vec::new();
            for file in files {
                if !lines.is_empty() {
                    lines.push(vec![FEED]);
                }
                lines.extend(lines_of(&units(&text_of(&std::fs::read(file)?))));
            }
            return Ok(Self::Text { lines, font: font.into() });
        }
        let mut all = Vec::new();
        for file in pictures {
            // Only these hold pages. What moves is printed as it begins.
            let is_book = file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("tif") || kind.eq_ignore_ascii_case("tiff"));
            let count = native::pictures_in(file).map_err(Error::other)?;
            all.extend((0..if is_book { count } else { 1 }).map(|page| (file.clone(), page)));
        }
        Ok(Self::Pictures(all))
    }

    /// Most pictures are wide, and most texts are not.
    pub fn is_wide(&self) -> bool {
        match self {
            Self::Text { .. } => false,
            Self::Sheets(all) => all.first().and_then(|file| native::sheet_size(file)).is_some_and(|(w, h)| w > h),
            Self::Pictures(all) => all.first().and_then(|(file, page)| native::open(file, *page, 64).ok()).is_some_and(|picture| picture.inches.0 > picture.inches.1),
        }
    }
}

/// The paper that sheets were laid out for, by Windows' number for it.
pub fn paper_of(work: &Work) -> Option<i16> {
    const KNOWN: [(i16, i32, i32); 4] = [(9, 21000, 29700), (1, 21590, 27940), (11, 14800, 21000), (5, 21590, 35560)];
    let Work::Sheets(all) = work else { return None };
    let (w, h) = native::sheet_size(all.first()?)?;
    KNOWN.iter().find(|(_, wide, high)| (w.min(h) - wide).abs() < 200 && (w.max(h) - high).abs() < 200).map(|(number, ..)| *number)
}

/// Begins a new page, wherever it stands.
pub const FEED: u16 = 12;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Without their ends, and with spaces up to the next eighth column for a tab.
fn lines_of(text: &[u16]) -> Vec<Vec<u16>> {
    let (mut lines, mut line) = (Vec::new(), Vec::new());
    let mut units = text.iter().copied().peekable();
    while let Some(unit) = units.next() {
        match unit {
            13 | 10 => {
                if unit == 13 && units.peek() == Some(&10) {
                    units.next();
                }
                lines.push(std::mem::take(&mut line));
            }
            FEED => {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                lines.push(vec![FEED]);
            }
            9 => line.resize((line.len() / 8 + 1) * 8, b' '.into()),
            _ => line.push(unit),
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        lines_of(&units(text)).iter().map(|line| String::from_utf16_lossy(line)).collect()
    }

    #[test]
    fn texts_are_cut_into_lines() {
        assert_eq!(lines("one\r\ntwo\n\nfour\r"), ["one", "two", "", "four"]);
        assert_eq!(lines("a\tb\n\t\tc"), ["a       b", "                c"]);
        assert_eq!(lines("a\x0Cb"), ["a", "\x0C", "b"]);
        assert_eq!(lines(""), [""]);
    }
}
