//! The text as it lies on the page: broken into rows, scrolled, and measured for the caret.

use crate::document::{Document, Pos};
use kit::text::Cut;
use kit::{Rect, Spring, Style, Text};
use std::collections::HashMap;
use std::rc::Rc;

/// Lines longer than this are broken after a fixed number of letters, which takes no measuring.
const HUGE: usize = 32_000;
/// Letters in a row when lines are not broken to fit the window.
const WIDE: usize = 1000;
/// With more lines than this, the scrollbar counts lines and not rows.
const MANY: usize = 20_000;

/// A row of the text and how far into it, in pixels.
#[derive(Clone, Copy, PartialEq, PartialOrd, Default, Debug)]
pub struct Place {
    pub line: usize,
    pub row: usize,
    pub y: f32,
}

/// A row that is on the screen.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub line: usize,
    pub from: usize,
    pub to: usize,
    pub y: f32,
}

pub struct Page {
    pub text: Text,
    pub style: Style,
    pub row: f32,
    pub wrap: bool,
    pub area: Rect,
    letters: f32,
    rows: HashMap<u32, Rc<[u32]>>,
    single: Rc<[u32]>,
    pub top: Place,
    /// How far the page still has to glide to `top`.
    lag: Spring,
    give: Spring,
    pub side: Spring,
    widest: f32,
    pub shown: Vec<Shown>,
    /// The version of the text that `shown` belongs to.
    of: u32,
}

impl Page {
    pub fn new(style: Style, letters: f32, wrap: bool) -> Self {
        Self {
            text: Text::new(),
            style,
            row: (letters * 1.6).round(),
            wrap,
            area: Rect::new(0.0, 0.0, 600.0, 400.0),
            letters,
            rows: HashMap::new(),
            single: Rc::new([0]),
            top: Place::default(),
            lag: Spring::default(),
            give: Spring::default(),
            side: Spring::default(),
            widest: 0.0,
            shown: Vec::new(),
            of: 0,
        }
    }

    /// Another size, font or way of breaking lines. What is at the top stays there.
    pub fn arrange(&mut self, document: &Document, area: Rect, style: Style, letters: f32, wrap: bool) {
        let same = area.w == self.area.w && style == self.style && wrap == self.wrap;
        self.area = area;
        if same {
            return;
        }
        let first = self.span(document, self.top.line, self.top.row).0;
        (self.style, self.letters, self.row, self.wrap) = (style, letters, (letters * 1.6).round(), wrap);
        self.rows.clear();
        self.widest = 0.0;
        self.side.jump(0.0);
        self.top = Place { row: self.row_of(document, Pos::new(self.top.line, first)), y: self.top.y.min(self.row - 1.0), ..self.top };
    }

    pub fn rows(&mut self, document: &Document, line: usize) -> Rc<[u32]> {
        let line = &document.lines[line];
        let text = &line.text;
        let huge = text.len() > HUGE || !self.wrap && text.len() > WIDE;
        let fits = !text.contains('\t') && text.len() as f32 * self.letters <= self.area.w;
        if !huge && (fits || !self.wrap) {
            return self.single.clone();
        }
        if let Some(rows) = self.rows.get(&line.id) {
            return rows.clone();
        }
        let rows: Rc<[u32]> = if huge {
            let many = if self.wrap { (self.area.w / self.letters).max(8.0) as usize } else { WIDE };
            text.char_indices().step_by(many).map(|(at, _)| at as u32).collect()
        } else {
            self.text.rows(text, self.style, self.area.w).into()
        };
        if self.rows.len() > 6000 {
            self.rows.clear();
        }
        self.rows.insert(line.id, rows.clone());
        rows
    }

    /// The bytes of its line that a row shows.
    pub fn span(&mut self, document: &Document, line: usize, row: usize) -> (usize, usize) {
        let rows = self.rows(document, line);
        let row = row.min(rows.len() - 1);
        (rows[row] as usize, rows.get(row + 1).map_or(document.lines[line].text.len(), |to| *to as usize))
    }

    pub fn row_of(&mut self, document: &Document, pos: Pos) -> usize {
        self.rows(document, pos.line).partition_point(|from| *from as usize <= pos.at).max(1) - 1
    }

    pub fn cuts(&mut self, document: &Document, line: usize, (from, to): (usize, usize)) -> Rc<Vec<Cut>> {
        self.text.cuts(&document.lines[line].text[from..to], self.style)
    }

    /// How far right a place in a row is.
    pub fn x(&mut self, document: &Document, line: usize, span: (usize, usize), at: usize) -> f32 {
        let cuts = self.cuts(document, line, span);
        cuts[cuts.partition_point(|(cut, _)| *cut <= at - span.0).max(1) - 1].1
    }

    /// The place in a row nearest to `x`. The end of a row that goes on below belongs to the next one.
    pub fn nearest(&mut self, document: &Document, line: usize, span: (usize, usize), x: f32) -> Pos {
        let cuts = self.cuts(document, line, span);
        let goes_on = span.1 < document.lines[line].text.len();
        let usable = &cuts[..(cuts.len() - goes_on as usize).max(1)];
        let near = usable.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()));
        Pos::new(line, span.0 + near.map_or(0, |cut| cut.0))
    }

    /// The row above or below, or none at the ends of the text.
    pub fn next_row(&mut self, document: &Document, line: usize, row: usize, down: bool) -> Option<(usize, usize)> {
        if down {
            if row + 1 < self.rows(document, line).len() {
                return Some((line, row + 1));
            }
            return (line + 1 < document.lines.len()).then_some((line + 1, 0));
        }
        if row > 0 {
            return Some((line, row - 1));
        }
        let above = line.checked_sub(1)?;
        Some((above, self.rows(document, above).len() - 1))
    }

    /// Goes `by` pixels from `at`, or as far as the text goes. Returns how far that was.
    fn walk(&mut self, document: &Document, mut at: Place, by: f32) -> (Place, f32) {
        let mut y = at.y + by;
        while y < 0.0 || y >= self.row {
            let down = y >= self.row;
            let Some((line, row)) = self.next_row(document, at.line, at.row, down) else {
                at.y = 0.0;
                return (at, by - y);
            };
            (at.line, at.row) = (line, row);
            y += if down { -self.row } else { self.row };
        }
        at.y = y;
        (at, by)
    }

    /// Pixels from `a` down to `b`, unless it is more than `limit`.
    fn between(&mut self, document: &Document, a: Place, b: Place, limit: f32) -> Option<f32> {
        let (mut line, mut row, mut far) = (a.line, a.row, -a.y);
        while (line, row) != (b.line, b.row) {
            far += self.row;
            if far > limit {
                return None;
            }
            (line, row) = self.next_row(document, line, row, true)?;
        }
        Some(far + b.y)
    }

    /// Where the page is when the last row is at its bottom.
    fn furthest(&mut self, document: &Document) -> Place {
        let line = document.lines.len() - 1;
        let row = self.rows(document, line).len() - 1;
        self.walk(document, Place { line, row, y: 0.0 }, self.row - self.area.h).0
    }

    pub fn scroll(&mut self, document: &Document, by: f32) {
        let (mut to, mut moved) = self.walk(document, self.top, by);
        let most = self.furthest(document);
        if to > most {
            moved = match self.between(document, self.top, most, by.abs() + self.row) {
                Some(way) => way,
                None => -self.between(document, most, self.top, f32::MAX).unwrap_or(0.0),
            };
            to = most;
        }
        self.top = to;
        self.lag.x += moved;
        let over = by - moved;
        if most != Place::default() && over != 0.0 {
            self.give.v -= over.clamp(-120.0, 120.0) * 8.0 * (1.0 - self.give.x.abs() / 40.0).max(0.0);
        }
    }

    /// Goes to a place that may be far away; the last bit of the way is seen.
    fn jump(&mut self, document: &Document, to: Place) {
        let most = self.furthest(document);
        let to = if to > most { most } else { to };
        let far = self.area.h * 1.5;
        let way = if to >= self.top {
            self.between(document, self.top, to, far).unwrap_or(self.area.h * 0.4)
        } else {
            -self.between(document, to, self.top, far).unwrap_or(self.area.h * 0.4)
        };
        self.top = to;
        self.lag.x = (self.lag.x + way).clamp(-far, far);
    }

    /// Scrolls just far enough to show `pos`. Far away, it comes to the middle.
    pub fn reveal(&mut self, document: &Document, pos: Pos) {
        let row = self.row_of(document, pos);
        let at = Place { line: pos.line, row, y: 0.0 };
        let below = if at >= self.top { self.between(document, self.top, at, self.area.h - self.row) } else { None };
        if below.is_none_or(|y| y < 0.0 || y > self.area.h - self.row) {
            let middle = self.area.h * 0.4;
            let near = self.row * 3.0;
            let high = if at < self.top {
                if self.between(document, at, self.top, near).is_some() { 0.0 } else { middle }
            } else if self.between(document, self.top, at, self.area.h + near).is_some() {
                self.area.h - self.row
            } else {
                middle
            };
            let to = self.walk(document, at, -high).0;
            self.jump(document, to);
        }
        let span = self.span(document, pos.line, row);
        let x = self.x(document, pos.line, span, pos.at);
        self.widest = self.widest.max(x + 40.0);
        let (left, right) = (self.side.to + 30.0, self.side.to + self.area.w - 30.0);
        self.side.to += (x - right).max(0.0) - (left - x).max(0.0);
    }

    pub fn aside(&mut self, by: f32) {
        self.side.to += by;
    }

    /// Everything glides one step further. Afterwards `shown` says where each row is.
    pub fn step(&mut self, document: &Document, dt: f32) -> bool {
        self.top.line = self.top.line.min(document.lines.len() - 1);
        self.top.row = self.top.row.min(self.rows(document, self.top.line).len() - 1);
        let most = self.furthest(document);
        if self.top > most {
            self.top = most;
        }
        let room = (self.widest - self.area.w).max(0.0);
        self.side.to = if self.wrap { 0.0 } else { self.side.to.clamp(0.0, room) };
        self.lag.to = 0.0;
        let moving = self.lag.step(dt, 0.2, 1.0) | self.give.step(dt, 0.38, 1.0) | self.side.step(dt, 0.2, 1.0);

        let (start, moved) = self.walk(document, self.top, -self.lag.x);
        let mut y = (self.area.y - start.y + self.lag.x + moved + self.give.x).round();
        let (mut line, mut row) = (start.line, start.row);
        self.shown.clear();
        self.of = document.version();
        while y < self.area.bottom() {
            let (from, to) = self.span(document, line, row);
            self.shown.push(Shown { line, from, to, y });
            y += self.row;
            match self.next_row(document, line, row, true) {
                Some(next) => (line, row) = next,
                None => break,
            }
        }
        if !self.wrap {
            for i in 0..self.shown.len() {
                let Shown { line, from, to, .. } = self.shown[i];
                let wide = self.cuts(document, line, (from, to)).last().map_or(0.0, |cut| cut.1);
                self.widest = self.widest.max(wide + 40.0);
            }
        }
        moving
    }

    /// Rows of a line, or a guess while nobody has needed to know.
    fn weight(&self, document: &Document, line: usize) -> f32 {
        let line = &document.lines[line];
        let guess = || if self.wrap { (line.text.len() as f32 * self.letters * 0.5 / self.area.w).ceil().max(1.0) } else { 1.0 };
        self.rows.get(&line.id).map_or_else(guess, |rows| rows.len() as f32)
    }

    /// How far down the page is and how much of the text it shows, both from 0 to 1.
    pub fn progress(&mut self, document: &Document) -> Option<(f32, f32)> {
        let most = self.furthest(document);
        if most == Place::default() {
            return None;
        }
        let count = document.lines.len();
        let rows = self.area.h / self.row;
        let (above, all) = if count > MANY {
            (self.top.line as f32, count as f32)
        } else {
            let above: f32 = (0..self.top.line).map(|line| self.weight(document, line)).sum();
            let rest: f32 = (self.top.line..count).map(|line| self.weight(document, line)).sum();
            (above + self.top.row as f32 + self.top.y / self.row, above + rest)
        };
        let far = if self.top >= most { 1.0 } else { (above / (all - rows).max(1.0)).min(1.0) };
        Some((far, (rows / all).min(1.0)))
    }

    pub fn go_to(&mut self, document: &Document, far: f32) {
        let count = document.lines.len();
        let rows = self.area.h / self.row;
        let to = if far >= 1.0 {
            self.furthest(document)
        } else if count > MANY {
            Place { line: (far * (count as f32 - rows)).max(0.0) as usize, ..Default::default() }
        } else {
            let all: f32 = (0..count).map(|line| self.weight(document, line)).sum();
            let mut left = far * (all - rows).max(0.0);
            let line = (0..count).find(|line| {
                let weight = self.weight(document, *line);
                left -= weight;
                left < 0.0
            });
            let line = line.unwrap_or(count - 1);
            let row = (left + self.weight(document, line)).max(0.0);
            Place { line, row: row as usize, y: row.fract() * self.row }
        };
        let row = to.row.min(self.rows(document, to.line).len() - 1);
        let most = self.furthest(document);
        self.top = Place { row, ..to };
        if self.top > most {
            self.top = most;
        }
        self.lag.jump(0.0);
    }

    /// The row at a height in the window, or the nearest one.
    pub fn row_at(&mut self, document: &Document, y: f32) -> Option<Shown> {
        if self.of != document.version() {
            self.step(document, 0.0);
        }
        let at = self.shown.partition_point(|row| row.y <= y).max(1) - 1;
        self.shown.get(at).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLE: Style = Style::lines("Segoe UI Variable Text", 15.0);

    fn page(width: f32, wrap: bool) -> Page {
        let mut page = Page::new(STYLE, 15.0, wrap);
        page.area = Rect::new(20.0, 50.0, width, 300.0);
        page
    }

    fn settle(page: &mut Page, document: &Document) {
        while page.step(document, 0.02) {}
    }

    #[test]
    fn rows_fit_and_nothing_is_lost_between_them() {
        let long = "Some words that go on for a while, with a\ttab and ünïcödé and 日本語の文章 too. ".repeat(20);
        let document = Document::new(&format!("{long}\nshort\n\n{}", "x".repeat(40_000)));
        let mut page = page(300.0, true);
        for line in 0..document.lines.len() {
            let rows = page.rows(&document, line);
            let mut end = 0;
            for row in 0..rows.len() {
                let span = page.span(&document, line, row);
                assert_eq!(span.0, end);
                end = span.1;
                let text = document.lines[line].text[span.0..span.1].trim_end();
                assert!(page.text.width(text, STYLE) <= 301.0, "{text}");
            }
            assert_eq!(end, document.lines[line].text.len());
        }
        assert!(page.rows(&document, 0).len() > 10 && page.rows(&document, 1).len() == 1);
    }

    #[test]
    fn scrolling_goes_from_one_end_to_the_other_and_back() {
        let text: String = (0..200).map(|i| format!("line {i} {}\n", "word ".repeat(i % 40))).collect();
        let document = Document::new(&text);
        let mut page = page(260.0, true);
        settle(&mut page, &document);
        assert_eq!(page.progress(&document).unwrap().0, 0.0);
        let mut turns = 0;
        while page.progress(&document).unwrap().0 < 1.0 {
            let before = page.top;
            page.scroll(&document, 97.0);
            assert!(page.top > before);
            turns += 1;
        }
        settle(&mut page, &document);
        let last = page.shown.last().unwrap();
        assert_eq!(last.line, 200);
        assert!((last.y + page.row - page.area.bottom()).abs() < 1.5, "{}", last.y);
        page.scroll(&document, 500.0);
        settle(&mut page, &document);
        for _ in 0..turns + 1 {
            page.scroll(&document, -97.0);
        }
        settle(&mut page, &document);
        assert_eq!((page.top, page.shown[0].y), (Place::default(), 50.0));
    }

    #[test]
    fn whatever_is_looked_for_comes_into_view() {
        let text: String = (0..3000).map(|i| format!("{}\n", "word ".repeat(i % 60))).collect();
        let document = Document::new(&text);
        for wrap in [true, false] {
            let mut page = page(260.0, wrap);
            settle(&mut page, &document);
            for pos in [Pos::new(2900, 3), Pos::new(2899, 90), Pos::new(3, 4), Pos::new(1500, 0), Pos::new(1510, 0), Pos::new(3000, 0), Pos::new(0, 0)] {
                page.reveal(&document, pos);
                settle(&mut page, &document);
                let row = page.shown.iter().find(|row| row.line == pos.line && (row.from..=row.to).contains(&pos.at));
                let row = row.unwrap_or_else(|| panic!("{pos:?} is not shown"));
                assert!(row.y >= 49.0 && row.y + page.row <= page.area.bottom() + 1.5, "{pos:?} at {}", row.y);
                let x = page.x(&document, pos.line, (row.from, row.to), pos.at) - page.side.x;
                assert!((-1.0..=261.0).contains(&x), "{pos:?} at {x}");
            }
        }
    }

    #[test]
    fn a_click_finds_the_letter_that_is_drawn_there() {
        let document = Document::new(&"some words to click on ".repeat(12));
        let mut page = page(260.0, true);
        settle(&mut page, &document);
        for at in [0, 5, 60, 100, document.lines[0].text.len()] {
            let row = page.row_of(&document, Pos::new(0, at));
            let shown = page.shown[row];
            let x = page.x(&document, 0, (shown.from, shown.to), at);
            let hit = page.row_at(&document, shown.y + 3.0).unwrap();
            assert_eq!(page.nearest(&document, hit.line, (hit.from, hit.to), x + 1.0), Pos::new(0, at));
        }
    }

    #[test]
    fn the_same_words_stay_on_top_in_a_narrower_window() {
        let text: String = (0..300).map(|i| format!("{i} {}\n", "word ".repeat(50))).collect();
        let document = Document::new(&text);
        let mut page = page(700.0, true);
        page.go_to(&document, 0.5);
        settle(&mut page, &document);
        let line = page.top.line;
        assert!((140..160).contains(&line), "{line}");
        page.arrange(&document, Rect { w: 300.0, ..page.area }, STYLE, 15.0, true);
        settle(&mut page, &document);
        assert_eq!(page.top.line, line);
    }
}
