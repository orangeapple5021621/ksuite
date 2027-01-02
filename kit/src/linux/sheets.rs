//! Whole sheets that one program has laid out and another puts on paper. All lengths are in twentieths of a point.

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

pub const ENDING: &str = "sheet";

#[derive(Clone, PartialEq, Debug)]
pub enum Mark {
    /// Starts at `x` and stands on the line `y`.
    Text { text: String, font: String, size: f32, weight: u16, is_slanted: bool, x: f32, y: f32, ink: u32 },
    Box { x: f32, y: f32, w: f32, h: f32, ink: u32 },
    /// A file beside that of the sheet.
    Picture { file: PathBuf, x: f32, y: f32, w: f32, h: f32 },
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Sheet {
    pub w: f32,
    pub h: f32,
    pub marks: Vec<Mark>,
}

/// A row for each mark, and tabs between what is said of it. The text comes last, and may have any sign but a new row.
impl Sheet {
    pub fn save(&self, file: &Path) -> Result<()> {
        let mut out = format!("{}\t{}\n", self.w, self.h);
        for mark in &self.marks {
            out += &match mark {
                Mark::Text { text, font, size, weight, is_slanted, x, y, ink } => {
                    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                    format!("text\t{x}\t{y}\t{size}\t{weight}\t{}\t{ink}\t{font}\t{text}\n", *is_slanted as u8)
                }
                Mark::Box { x, y, w, h, ink } => format!("box\t{x}\t{y}\t{w}\t{h}\t{ink}\n"),
                Mark::Picture { file, x, y, w, h } => format!("picture\t{x}\t{y}\t{w}\t{h}\t{}\n", file.file_name().unwrap_or_default().to_string_lossy()),
            };
        }
        std::fs::write(file, out)
    }

    pub fn open(file: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(file)?;
        let read = || {
            let mut rows = text.lines();
            let (w, h) = rows.next()?.split_once('\t')?;
            let marks = rows.map(|row| mark(row, file)).collect::<Option<_>>()?;
            Some(Self { w: w.parse().ok()?, h: h.parse().ok()?, marks })
        };
        read().ok_or_else(|| Error::new(ErrorKind::InvalidData, "This is no sheet"))
    }
}

fn mark(row: &str, file: &Path) -> Option<Mark> {
    let (kind, rest) = row.split_once('\t')?;
    let mut parts = rest.splitn(8, '\t');
    let mut numbers = [0f32; 4];
    for number in &mut numbers {
        *number = parts.next()?.parse().ok()?;
    }
    let [x, y, w, h] = numbers;
    Some(match kind {
        "text" => {
            let (is_slanted, ink, font, text) = (parts.next()? == "1", parts.next()?.parse().ok()?, parts.next()?.into(), parts.next()?.into());
            Mark::Text { text, font, size: w, weight: h as u16, is_slanted, x, y, ink }
        }
        "box" => Mark::Box { x, y, w, h, ink: parts.next()?.parse().ok()? },
        "picture" => Mark::Picture { file: file.with_file_name(parts.next()?), x, y, w, h },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_comes_back_as_it_was() {
        let folder = std::env::temp_dir();
        let marks = vec![
            Mark::Text { text: "a\u{A0}\u{2013} tab: no".into(), font: "Noto Sans".into(), size: 220.5, weight: 700, is_slanted: true, x: 1440.0, y: 1600.25, ink: 0x336699 },
            Mark::Box { x: 0.0, y: 1.0, w: 2.0, h: 3.0, ink: 0 },
            Mark::Picture { file: folder.join("1.png"), x: 1.5, y: 2.5, w: 100.0, h: 50.0 },
        ];
        let (sheet, file) = (Sheet { w: 11906.0, h: 16838.0, marks }, folder.join(format!("ksuite {}.sheet", std::process::id())));
        sheet.save(&file).unwrap();
        assert_eq!(Sheet::open(&file).unwrap(), sheet);
        std::fs::write(&file, "nothing").unwrap();
        assert!(Sheet::open(&file).is_err());
        std::fs::remove_file(file).unwrap();
    }
}
