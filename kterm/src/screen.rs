//! Draws what a shell has written.

use crate::glyphs::{Glyphs, BOLD, ITALIC};
use crate::look::Look;
use crate::schemes::{mix, readable};
use crate::session::Ear;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use kit::{rgb, theme, Canvas, Rect};
use std::collections::HashMap;
use std::ops::RangeInclusive;

pub type Found = RangeInclusive<Point>;

/// The longest row of signs that is given to the font as a whole.
const LONGEST: usize = 32;

/// What is marked in a terminal.
#[derive(Default)]
pub struct Marks<'a> {
    pub found: &'a [Found],
    /// The one that was jumped to.
    pub current: Option<&'a Found>,
    /// A link under the pointer.
    pub link: Option<&'a Found>,
}

/// Where the cursor is and what it covers.
#[derive(Clone, PartialEq, Debug)]
pub struct Spot {
    pub column: usize,
    pub row: usize,
    pub cells: i32,
    pub shape: CursorShape,
    text: String,
    style: u8,
    back: u32,
    pub color: u32,
}

#[derive(Clone, Copy, Default)]
struct Ink {
    text: u32,
    back: Option<u32>,
}

pub struct Screen {
    inks: Vec<Ink>,
    /// Colours that were changed so that they can be read.
    read: HashMap<(u32, u32), u32>,
    least: f32,
    curl: Vec<u8>,
    curl_of: (i32, i32),
}

impl Default for Screen {
    fn default() -> Self {
        Self { inks: Vec::new(), read: HashMap::new(), least: 0.0, curl: Vec::new(), curl_of: (0, 0) }
    }
}

/// The colour a program asked for.
pub fn color(color: Color, changed: &Colors, look: &Look) -> u32 {
    let own = |index: usize| changed[index].map(|c| (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32);
    let scheme = &look.scheme;
    let simple = |index: usize| own(index).unwrap_or_else(|| numbered(index, look));
    match color {
        Color::Spec(c) => (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32,
        Color::Indexed(index) => simple(index as usize),
        Color::Named(name) => match name {
            NamedColor::Foreground | NamedColor::BrightForeground => own(NamedColor::Foreground as usize).unwrap_or(scheme.text),
            NamedColor::Background => own(NamedColor::Background as usize).unwrap_or(scheme.back),
            NamedColor::Cursor => own(NamedColor::Cursor as usize).unwrap_or(scheme.cursor),
            NamedColor::DimForeground => mix(scheme.text, scheme.back, 0.4),
            name if (name as usize) < 16 => simple(name as usize),
            name => mix(simple(name as usize - NamedColor::DimBlack as usize), scheme.back, 0.4),
        },
    }
}

/// The 256 colours with a number: the scheme's own, a cube, and greys.
pub fn numbered(index: usize, look: &Look) -> u32 {
    let step = |n: usize| if n == 0 { 0 } else { 55 + n as u32 * 40 };
    match index {
        0..=15 => look.scheme.colours[index],
        16..=231 => {
            let n = index - 16;
            step(n / 36) << 16 | step(n / 6 % 6) << 8 | step(n % 6)
        }
        232..=255 => (8 + (index as u32 - 232) * 10) * 0x01_01_01,
        256 => look.scheme.text,
        257 => look.scheme.back,
        _ => look.scheme.cursor,
    }
}

fn is_sign(c: char) -> bool {
    matches!(c, '!' | '#' | '$' | '%' | '&' | '*' | '+' | '-' | '.' | '/' | ':' | ';' | '<' | '=' | '>' | '?' | '@' | '\\' | '^' | '_' | '|' | '~')
}

/// Lines and blocks are part of a picture, not something to be read.
fn is_drawn(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259F | 0x2800..=0x28FF | 0xE0B0..=0xE0BF | 0x1FB00..=0x1FB3B)
}

fn style_of(cell: &Cell, look: &Look) -> u8 {
    let bold = look.bold && cell.flags.contains(Flags::BOLD);
    let slanted = look.slanted && cell.flags.contains(Flags::ITALIC);
    bold as u8 * BOLD | slanted as u8 * ITALIC
}

impl Screen {
    /// Draws the visible lines with their first cell at `x`, `y`. While it scrolls, everything is `shift`
    /// lower than it should be, and lines from beyond the edge fill the gap. Returns where the cursor is.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, c: &mut Canvas, term: &Term<Ear>, glyphs: &mut Glyphs, look: &Look, (x, y): (i32, i32), shift: i32, marks: &Marks) -> Option<Spot> {
        if self.least != look.readable {
            self.least = look.readable;
            self.read.clear();
        }
        let content = term.renderable_content();
        let (grid, offset) = (term.grid(), content.display_offset as i32);
        let (columns, rows) = (grid.columns(), grid.screen_lines() as i32);
        let (w, h) = (glyphs.cell.w, glyphs.cell.h);
        let y = y + shift;
        let more = |shift: i32| if shift > 0 { (shift + h - 1) / h } else { 0 };
        let first = (-more(shift)).max(offset - grid.history_size() as i32);
        let last = (rows + more(-shift)).min(rows + offset);
        let place = |row: i32, column: usize| (row - first) as usize * columns + column;
        let point = content.cursor.point;
        let shows = content.cursor.shape != CursorShape::Hidden && point.line.0 + offset < rows;
        let cursor = shows.then_some((point.line.0 + offset, point.column.0));

        self.inks.clear();
        for row in first..last {
            let line = Line(row - offset);
            let mut open: Option<(usize, u32)> = None;
            for column in 0..columns {
                let at = Point::new(line, Column(column));
                let ink = self.ink(&grid[line][Column(column)], at, content.colors, look, content.selection.as_ref(), marks);
                self.inks.push(ink);
                if open.map(|(_, back)| back) != ink.back {
                    if let Some((from, back)) = open {
                        c.fill(Rect::new((x + from as i32 * w) as f32, (y + row * h) as f32, ((column - from) as i32 * w) as f32, h as f32), 0.0, rgb(back));
                    }
                    open = ink.back.map(|back| (column, back));
                }
            }
            if let Some((from, back)) = open {
                c.fill(Rect::new((x + from as i32 * w) as f32, (y + row * h) as f32, ((columns - from) as i32 * w) as f32, h as f32), 0.0, rgb(back));
            }
        }

        let mut spot = None;
        let mut text = String::new();
        for row in first..last {
            let line = &grid[Line(row - offset)];
            let top = y + row * h;
            let mut column = 0;
            while column < columns {
                let (cell, ink) = (&line[Column(column)], self.inks[place(row, column)]);
                let left = x + column as i32 * w;
                let cells = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
                let style = style_of(cell, look);
                let is_cursor = cursor == Some((row, column));
                let more = cell.zerowidth().filter(|more| !more.is_empty());
                if is_cursor {
                    text.clear();
                    text.push(cell.c);
                    text.extend(more.into_iter().flatten());
                    let back = ink.back.unwrap_or(look.scheme.back);
                    spot = Some(Spot { column, row: row as usize, cells, shape: content.cursor.shape, text: text.clone(), style, back, color: color(Color::Named(NamedColor::Cursor), content.colors, look) });
                }
                self.lines(c, cell, ink, glyphs, look, content.colors, (left, top, cells));
                let mut wide = 1;
                if cell.flags.intersects(Flags::HIDDEN | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                } else if let Some(more) = more {
                    text.clear();
                    text.push(cell.c);
                    text.extend(more);
                    glyphs.group(&text, style, cells).paint(c, left, top, rgb(ink.text));
                } else if look.kind.ligatures && is_sign(cell.c) {
                    text.clear();
                    text.push(cell.c);
                    while wide < LONGEST && column + wide < columns {
                        let (next, its) = (&line[Column(column + wide)], self.inks[place(row, column + wide)]);
                        let joins = is_sign(next.c) && its.text == ink.text && style_of(next, look) == style && next.extra.is_none();
                        // Next to the cursor every sign is by itself, so that one can see what one edits.
                        if !joins || cursor.is_some_and(|(r, at)| r == row && (column..=column + wide).contains(&at)) {
                            break;
                        }
                        text.push(next.c);
                        self.lines(c, next, its, glyphs, look, content.colors, (left + wide as i32 * w, top, 1));
                        wide += 1;
                    }
                    let glyph = if wide > 1 { glyphs.group(&text, style, wide as i32) } else { glyphs.letter(cell.c, style, 1) };
                    glyph.paint(c, left, top, rgb(ink.text));
                } else if cell.c > ' ' {
                    glyphs.letter(cell.c, style, cells).paint(c, left, top, rgb(ink.text));
                }
                column += wide;
            }
        }
        spot
    }

    fn ink(&mut self, cell: &Cell, at: Point, changed: &Colors, look: &Look, selected: Option<&SelectionRange>, marks: &Marks) -> Ink {
        let flags = cell.flags;
        let named = match cell.fg {
            Color::Named(name) if look.bold_is_brighter && flags.contains(Flags::BOLD) && (name as usize) < 8 => Color::Named(name.to_bright()),
            Color::Indexed(index @ 0..=7) if look.bold_is_brighter && flags.contains(Flags::BOLD) => Color::Indexed(index + 8),
            other => other,
        };
        let mut text = color(named, changed, look);
        let is_plain = cell.bg == Color::Named(NamedColor::Background) && changed[NamedColor::Background as usize].is_none();
        let mut back = (!is_plain).then(|| color(cell.bg, changed, look));
        if flags.contains(Flags::INVERSE) {
            let below = back.unwrap_or(look.scheme.back);
            (text, back) = (below, Some(text));
        }
        if flags.contains(Flags::DIM) {
            text = mix(text, back.unwrap_or(look.scheme.back), 0.4);
        }
        if selected.is_some_and(|range| range.contains(at)) {
            back = Some(look.scheme.mark);
        } else if marks.current.is_some_and(|found| found.contains(&at)) {
            (text, back) = (0xFFFFFF, Some(theme::accent().rgb));
        } else if !marks.found.is_empty() {
            let next = marks.found.partition_point(|found| *found.end() < at);
            if marks.found.get(next).is_some_and(|found| found.contains(&at)) {
                back = Some(mix(back.unwrap_or(look.scheme.back), theme::accent().rgb, 0.35));
            }
        }
        if cell.c > ' ' && self.least > 1.0 && !is_drawn(cell.c) && !flags.contains(Flags::HIDDEN) {
            let (below, least) = (back.unwrap_or(look.scheme.back), self.least);
            text = *self.read.entry((text, below)).or_insert_with(|| readable(text, below, least));
            if self.read.len() > 4096 {
                self.read.clear();
            }
        }
        if marks.link.is_some_and(|link| link.contains(&at)) {
            text = readable(theme::accent().rgb, back.unwrap_or(look.scheme.back), 2.5);
        }
        Ink { text, back }
    }

    /// Lines under and through letters.
    #[allow(clippy::too_many_arguments)]
    fn lines(&mut self, c: &mut Canvas, cell: &Cell, ink: Ink, glyphs: &Glyphs, look: &Look, changed: &Colors, (x, y, cells): (i32, i32, i32)) {
        let is_link = cell.extra.is_some() && cell.hyperlink().is_some();
        if !cell.flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT) && !is_link {
            return;
        }
        let size = glyphs.cell;
        let paint = rgb(cell.underline_color().map_or(ink.text, |own| color(own, changed, look)));
        let (left, wide, line) = (x as f32, (size.w * cells) as f32, size.line as f32);
        let under = (y + size.under) as f32;
        let flags = cell.flags;
        let mut row = |top: f32, from: f32, long: f32| c.fill(Rect::new(left + from, top, long, line), 0.0, paint);
        if flags.contains(Flags::UNDERLINE) {
            row(under, 0.0, wide);
        } else if flags.contains(Flags::DOUBLE_UNDERLINE) {
            row(under, 0.0, wide);
            row((under + line * 2.0).min((y + size.h) as f32 - line), 0.0, wide);
        } else if flags.contains(Flags::DOTTED_UNDERLINE) || is_link {
            (0..(wide / (line * 3.0)).ceil() as i32).for_each(|i| row(under, i as f32 * line * 3.0, line));
        } else if flags.contains(Flags::DASHED_UNDERLINE) {
            row(under, 0.0, (wide * 0.6).round());
        } else if flags.contains(Flags::UNDERCURL) {
            self.curl(size.w * cells, size.line);
            c.mask(&self.curl, size.w * cells, x, (y + size.under - size.line).min(y + size.h - self.curl.len() as i32 / (size.w * cells)), paint);
        }
        if flags.contains(Flags::STRIKEOUT) {
            c.fill(Rect::new(left, (y + size.strike) as f32, wide, line), 0.0, rgb(ink.text));
        }
    }

    /// One wave that joins the next one.
    fn curl(&mut self, w: i32, line: i32) {
        if self.curl_of == (w, line) {
            return;
        }
        self.curl_of = (w, line);
        let high = line * 4;
        let (middle, swing) = (high as f32 / 2.0, line as f32 * 1.2);
        self.curl = (0..high * w).map(|i| {
            let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            let wave = middle + (x / w as f32 * std::f32::consts::TAU).sin() * swing;
            ((line as f32 * 0.5 + 0.6 - (y - wave).abs()).clamp(0.0, 1.0) * 255.0) as u8
        }).collect();
    }
}

/// Draws the cursor at any place, as it may be on its way. `shine` is how much of it shows, for blinking.
#[allow(clippy::too_many_arguments)]
pub fn cursor(c: &mut Canvas, spot: &Spot, glyphs: &mut Glyphs, look: &Look, (x, y): (f32, f32), home: (i32, i32), shine: f32, active: bool) {
    let (w, h) = ((glyphs.cell.w * spot.cells) as f32, glyphs.cell.h as f32);
    let paint = rgb(spot.color).fade(shine);
    let line = (look.cursor_width as f32 * kit::scale::now()).round();
    let area = Rect::new(x, y, w, h);
    match spot.shape {
        CursorShape::Hidden => {}
        _ if !active => c.stroke(area, 1.5, 1.0, paint.fade(0.7)),
        CursorShape::Beam => c.fill(Rect::new((x - (line / 2.0).floor()).max(0.0), y, line, h), (line / 2.0).min(1.5), paint),
        CursorShape::Underline => c.fill(Rect::new(x, y + h - line, w, line), (line / 2.0).min(1.5), paint),
        CursorShape::HollowBlock => c.stroke(area, 1.5, line, paint),
        CursorShape::Block => {
            c.fill(area, 1.5, paint);
            if spot.text.trim().is_empty() {
                return;
            }
            // The letter below shows in the colour of the background, where the cursor covers it.
            let below = rgb(readable(spot.back, spot.color, 3.0)).fade(shine);
            c.clipped(area, |c| {
                let glyph = match (spot.text.chars().count(), spot.text.chars().next()) {
                    (1, Some(letter)) => glyphs.letter(letter, spot.style, spot.cells),
                    _ => glyphs.group(&spot.text, spot.style, spot.cells),
                };
                glyph.paint(c, home.0, home.1, below);
            });
        }
    }
}

/// True if a program wants to know what the mouse does.
pub fn wants_mouse(mode: &TermMode) -> bool {
    mode.intersects(TermMode::MOUSE_REPORT_CLICK | TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::look::Book;
    use crate::session::{Ear, Size};
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    pub fn term(text: &str, size: Size) -> Term<Ear> {
        let mut term = Term::new(Config::default(), &size, Ear::nobody());
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut term, text.as_bytes());
        term
    }

    fn picture(text: &str, book: &Book, marks: &Marks) -> (Canvas, Option<Spot>, Glyphs) {
        let look = book.look("");
        let mut glyphs = Glyphs::new(look.kind.clone());
        let mut c = Canvas::new(glyphs.cell.w * 20, glyphs.cell.h * 5);
        c.clear(rgb(look.scheme.back));
        let spot = Screen::default().draw(&mut c, &term(text, Size(20, 5)), &mut glyphs, &look, (0, 0), 0, marks);
        (c, spot, glyphs)
    }

    fn at(c: &Canvas, glyphs: &Glyphs, column: i32, row: i32) -> u32 {
        c.pixels()[((row * glyphs.cell.h + 1) * c.w + column * glyphs.cell.w + 1) as usize] & 0xFF_FFFF
    }

    #[test]
    fn colours_are_where_programs_put_them() {
        let book = Book::parse("colours = Windows");
        let (c, spot, glyphs) = picture("\x1b[41m  \x1b[48;5;21m \x1b[48;2;1;2;3m \x1b[0m\x1b[7m \x1b[0m \r\nab", &book, &Marks::default());
        let look = book.look("");
        assert_eq!([0, 1, 2, 3, 4, 5].map(|column| at(&c, &glyphs, column, 0)), [0xC50F1F, 0xC50F1F, 0x0000FF, 0x010203, look.scheme.text, look.scheme.back]);
        let spot = spot.unwrap();
        assert_eq!((spot.column, spot.row, spot.cells), (2, 1, 1));
    }

    #[test]
    fn marks_are_shown_and_text_stays_readable() {
        let found = [Point::new(Line(0), Column(1))..=Point::new(Line(0), Column(2)), Point::new(Line(0), Column(5))..=Point::new(Line(0), Column(5))];
        let book = Book::parse("colours = Paper");
        let (c, _, glyphs) = picture("\x1b[97m       ", &book, &Marks { found: &found, current: Some(&found[1]), link: None });
        let accent = theme::accent().rgb;
        assert_eq!([0, 1, 2, 3, 5].map(|column| at(&c, &glyphs, column, 0)), [0xFFFFFF, mix(0xFFFFFF, accent, 0.35), mix(0xFFFFFF, accent, 0.35), 0xFFFFFF, accent]);
        let look = book.look("");
        let mut screen = Screen { least: 2.5, ..Default::default() };
        let cell = Cell { c: 'x', fg: Color::Spec(alacritty_terminal::vte::ansi::Rgb { r: 255, g: 255, b: 255 }), ..Default::default() };
        let ink = screen.ink(&cell, Point::new(Line(0), Column(0)), &Colors::default(), &look, None, &Marks::default());
        assert!(crate::schemes::contrast(ink.text, 0xFFFFFF) >= 2.5);
    }

    #[test]
    fn lines_beyond_the_edge_fill_the_gap_while_it_scrolls() {
        let book = Book::parse("colours = Windows");
        let look = book.look("");
        let mut glyphs = Glyphs::new(look.kind.clone());
        let h = glyphs.cell.h;
        let mut term = term("\x1b[41m \x1b[0m\r\n\x1b[42m \x1b[0m\r\n\x1b[44m \x1b[0m\r\n4\r\n5\r\n6", Size(20, 4));
        let mut row = |term: &Term<Ear>, shift: i32, at: i32| {
            let mut c = Canvas::new(glyphs.cell.w * 20, h * 4);
            c.clear(rgb(look.scheme.back));
            Screen::default().draw(&mut c, term, &mut glyphs, &look, (0, 0), shift, &Marks::default());
            c.pixels()[((at * h + h / 2) * c.w + 1) as usize] & 0xFF_FFFF
        };
        let [red, green, blue] = [1, 2, 4].map(|i| look.scheme.colours[i]);
        assert_eq!([row(&term, 0, 0), row(&term, h, 0), row(&term, h * 2, 0), row(&term, h * 9, 3)], [blue, green, red, look.scheme.back]);
        term.scroll_display(alacritty_terminal::grid::Scroll::Top);
        assert_eq!([row(&term, 0, 0), row(&term, -h, 0), row(&term, h, 1)], [red, green, red]);
    }

    #[test]
    #[ignore]
    fn cost() {
        let look = Book::default().look("");
        let mut glyphs = Glyphs::new(look.kind.clone());
        let size = Size(230, 62);
        let line = "\x1b[32mfn\x1b[0m main() -> \x1b[1;34mResult\x1b[0m { let x = a != b && c >= 10; } // some words here   ".repeat(4);
        let term = term(&line.repeat(62), size);
        let mut c = Canvas::new(glyphs.cell.w * 230, glyphs.cell.h * 62);
        let mut screen = Screen::default();
        let mut run = |count: u32| {
            let start = std::time::Instant::now();
            for _ in 0..count {
                c.clear(rgb(0xFFFFFF));
                screen.draw(&mut c, &term, &mut glyphs, &look, (0, 0), 0, &Marks::default());
            }
            start.elapsed().as_secs_f32() * 1000.0 / count as f32
        };
        println!("first {:.1} ms, then {:.2} ms for {}x{}", run(1), run(200), c.w, c.h);
    }
}
