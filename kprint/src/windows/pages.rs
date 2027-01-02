//! Draws the pages with Windows' own means. The preview goes through the same steps as the printer, only smaller.

use crate::page::{in_rows, laid, placed, row_height, Paper, Row, BORDER, LETTERS};
use crate::printer::{Choices, Size};
use crate::work::{Picture, Work};
use super::work::{open, Drawing};
use windows::core::{Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;

/// The paper that a printer is set to.
fn of(dc: HDC) -> Paper {
    let ask = |what| unsafe { GetDeviceCaps(Some(dc), what) };
    let (left, top) = (ask(PHYSICALOFFSETX), ask(PHYSICALOFFSETY));
    Paper { whole: (ask(PHYSICALWIDTH), ask(PHYSICALHEIGHT)), reach: RECT { left, top, right: left + ask(HORZRES), bottom: top + ask(VERTRES) }, dots: (ask(LOGPIXELSX).max(1), ask(LOGPIXELSY).max(1)) }
}

pub struct Pages {
    pub paper: Paper,
    /// The rows of each page of a text.
    rows: Vec<Vec<Row>>,
    pub count: usize,
}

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

impl Pages {
    pub fn new(work: &Work, printer: HDC, choices: &Choices) -> Self {
        let paper = of(printer);
        let mut rows = Vec::new();
        let count = match work {
            Work::Pictures(all) => all.len(),
            Work::Sheets(all) => all.len(),
            Work::Text { lines, font } => {
                let font = Font::new(font, LETTERS, &paper);
                let before = unsafe { SelectObject(printer, font.0.into()) };
                rows = in_rows(lines, &paper, choices.numbers, |text, wide| measured(printer, text, wide).0);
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
                self.draw_picture(dc, &open(file, *frame, most)?, choices.size);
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
