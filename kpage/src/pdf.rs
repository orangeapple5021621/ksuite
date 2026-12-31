//! Writes pages into a PDF: each is one picture that fills it.

use std::io::{Result, Write};

pub enum Ink {
    /// The bytes of a JPEG.
    Colour(Vec<u8>),
    Grey(Vec<u8>),
    /// The packed rows of a PNG with one bit for each dot.
    Black(Vec<u8>),
}

pub struct Leaf {
    pub w: u32,
    pub h: u32,
    /// Dots for each inch.
    pub dots: f32,
    pub ink: Ink,
}

const POINTS: f32 = 72.0;
/// The list of the contents and the list of the pages come first, then three things for every page.
const FIRST: usize = 3;
const EACH: usize = 3;

struct Writer<W: Write> {
    to: W,
    at: usize,
    starts: Vec<usize>,
}

impl<W: Write> Writer<W> {
    fn put(&mut self, bytes: &[u8]) -> Result<()> {
        self.at += bytes.len();
        self.to.write_all(bytes)
    }

    fn thing(&mut self, about: &str, stream: Option<&[u8]>) -> Result<()> {
        self.starts.push(self.at);
        self.put(format!("{} 0 obj\n{about}\n", self.starts.len()).as_bytes())?;
        if let Some(bytes) = stream {
            self.put(b"stream\n")?;
            self.put(bytes)?;
            self.put(b"\nendstream\n")?;
        }
        self.put(b"endobj\n")
    }
}

/// `leaves` are made one after the other, so that they are never all in memory.
pub fn write(to: impl Write, count: usize, leaves: impl Iterator<Item = Result<Leaf>>) -> Result<()> {
    let mut writer = Writer { to, at: 0, starts: Vec::new() };
    // Bytes above 127 tell other programs that this is no text.
    writer.put(b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n")?;
    writer.thing("<</Type/Catalog/Pages 2 0 R>>", None)?;
    let pages: Vec<String> = (0..count).map(|i| format!("{} 0 R", FIRST + i * EACH)).collect();
    writer.thing(&format!("<</Type/Pages/Count {count}/Kids[{}]>>", pages.join(" ")), None)?;
    for (i, leaf) in leaves.enumerate() {
        let leaf = leaf?;
        let own = FIRST + i * EACH;
        let (w, h) = (leaf.w as f32 * POINTS / leaf.dots, leaf.h as f32 * POINTS / leaf.dots);
        writer.thing(&format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 {w:.2} {h:.2}]/Contents {} 0 R/Resources<</XObject<</P {} 0 R>>>>>>", own + 1, own + 2), None)?;
        let draw = format!("q {w:.2} 0 0 {h:.2} 0 0 cm /P Do Q");
        writer.thing(&format!("<</Length {}>>", draw.len()), Some(draw.as_bytes()))?;
        let (space, bits, filter, bytes) = match &leaf.ink {
            Ink::Colour(bytes) => ("DeviceRGB", 8, "/DCTDecode".into(), bytes),
            Ink::Grey(bytes) => ("DeviceGray", 8, "/DCTDecode".into(), bytes),
            Ink::Black(bytes) => ("DeviceGray", 1, format!("/FlateDecode/DecodeParms<</Predictor 15/Colors 1/BitsPerComponent 1/Columns {}>>", leaf.w), bytes),
        };
        writer.thing(&format!("<</Type/XObject/Subtype/Image/Width {}/Height {}/ColorSpace/{space}/BitsPerComponent {bits}/Filter{filter}/Length {}>>", leaf.w, leaf.h, bytes.len()), Some(bytes))?;
    }
    let (table, all) = (writer.at, writer.starts.len() + 1);
    let mut end = format!("xref\n0 {all}\n0000000000 65535 f \n");
    writer.starts.iter().for_each(|start| end += &format!("{start:010} 00000 n \n"));
    end += &format!("trailer\n<</Size {all}/Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n");
    writer.put(end.as_bytes())?;
    writer.to.flush()
}

/// The packed rows of a PNG, which a PDF can take as they are.
pub fn rows_of(png: &[u8]) -> Vec<u8> {
    let (mut rows, mut at) = (Vec::new(), 8);
    while let Some(head) = png.get(at..at + 8) {
        let long = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if &head[4..] == b"IDAT" {
            rows.extend_from_slice(png.get(at + 8..at + 8 + long).unwrap_or_default());
        }
        at += long + 12;
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_where_the_list_says() {
        let leaf = |ink| Ok(Leaf { w: 850, h: 1100, dots: 100.0, ink });
        let leaves = [leaf(Ink::Colour(vec![1; 40])), leaf(Ink::Grey(vec![2; 9])), leaf(Ink::Black(vec![3; 7]))];
        let mut file = Vec::new();
        write(&mut file, 3, leaves.into_iter()).unwrap();
        let text: String = file.iter().map(|byte| (byte & 127) as char).collect();
        let table: usize = text.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        let mut lines = text[table..].lines();
        assert_eq!((lines.next(), lines.next()), (Some("xref"), Some("0 12")));
        for (number, line) in lines.skip(1).take(11).enumerate() {
            let start: usize = line[..10].parse().unwrap();
            assert!(text[start..].starts_with(&format!("{} 0 obj\n", number + 1)), "{line}");
        }
        assert!(text.contains("/Kids[3 0 R 6 0 R 9 0 R]") && text.contains("/MediaBox[0 0 612.00 792.00]") && text.contains("/Columns 850>>"));
    }

    #[test]
    fn rows_come_out_of_a_png() {
        let part = |name: &[u8], bytes: &[u8]| [&(bytes.len() as u32).to_be_bytes(), name, bytes, &[0; 4]].concat();
        let png = [vec![0; 8], part(b"IHDR", &[9; 13]), part(b"IDAT", &[1, 2]), part(b"IDAT", &[3]), part(b"IEND", &[])].concat();
        assert_eq!(rows_of(&png), [1, 2, 3]);
        assert_eq!(rows_of(&png[..40]), [], "cut off");
    }
}
