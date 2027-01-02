//! Text as outlines, with any font of this PC.

pub use crate::native::letters::{lay, Block};

#[derive(Clone, PartialEq, Debug)]
pub struct Font {
    pub family: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    /// Left, middle or right of where the text was begun.
    pub side: u8,
    /// Space between letters and between lines, in parts of what the font wants.
    pub apart: f32,
    pub lines: f32,
}

impl Default for Font {
    fn default() -> Self {
        Self { family: kit::text::usual_font().into(), size: 48.0, bold: false, italic: false, under: false, strike: false, side: 0, apart: 0.0, lines: 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::area::Area;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn letters_have_ink_and_holes() {
        let font = Font { family: "Arial".into(), size: 100.0, ..Default::default() };
        let block = lay(&units("O"), &font).unwrap();
        let mask = block.path.fill(Area::of(200, 200), false).trimmed();
        let (x, y) = ((mask.area.x0 + mask.area.x1) / 2, (mask.area.y0 + mask.area.y1) / 2);
        assert_eq!((mask.at(x, y), mask.at(mask.area.x0 + 5, y)), (0, 255));
        assert!((65..80).contains(&mask.area.h()), "{:?}", mask.area);
        let bold = lay(&units("O"), &Font { bold: true, under: true, ..font }).unwrap();
        assert!(bold.path.0.len() == 3);
    }

    #[test]
    fn the_caret_finds_its_way() {
        let font = Font::default();
        let text = units("Hello\nyou");
        let block = lay(&text, &font).unwrap();
        for at in 0..=text.len() {
            let (x, y, high) = block.caret(at);
            assert!(high > 40.0);
            let there = block.at((x + 0.5, y + high / 2.0));
            assert!(there == at || at == 5 && there == 6, "{at} {there}");
        }
        assert!(block.caret(6).1 > block.caret(0).1 + 40.0);
        assert_eq!(block.marks(1, 8).len(), 2);
        let (left, middle) = (lay(&text, &font).unwrap(), lay(&text, &Font { side: 1, ..font.clone() }).unwrap());
        assert!((middle.caret(0).0 + left.w / 2.0).abs() < 1.0);
        let right = lay(&text, &Font { side: 2, ..font }).unwrap();
        assert!(right.caret(5).0.abs() < 1.0 && right.caret(text.len()).0.abs() < 1.0);
        assert!(lay(&[], &Font::default()).unwrap().caret(0).2 > 40.0);
        assert!(kit::text::families().iter().any(|own| own == kit::text::usual_font()));
    }
}
