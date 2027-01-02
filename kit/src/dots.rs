//! Fonts from before letters had outlines: `.fon` files, whose letters are dots or strokes in a few sizes.

use std::path::Path;

/// One size of such a font.
#[derive(Clone, Debug)]
pub struct Dots {
    pub name: String,
    pub points: u16,
    pub rights: String,
    pub is_bold: bool,
    pub is_slanted: bool,
    /// How many dots a line is high.
    pub h: usize,
    pub first: u8,
    pub last: u8,
    glyphs: Vec<Glyph>,
}

#[derive(Clone, Debug, Default)]
struct Glyph {
    w: usize,
    /// How far the letter may reach out of its place on both sides, as written ones do.
    reach: usize,
    /// Row by row with what reaches out, and whether the letter is there.
    mask: Vec<bool>,
}

fn short(bytes: &[u8], at: usize) -> Option<usize> {
    bytes.get(at..at + 2).map(|two| u16::from_le_bytes([two[0], two[1]]) as usize)
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    bytes.get(at..at + 4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]]) as usize)
}

/// Text up to where it ends with a zero.
fn words(bytes: &[u8], at: usize) -> String {
    bytes.get(at..).unwrap_or_default().iter().take_while(|byte| **byte != 0).take(200).map(|byte| *byte as char).collect()
}

/// Reads a file. There is nothing in it if it is none of these.
pub fn read(file: &Path) -> Vec<Dots> {
    const LARGEST: u64 = 64 << 20;
    let fits = std::fs::metadata(file).is_ok_and(|about| about.len() < LARGEST);
    std::fs::read(file).ok().filter(|_| fits).map(|bytes| parse(&bytes)).unwrap_or_default()
}

pub fn parse(bytes: &[u8]) -> Vec<Dots> {
    // One that is not in a library is a font by itself.
    if matches!(short(bytes, 0), Some(0x100 | 0x200 | 0x300)) {
        return font(bytes).into_iter().collect();
    }
    let head = long(bytes, 0x3C).unwrap_or(0);
    let parts = match bytes.get(head..head.saturating_add(2)) {
        Some(b"NE") => old_parts(bytes, head),
        Some(b"PE") => new_parts(bytes, head),
        _ => None,
    };
    parts.unwrap_or_default().into_iter().filter_map(font).collect()
}

const FONT: usize = 8;

/// The fonts in a library for Windows 3.
fn old_parts(bytes: &[u8], head: usize) -> Option<Vec<&[u8]>> {
    let list = head + short(bytes, head + 0x24)?;
    let shift = short(bytes, list)?.min(16);
    let mut fonts = Vec::new();
    let mut at = list + 2;
    while let Some(kind) = short(bytes, at).filter(|kind| *kind != 0) {
        let count = short(bytes, at + 2)?;
        for part in (0..count).map(|part| at + 8 + part * 12).filter(|_| kind == 0x8000 | FONT) {
            let (from, size) = (short(bytes, part)? << shift, short(bytes, part + 2)? << shift);
            fonts.extend(bytes.get(from..(from + size).min(bytes.len())));
        }
        at += 8 + count * 12;
    }
    Some(fonts)
}

/// The fonts in a library of today, whose resources are a tree: kinds, names, languages.
fn new_parts(bytes: &[u8], head: usize) -> Option<Vec<&[u8]>> {
    let optional = head + 24;
    let folders = optional + if short(bytes, optional)? == 0x20B { 112 } else { 96 };
    let root = long(bytes, folders + 16)?;
    let sections = optional + short(bytes, head + 20)?;
    let count = short(bytes, head + 6)?;
    let place = |far: usize| {
        (0..count).map(|at| sections + at * 40).find_map(|at| {
            let (from, size, own) = (long(bytes, at + 12)?, long(bytes, at + 16)?, long(bytes, at + 20)?);
            (from..from + size).contains(&far).then_some(far - from + own)
        })
    };
    let root = place(root)?;
    let children = |at: usize| {
        let count = short(bytes, at + 12).unwrap_or(0) + short(bytes, at + 14).unwrap_or(0);
        (0..count).filter_map(move |child| Some((long(bytes, at + 16 + child * 8)?, root + (long(bytes, at + 20 + child * 8)? & 0x7FFF_FFFF))))
    };
    let fonts = children(root).filter(|(kind, _)| *kind == FONT).flat_map(|(_, names)| children(names)).filter_map(|(_, languages)| children(languages).next());
    let part = |(_, about): (usize, usize)| {
        let from = place(long(bytes, about)?)?;
        bytes.get(from..from.checked_add(long(bytes, about + 4)?)?)
    };
    Some(fonts.filter_map(part).collect())
}

fn font(bytes: &[u8]) -> Option<Dots> {
    const TALLEST: usize = 512;
    let version = short(bytes, 0)?;
    let is_strokes = short(bytes, 66)? & 1 == 1;
    let (h, fixed) = (short(bytes, 88)?, short(bytes, 86)?);
    let (first, last) = (*bytes.get(95)?, *bytes.get(96)?);
    if h == 0 || h > TALLEST || last < first {
        return None;
    }
    let letters = long(bytes, 113)?;
    // The first version had one byte less in front.
    let list = if version < 0x200 { 117 } else { 118 };
    let glyph = |at: usize| match (is_strokes, version) {
        // One letter ends where the next begins.
        (true, _) if fixed != 0 => strokes(bytes.get(letters + short(bytes, list + at * 2)?..letters + short(bytes, list + 2 + at * 2)?)?, fixed, h),
        (true, _) => strokes(bytes.get(letters + short(bytes, list + at * 4)?..letters + short(bytes, list + 4 + at * 4)?)?, short(bytes, list + 2 + at * 4)?, h),
        (_, 0x300) => dots(bytes, long(bytes, 150 + at * 6)?, short(bytes, 148 + at * 6)?, h),
        _ => dots(bytes, short(bytes, list + 2 + at * 4)?, short(bytes, list + at * 4)?, h),
    };
    let glyphs = (0..=(last - first) as usize).map(|at| glyph(at).unwrap_or_default()).collect();
    Some(Dots { name: words(bytes, long(bytes, 105)?), points: short(bytes, 68)? as u16, rights: words(bytes.get(..66)?, 6).trim().into(), is_bold: short(bytes, 83)? >= 600, is_slanted: *bytes.get(80)? != 0, h, first, last, glyphs })
}

/// Eight columns lie in one byte, and the rows below it follow at once.
fn dots(bytes: &[u8], at: usize, w: usize, h: usize) -> Option<Glyph> {
    let own = bytes.get(at..at.checked_add(w.div_ceil(8) * h)?)?;
    let mask = (0..w * h).map(|dot| own[dot % w / 8 * h + dot / w] >> (7 - dot % w % 8) & 1 == 1).collect();
    Some(Glyph { w, reach: 0, mask })
}

/// The pen goes from one place to the next, and is lifted where a byte says so.
fn strokes(told: &[u8], w: usize, h: usize) -> Option<Glyph> {
    const UP: u8 = 0x80;
    let (w, reach) = (w.min(512), h / 2);
    let wide = w + reach * 2;
    let mut mask = vec![false; wide * h];
    let mut told = told.iter();
    let (mut x, mut y, mut is_up) = (0i32, 0i32, false);
    while let Some(first) = told.next() {
        if *first == UP {
            is_up = true;
            continue;
        }
        let Some(second) = told.next() else { break };
        let (across, down) = (*first as i8 as i32, *second as i8 as i32);
        let steps = across.abs().max(down.abs()).max(1);
        for step in 0..=if is_up { -1 } else { steps } {
            let (x, y) = (x + across * step / steps + reach as i32, y + down * step / steps);
            if (0..wide as i32).contains(&x) && (0..h as i32).contains(&y) {
                mask[y as usize * wide + x as usize] = true;
            }
        }
        (x, y, is_up) = (x + across, y + down, false);
    }
    Some(Glyph { w, reach, mask })
}

impl Dots {
    pub fn width(&self, text: &[u8]) -> usize {
        text.iter().filter_map(|letter| self.glyph(*letter)).map(|glyph| glyph.w).sum()
    }

    fn glyph(&self, letter: u8) -> Option<&Glyph> {
        self.glyphs.get(letter.checked_sub(self.first)? as usize)
    }

    /// Letters in a row, `h` rows high: 255 where they are. Each dot is as large as `zoom`.
    pub fn row(&self, text: &[u8], zoom: usize) -> (Vec<u8>, usize) {
        let whole = self.width(text);
        let mut mask = vec![0; whole * zoom * self.h * zoom];
        let mut x = 0;
        for glyph in text.iter().filter_map(|letter| self.glyph(*letter)) {
            let wide = glyph.w + glyph.reach * 2;
            for (dot, _) in glyph.mask.iter().enumerate().filter(|(_, is_on)| **is_on) {
                let Some(left) = (x + dot % wide).checked_sub(glyph.reach).filter(|left| *left < whole) else { continue };
                let (left, top) = (left * zoom, dot / wide * zoom);
                (top..top + zoom).for_each(|y| mask[y * whole * zoom + left..][..zoom].fill(255));
            }
            x += glyph.w;
        }
        (mask, whole * zoom)
    }
}

/// The name that Windows lists such a file with: `Courier 10,12,15`
pub fn title(fonts: &[Dots]) -> Option<String> {
    let mut points: Vec<String> = fonts.iter().map(|font| font.points.to_string()).collect();
    points.dedup();
    Some(format!("{} {}", fonts.first()?.name, points.join(",")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font with the letters A and B, two dots high.
    fn sample() -> Vec<u8> {
        let mut font = vec![0; 118];
        (font[1], font[68], font[88], font[95], font[96]) = (2, 8, 2, 65, 66);
        font[105] = 134;
        font.extend([3, 0, 130, 0, 9, 0, 132, 0, 0, 0, 0, 0]);
        font.extend([0b1010_0000, 0b0100_0000, 0b1000_0000, 0, 0, 0b1000_0000]);
        font[105] = font.len() as u8;
        font.extend(b"Tiny\0");
        font
    }

    #[test]
    fn dots_become_letters() {
        let [font] = &parse(&sample())[..] else { panic!() };
        assert_eq!((font.name.as_str(), font.points, font.width(b"AB?")), ("Tiny", 8, 12));
        assert_eq!(font.row(b"A", 1), (vec![255, 0, 255, 0, 255, 0], 3));
        assert_eq!(font.row(b"B", 1).0, [255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255]);
        assert_eq!(font.row(b"A", 2).0[..6], [255, 255, 0, 0, 255, 255]);
        assert_eq!(title(&[font.clone()]).as_deref(), Some("Tiny 8"));
    }

    #[test]
    #[cfg(windows)]
    fn every_small_font_of_windows_is_read() {
        let fonts = std::path::PathBuf::from(std::env::var_os("windir").unwrap()).join("Fonts");
        let files = std::fs::read_dir(fonts).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("fon")));
        for file in files {
            let fonts = read(&file);
            assert!(!fonts.is_empty() && fonts.iter().all(|font| !font.name.is_empty() && font.width(b"Az") > 0 && font.row(b"Az", 1).0.contains(&255)), "{}", file.display());
        }
    }

    #[test]
    fn damaged_files_bring_nothing_down() {
        let whole = sample();
        for at in 0..whole.len() {
            let mut other = whole.clone();
            other[at] ^= 0xFF;
            parse(&other).iter().for_each(|font| _ = font.row(b"AB", 1));
            parse(&whole[..at]).iter().for_each(|font| _ = font.row(b"AB", 1));
        }
    }
}
