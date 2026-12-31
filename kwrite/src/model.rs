//! A document as Write understands it, between Word's files, LibreOffice's and Windows' rich text.
//! Lengths are in twentieths of a point, as in rich text.

pub const INCH: i32 = 1440;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    pub sheet: Sheet,
    /// What the file has that is neither shown nor saved again.
    pub lost: Vec<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    pub w: i32,
    pub h: i32,
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
}

impl Default for Sheet {
    /// A4, with an inch around the text.
    fn default() -> Self {
        Self { w: 11906, h: 16838, left: INCH, right: INCH, top: INCH, bottom: INCH }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Line(Line),
    Table(Vec<Row>),
}

/// Text up to the next Enter.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Line {
    pub form: Form,
    pub pieces: Vec<Piece>,
    /// The font and its size in half points where nothing is written, which makes the line as high as it is.
    pub bare: Option<(String, i32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Side {
    #[default]
    Left,
    Centre,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gap {
    /// Of a line's own height, in 240ths.
    Times(i32),
    Exactly(i32),
    AtLeast(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Count {
    Digits,
    Small,
    Large,
    SmallRoman,
    LargeRoman,
}

/// What stands in front of a line of a list.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Mark {
    #[default]
    None,
    Dot,
    /// Which number it has, and what follows it, such as a full stop.
    Number(Count, i32, char),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Form {
    pub side: Side,
    pub left: i32,
    pub right: i32,
    /// How much further in the first row begins.
    pub first: i32,
    pub before: i32,
    pub after: i32,
    pub gap: Option<Gap>,
    pub mark: Mark,
    pub tabs: Vec<(Side, i32)>,
    pub new_page: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// `\t` is a tab, `\n` a new row in the same line, and `\u{C}` a new page.
    Text(String, Look),
    Picture(Picture),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Png,
    Jpeg,
    Emf,
    Wmf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub kind: Kind,
    pub bytes: Vec<u8>,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub font: String,
    /// In half points.
    pub size: i32,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub through: bool,
    /// Above the line at 1, below it at -1.
    pub raised: i8,
    pub hidden: bool,
    /// As 0xRRGGBB.
    pub ink: Option<u32>,
    pub back: Option<u32>,
    pub link: Option<String>,
}

impl Default for Look {
    fn default() -> Self {
        Self { font: "Calibri".into(), size: 22, bold: false, italic: false, under: false, through: false, raised: 0, hidden: false, ink: None, back: None, link: None }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Row {
    pub left: i32,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Cell {
    pub w: i32,
    pub lines: Vec<Line>,
    pub back: Option<u32>,
    pub has_frame: bool,
    /// It is one with the cell above.
    pub goes_on: bool,
    /// The cell below is one with it.
    pub begins: bool,
}

impl Line {
    /// Adds letters to the end, to the piece before if it looks the same.
    pub fn write(&mut self, text: &str, look: &Look) {
        if text.is_empty() {
            return;
        }
        match self.pieces.last_mut() {
            Some(Piece::Text(before, same)) if same == look => before.push_str(text),
            _ => self.pieces.push(Piece::Text(text.into(), look.clone())),
        }
    }

    #[cfg(test)]
    pub fn text(&self) -> String {
        self.pieces.iter().map(|piece| if let Piece::Text(text, _) = piece { text.as_str() } else { "" }).collect()
    }
}

impl Count {
    /// The number `at` as it stands in a list.
    pub fn write(self, at: i32) -> String {
        let at = at.max(1) as usize;
        let letters = |first: u8| {
            let letter = (first + ((at - 1) % 26) as u8) as char;
            letter.to_string().repeat((at - 1) / 26 + 1)
        };
        match self {
            Self::Digits => at.to_string(),
            Self::Small => letters(b'a'),
            Self::Large => letters(b'A'),
            Self::LargeRoman => roman(at),
            Self::SmallRoman => roman(at).to_lowercase(),
        }
    }
}

fn roman(mut left: usize) -> String {
    const SIGNS: [(usize, &str); 13] = [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    let mut number = String::new();
    for (worth, sign) in SIGNS {
        while left >= worth && number.len() < 40 {
            number.push_str(sign);
            left -= worth;
        }
    }
    number
}

/// Which kind of picture that is, by how it begins.
pub fn kind_of(bytes: &[u8]) -> Option<Kind> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some(Kind::Png),
        [0xFF, 0xD8, 0xFF, ..] => Some(Kind::Jpeg),
        [1, 0, 0, 0, ..] if bytes.get(40..44) == Some(b" EMF") => Some(Kind::Emf),
        [0xD7, 0xCD, 0xC6, 0x9A, ..] | [1, 0, 9, 0, ..] => Some(Kind::Wmf),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_in_lists() {
        assert_eq!([1, 26, 27, 53].map(|at| Count::Small.write(at)), ["a", "z", "aa", "aaa"]);
        assert_eq!([4, 1994, 9].map(|at| Count::LargeRoman.write(at)), ["IV", "MCMXCIV", "IX"]);
        assert_eq!(Count::SmallRoman.write(12), "xii");
        assert_eq!(Count::Digits.write(0), "1");
    }

    #[test]
    fn letters_that_look_the_same_stay_together() {
        let (mut line, plain) = (Line::default(), Look::default());
        let bold = Look { bold: true, ..plain.clone() };
        line.write("a", &plain);
        line.write("b", &plain);
        line.write("c", &bold);
        assert_eq!(line.pieces, [Piece::Text("ab".into(), plain), Piece::Text("c".into(), bold)]);
    }
}
