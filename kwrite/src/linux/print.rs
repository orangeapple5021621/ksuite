//! Writes the pages down for what prints.

use super::ink::{can_show, of_ground, of_line, of_markers, Bit};
use super::lay::{self, known, size_of, Whole};
use super::page::Page;
use super::text::Paper;
use crate::model::{Kind, Picture, Sheet};
use kit::sheets::{self, Mark, ENDING};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use windows::core::Result;

const USUAL: f32 = 96.0;

/// Every page with all that stands on it. Pictures are written into the folder.
pub fn sheets(paper: &Paper, whole: &Whole, sheet: &Sheet, folder: &Path) -> io::Result<Vec<sheets::Sheet>> {
    let mut known_pictures: HashMap<*const Picture, PathBuf> = HashMap::new();
    let left = sheet.left as f32;
    let mut all = Vec::new();
    for page in lay::pages(paper, whole, sheet) {
        let mut bits = Vec::new();
        for (number, rows, top) in &page.blocks {
            let block = &whole.blocks[*number];
            let shift = sheet.top as f32 + top - block.y;
            for mut bit in block.grounds.iter().filter(|ground| ground.frame.back.is_some()).chain(&block.grounds).flat_map(of_ground) {
                if let Bit::Box { x, y, .. } = &mut bit {
                    (*x, *y) = (*x + left, *y + shift);
                }
                bits.push(bit);
            }
            for i in block.paras.clone() {
                let (put, para) = (&whole.puts[i], &paper.all[i]);
                for (number, line) in put.laid.lines.iter().enumerate().filter(|(number, _)| rows.contains(number)) {
                    let at = (left + put.x, put.y + line.top + shift);
                    let mark = put.laid.mark.as_ref().filter(|_| number == 0).map(|(_, x)| *x);
                    bits.extend(of_markers(para, line, at));
                    bits.extend(of_line(para, line, mark, at));
                }
            }
        }
        let mut marks = Vec::with_capacity(bits.len());
        for bit in bits {
            marks.push(match bit {
                Bit::Text { text, look, x, y, ink } => Mark::Text { text: text.into(), font: known(&look.font).into(), size: size_of(look), weight: if look.bold { 700 } else { 400 }, is_slanted: look.italic, x, y, ink },
                Bit::Box { x, y, w, h, ink } => Mark::Box { x, y, w, h, ink },
                Bit::Picture { picture, .. } if !can_show(picture) => continue,
                Bit::Picture { picture, x, y } => {
                    let count = known_pictures.len();
                    let file = known_pictures.entry(std::rc::Rc::as_ptr(picture)).or_insert_with(|| folder.join(format!("{count}.{}", if picture.kind == Kind::Jpeg { "jpg" } else { "png" })));
                    if !file.exists() {
                        std::fs::write(&*file, &picture.bytes)?;
                    }
                    Mark::Picture { file: file.clone(), x, y, w: picture.w as f32, h: picture.h as f32 }
                }
            });
        }
        all.push(sheets::Sheet { w: sheet.w as f32, h: sheet.h as f32, marks });
    }
    Ok(all)
}

fn file_of(folder: &Path, at: usize) -> PathBuf {
    folder.join(format!("{at:05}.{ENDING}"))
}

/// Draws every sheet into a file of its own, and returns how many there are.
pub fn draw(page: Page, paper: &Sheet, folder: &Path) -> Result<usize> {
    let all = page.sheets(paper, folder)?;
    for (at, sheet) in all.iter().enumerate() {
        sheet.save(&file_of(folder, at))?;
    }
    Ok(all.len())
}

/// Draws one that is a picture already: its pixels, how many there are, and how large it is on paper.
pub fn draw_picture(pixels: &[u32], (w, h): (i32, i32), size: (i32, i32), folder: &Path, at: usize) -> Result<()> {
    let bytes = kit::pictures::write(kit::pictures::Kind::Png, (w as usize, h as usize), pixels, false, USUAL).ok_or("The page could not be drawn")?;
    let file = folder.join(format!("{at:05}.png"));
    std::fs::write(&file, bytes)?;
    let (w, h) = (size.0 as f32, size.1 as f32);
    sheets::Sheet { w, h, marks: vec![Mark::Picture { file, x: 0.0, y: 0.0, w, h }] }.save(&file_of(folder, at))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_comes_onto_the_sheets() {
        let document = crate::rtf::tests::everything();
        let (paper, folder) = (Paper::new(&document), std::env::temp_dir().join(format!("kwrite {}", std::process::id())));
        std::fs::create_dir_all(&folder).unwrap();
        let sheet = document.sheet;
        let whole = lay::whole(&paper, (sheet.w - sheet.left - sheet.right) as f32);
        let all = sheets(&paper, &whole, &sheet, &folder).unwrap();
        let text: String = all.iter().flat_map(|sheet| &sheet.marks).filter_map(|mark| if let Mark::Text { text, .. } = mark { Some(text.as_str()) } else { None }).collect();
        for para in paper.all.iter().filter(|para| para.runs.iter().all(|run| !run.look.hidden && run.picture.is_none())) {
            for word in para.text.split_whitespace() {
                assert!(text.contains(word), "{word} is missing");
            }
        }
        let has_picture = all.iter().flat_map(|sheet| &sheet.marks).any(|mark| matches!(mark, Mark::Picture { file, .. } if file.exists()));
        assert!(has_picture && !all.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
