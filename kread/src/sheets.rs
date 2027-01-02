//! Sheets as Windows' own printing files keep them (`.xps`, `.oxps`).

pub use crate::native::sheets::Sheets;
use kwrite::print;
use windows::core::Result;

/// How many dots an inch has where nothing is larger or smaller.
pub const INCH: f32 = 96.0;

impl Sheets {
    /// What is written on a page, row by row.
    pub fn text(&self, at: usize) -> String {
        in_rows(self.words(at))
    }

    /// Draws every page into a folder, for the printer.
    pub fn save(&self, folder: &std::path::Path) -> Result<()> {
        const FINE: f32 = 200.0 / INCH;
        const TWIPS: f32 = 1440.0 / INCH;
        for at in 0..self.count() {
            let (pixels, w, h) = self.draw(at, FINE)?;
            let (wide, high) = self.size(at);
            print::draw_picture(&pixels, (w, h), ((wide * TWIPS) as i32, (high * TWIPS) as i32), folder, at)?;
        }
        Ok(())
    }
}

/// Programs write in single words and in any order: what stands in one row belongs together.
fn in_rows(mut words: Vec<(f32, f32, String)>) -> String {
    words.sort_by(|a, b| (a.1 / 3.0).round().total_cmp(&(b.1 / 3.0).round()).then(a.0.total_cmp(&b.0)));
    let mut text = String::new();
    let mut row = None;
    for (_, y, word) in &words {
        let own = (y / 3.0).round();
        if row.is_some_and(|row| row != own) {
            text.push('\n');
        } else if row.is_some() && !text.ends_with(' ') && !word.starts_with(' ') {
            text.push(' ');
        }
        text.push_str(word);
        row = Some(own);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws a file into a folder and prints its text: `XPS` and `XPS_OUT`.
    #[test]
    #[ignore]
    fn draw_one() {
        crate::native::begin();
        let sheets = Sheets::open(std::fs::read(std::env::var("XPS").unwrap()).unwrap()).unwrap();
        println!("{} pages, {:?}", sheets.count(), sheets.size(0));
        println!("{}", sheets.text(0));
        let begun = std::time::Instant::now();
        sheets.save(std::path::Path::new(&std::env::var("XPS_OUT").unwrap())).unwrap();
        println!("{:?}", begun.elapsed());
    }

    #[test]
    fn broken_files_are_refused() {
        crate::native::begin();
        assert!(Sheets::open(b"PK\x03\x04".to_vec()).is_none());
    }

    #[test]
    fn words_come_in_rows() {
        let words = [(50.0, 100.4, "world"), (10.0, 200.0, "below"), (10.0, 100.0, "hello")].map(|(x, y, word)| (x, y, word.to_string()));
        assert_eq!(in_rows(words.into()), "hello world\nbelow");
    }
}
