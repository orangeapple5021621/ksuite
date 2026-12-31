//! Puts the work on pages. The preview goes through the same steps as the printer, only smaller.

use crate::printer::{Choices, Size};
use crate::work::{Drawing, Picture, Work, FEED};
use windows::core::{Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;

/// A sheet as the printer sees it, in its own dots.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Paper {
    pub whole: (i32, i32),
    /// The part it can reach.
    pub reach: RECT,
    pub dots: (i32, i32),
}

impl Paper {
    pub fn of(dc: HDC) -> Self {
        let ask = |what| unsafe { GetDeviceCaps(Some(dc), what) };
        let (left, top) = (ask(PHYSICALOFFSETX), ask(PHYSICALOFFSETY));
        Self { whole: (ask(PHYSICALWIDTH), ask(PHYSICALHEIGHT)), reach: RECT { left, top, right: left + ask(HORZRES), bottom: top + ask(VERTRES) }, dots: (ask(LOGPIXELSX).max(1), ask(LOGPIXELSY).max(1)) }
    }

    /// The reach without a border of that many inches, counted from the edge of the paper.
    fn within(&self, border: f32) -> RECT {
        let (x, y) = ((self.dots.0 as f32 * border) as i32, (self.dots.1 as f32 * border) as i32);
        RECT { left: self.reach.left.max(x), top: self.reach.top.max(y), right: self.reach.right.min(self.whole.0 - x), bottom: self.reach.bottom.min(self.whole.1 - y) }
    }
}

/// A piece of a line of the text.
type Row = (usize, std::ops::Range<usize>);

pub struct Pages {
    pub paper: Paper,
    /// The rows of each page of a text.
    rows: Vec<Vec<Row>>,
    pub count: usize,
}

const LETTERS: i32 = 10;
const BORDER: f32 = 0.75;

struct Font(HFONT);

impl Font {
    fn new(name: &str, points: i32, paper: &Paper) -> Self {
        let high = points * paper.dots.1 / 72;
        Self(unsafe { CreateFontW(-high, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, &HSTRING::from(name)) })
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

/// How many letters fit, and how far each of them reaches.
fn measured(dc: HDC, text: &[u16], wide: i32) -> (usize, Vec<i32>) {
    let text = &text[..text.len().min(4000)];
    let (mut count, mut size, mut ends) = (0, SIZE::default(), vec![0; text.len()]);
    let _ = unsafe { GetTextExtentExPointW(dc, PCWSTR(text.as_ptr()), text.len() as i32, wide, Some(&mut count), Some(ends.as_mut_ptr()), &mut size) };
    ends.truncate(count.max(0) as usize);
    (ends.len(), ends)
}

fn row_height(paper: &Paper) -> i32 {
    LETTERS * paper.dots.1 / 72 * 3 / 2
}

impl Pages {
    pub fn new(work: &Work, printer: HDC, choices: &Choices) -> Self {
        let paper = Paper::of(printer);
        let mut rows: Vec<Vec<Row>> = Vec::new();
        let count = match work {
            Work::Pictures(all) => all.len(),
            Work::Sheets(all) => all.len(),
            Work::Text { lines, font } => {
                let room = paper.within(BORDER);
                let most = ((room.bottom - room.top) / row_height(&paper) - if choices.numbers { 2 } else { 0 }).max(1) as usize;
                let font = Font::new(font, LETTERS, &paper);
                let before = unsafe { SelectObject(printer, font.0.into()) };
                rows.push(Vec::new());
                for (at, line) in lines.iter().enumerate() {
                    if line[..] == [FEED] {
                        rows.push(Vec::new());
                        continue;
                    }
                    let mut from = 0;
                    loop {
                        let fits = fitting(printer, &line[from..], room.right - room.left);
                        if rows.last().is_none_or(|page| page.len() == most) {
                            rows.push(Vec::new());
                        }
                        rows.last_mut().unwrap().push((at, from..from + fits));
                        from += fits;
                        if from >= line.len() {
                            break;
                        }
                    }
                }
                unsafe { SelectObject(printer, before) };
                rows.len()
            }
        };
        Self { paper, rows, count }
    }

    /// Draws a page where the corner of the paper is at 0, 0. `ruler` measures as the printer does.
    pub fn draw(&self, dc: HDC, ruler: HDC, work: &Work, page: usize, title: &str, choices: &Choices, most: u32) -> Result<()> {
        match work {
            Work::Pictures(all) => {
                let (file, frame) = &all[page];
                self.draw_picture(dc, &Picture::open(file, *frame, most)?, choices.size);
            }
            Work::Sheets(all) => {
                let sheet = Drawing::open(&all[page])?;
                let to = laid(sheet.size(), &self.paper);
                unsafe { PlayEnhMetaFile(dc, sheet.0, &to) }.ok()?;
            }
            Work::Text { lines, font } => {
                let room = self.paper.within(BORDER);
                let letters = Font::new(font, LETTERS, &self.paper);
                let (row, mut y) = (row_height(&self.paper), room.top);
                for (line, part) in &self.rows[page] {
                    self.write(dc, ruler, &letters, &lines[*line][part.clone()], (room.left, y), 0);
                    y += row;
                }
                if choices.numbers {
                    let small = Font::new("Segoe UI", LETTERS - 1, &self.paper);
                    let y = room.bottom - row;
                    self.write(dc, ruler, &small, &title.encode_utf16().take(80).collect::<Vec<_>>(), (room.left, y), 0x707070);
                    let number: Vec<u16> = format!("{} / {}", page + 1, self.count).encode_utf16().collect();
                    let before = unsafe { SelectObject(ruler, small.0.into()) };
                    let wide = measured(ruler, &number, i32::MAX).1.last().copied().unwrap_or(0);
                    unsafe { SelectObject(ruler, before) };
                    self.write(dc, ruler, &small, &number, (room.right - wide, y), 0x707070);
                }
            }
        }
        Ok(())
    }

    fn write(&self, dc: HDC, ruler: HDC, font: &Font, text: &[u16], (x, y): (i32, i32), ink: u32) {
        if text.is_empty() {
            return;
        }
        unsafe {
            let was = SelectObject(ruler, font.0.into());
            let ends = measured(ruler, text, i32::MAX).1;
            SelectObject(ruler, was);
            let steps: Vec<i32> = ends.iter().scan(0, |before, end| Some(end - std::mem::replace(before, *end))).collect();
            let was = SelectObject(dc, font.0.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(ink));
            let _ = ExtTextOutW(dc, x, y, ETO_OPTIONS(0), None, PCWSTR(text.as_ptr()), steps.len() as u32, Some(steps.as_ptr()));
            SelectObject(dc, was);
        }
    }

    fn draw_picture(&self, dc: HDC, picture: &Picture, size: Size) {
        let (from, to) = placed((picture.w, picture.h), picture.inches, size, &self.paper);
        let mut about = BITMAPINFO::default();
        about.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: picture.w, biHeight: -picture.h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        unsafe {
            SetStretchBltMode(dc, HALFTONE);
            let _ = SetBrushOrgEx(dc, 0, 0, None);
            StretchDIBits(dc, to.left, to.top, to.right - to.left, to.bottom - to.top, from.left, from.top, from.right - from.left, from.bottom - from.top, Some(picture.px.as_ptr().cast()), &about, DIB_RGB_COLORS, SRCCOPY);
        }
    }
}

/// Where a sheet of so many hundredths of a millimetre lies on the paper: in the middle, and smaller only if it is
/// larger than the paper.
fn laid((w, h): (i32, i32), paper: &Paper) -> RECT {
    const INCH: f32 = 2540.0;
    let (w, h) = (w as f32 / INCH * paper.dots.0 as f32, h as f32 / INCH * paper.dots.1 as f32);
    let (wide, high) = (paper.whole.0 as f32, paper.whole.1 as f32);
    let by = (wide / w).min(high / h).min(1.0);
    let (w, h) = (w * by, h * by);
    let (x, y) = ((wide - w) / 2.0, (high - h) / 2.0);
    RECT { left: x.round() as i32, top: y.round() as i32, right: (x + w).round() as i32, bottom: (y + h).round() as i32 }
}

/// Which part of a picture goes where on the paper.
fn placed(pixels: (i32, i32), inches: (f32, f32), size: Size, paper: &Paper) -> (RECT, RECT) {
    let room = if size == Size::Fill { paper.reach } else { paper.within(0.25) };
    let (wide, high) = ((room.right - room.left) as f32, (room.bottom - room.top) as f32);
    // In dots, which need not be square.
    let (w, h) = (inches.0 * paper.dots.0 as f32, inches.1 * paper.dots.1 as f32);
    let by = match size {
        Size::Fit => (wide / w).min(high / h),
        Size::Fill => (wide / w).max(high / h),
        Size::Real => 1.0,
    };
    let (w, h) = (w * by, h * by);
    let (seen_w, seen_h) = (w.min(wide), h.min(high));
    let (cut_w, cut_h) = (pixels.0 as f32 * seen_w / w, pixels.1 as f32 * seen_h / h);
    let (x, y) = ((pixels.0 as f32 - cut_w) / 2.0, (pixels.1 as f32 - cut_h) / 2.0);
    let from = RECT { left: x.round() as i32, top: y.round() as i32, right: (x + cut_w).round() as i32, bottom: (y + cut_h).round() as i32 };
    let (x, y) = (room.left as f32 + (wide - seen_w) / 2.0, room.top as f32 + (high - seen_h) / 2.0);
    (from, RECT { left: x.round() as i32, top: y.round() as i32, right: (x + seen_w).round() as i32, bottom: (y + seen_h).round() as i32 })
}

/// How many letters go into a row, which ends after a space where there is one.
fn fitting(dc: HDC, text: &[u16], wide: i32) -> usize {
    let fits = measured(dc, text, wide).0;
    if fits >= text.len() {
        return text.len();
    }
    let space = text[..fits].iter().rposition(|unit| *unit == u16::from(b' '));
    space.map_or(fits, |at| at + 1).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: Paper = Paper { whole: (2480, 3508), reach: RECT { left: 50, top: 50, right: 2430, bottom: 3458 }, dots: (300, 300) };

    #[test]
    fn sheets_keep_their_size_if_they_fit() {
        assert_eq!(laid((21000, 29700), &A4), RECT { left: 0, top: 0, right: 2480, bottom: 3508 });
        let small = laid((10500, 14850), &A4);
        assert_eq!((small.right - small.left, small.left), (1240, 620), "half as wide, in the middle");
        let large = laid((42000, 59400), &A4);
        assert!(large.left == 0 && large.right == 2480 && large.bottom <= 3508);
    }

    #[test]
    fn pictures_go_where_they_should() {
        let (from, to) = placed((1000, 500), (10.0, 5.0), Size::Fit, &A4);
        assert_eq!((from.right, from.bottom, to.left, to.right), (1000, 500, 75, 2405));
        assert!(((to.bottom - to.top) * 2 - (to.right - to.left)).abs() <= 1);
        let (from, to) = placed((1000, 500), (10.0, 5.0), Size::Fill, &A4);
        assert_eq!((to, from.top, from.bottom), (A4.reach, 0, 500));
        assert!(from.left > 300 && from.right < 700);
        let (from, to) = placed((960, 480), (10.0, 5.0), Size::Real, &A4);
        assert_eq!((to.bottom - to.top, from.bottom - from.top), (1500, 480));
        assert!(to.right - to.left == 2330 && from.right - from.left < 960, "wider than the paper, so its sides are cut");
    }
}
