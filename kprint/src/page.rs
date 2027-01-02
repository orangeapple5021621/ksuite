//! Where things lie on the paper.

use crate::printer::Size;
use crate::work::FEED;
use windows::Win32::Foundation::RECT;

/// A sheet as the printer sees it, in its own dots.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Paper {
    pub whole: (i32, i32),
    /// The part it can reach.
    pub reach: RECT,
    pub dots: (i32, i32),
}

impl Paper {
    /// The reach without a border of that many inches, counted from the edge of the paper.
    pub fn within(&self, border: f32) -> RECT {
        let (x, y) = ((self.dots.0 as f32 * border) as i32, (self.dots.1 as f32 * border) as i32);
        RECT { left: self.reach.left.max(x), top: self.reach.top.max(y), right: self.reach.right.min(self.whole.0 - x), bottom: self.reach.bottom.min(self.whole.1 - y) }
    }
}

/// A piece of a line of the text.
pub type Row = (usize, std::ops::Range<usize>);

/// How large the letters of a text are, in points.
pub const LETTERS: i32 = 10;
/// How much of the paper stays empty around a text, in inches.
pub const BORDER: f32 = 0.75;

pub fn row_height(paper: &Paper) -> i32 {
    LETTERS * paper.dots.1 / 72 * 3 / 2
}

/// Puts the lines of a text on pages. `fits` tells how many letters there is room for in so many dots.
pub fn in_rows(lines: &[Vec<u16>], paper: &Paper, has_numbers: bool, mut fits: impl FnMut(&[u16], i32) -> usize) -> Vec<Vec<Row>> {
    let room = paper.within(BORDER);
    let most = ((room.bottom - room.top) / row_height(paper) - if has_numbers { 2 } else { 0 }).max(1) as usize;
    let mut rows: Vec<Vec<Row>> = vec![Vec::new()];
    for (at, line) in lines.iter().enumerate() {
        if line[..] == [FEED] {
            rows.push(Vec::new());
            continue;
        }
        let mut from = 0;
        loop {
            let rest = &line[from..];
            let count = broken(rest, fits(rest, room.right - room.left));
            if rows.last().is_none_or(|page| page.len() == most) {
                rows.push(Vec::new());
            }
            rows.last_mut().unwrap().push((at, from..from + count));
            from += count;
            if from >= line.len() {
                break;
            }
        }
    }
    rows
}

/// How many letters go into a row, which ends after a space where there is one.
fn broken(text: &[u16], fits: usize) -> usize {
    if fits >= text.len() {
        return text.len();
    }
    let space = text[..fits].iter().rposition(|unit| *unit == u16::from(b' '));
    space.map_or(fits, |at| at + 1).max(1)
}

/// Where a sheet of so many hundredths of a millimetre lies on the paper: in the middle, and smaller only if it is
/// larger than the paper.
pub fn laid((w, h): (i32, i32), paper: &Paper) -> RECT {
    const INCH: f32 = 2540.0;
    let (w, h) = (w as f32 / INCH * paper.dots.0 as f32, h as f32 / INCH * paper.dots.1 as f32);
    let (wide, high) = (paper.whole.0 as f32, paper.whole.1 as f32);
    let by = (wide / w).min(high / h).min(1.0);
    let (w, h) = (w * by, h * by);
    let (x, y) = ((wide - w) / 2.0, (high - h) / 2.0);
    RECT { left: x.round() as i32, top: y.round() as i32, right: (x + w).round() as i32, bottom: (y + h).round() as i32 }
}

/// Which part of a picture goes where on the paper.
pub fn placed(pixels: (i32, i32), inches: (f32, f32), size: Size, paper: &Paper) -> (RECT, RECT) {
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
