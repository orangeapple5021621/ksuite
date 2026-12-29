//! Puts the parts of a message into lines that fit the window.

use crate::home;
use crate::markup::{is_only_emoji, Bit, Block, Goal, Look, Size};
use crate::model::Id;
use crate::picture::Want;
use kit::{Rect, Style, Text};

pub const LINE: f32 = 22.0;
const EMOJI: f32 = 20.0;
const LARGE: f32 = 42.0;
const QUOTE: f32 = 14.0;
const POINT: f32 = 20.0;
/// Between the point of a list and its text.
const GAP: f32 = 7.0;
const PAD: f32 = 12.0;

pub enum What {
    Text(Box<str>, Style, Look),
    Emoji(Want),
}

pub struct Run {
    pub area: Rect,
    pub what: What,
    pub goal: Option<Goal>,
}

#[derive(Default)]
pub struct Laid {
    pub h: f32,
    pub runs: Vec<Run>,
    /// Boxes behind code, and the lines beside quotes.
    pub codes: Vec<Rect>,
    pub quotes: Vec<Rect>,
}

fn style(size: Size, look: Look) -> Style {
    if look.code {
        return Style::family(kit::text::fixed_font(), 13.5);
    }
    let style = match size {
        Size::Small => Style::ui(12.5, 400),
        Size::Usual => Style::ui(15.0, if look.bold { 650 } else { 400 }),
        Size::Heading(1) => Style::ui(22.0, 700),
        Size::Heading(2) => Style::ui(18.0, 700),
        Size::Heading(_) => Style::ui(16.5, 700),
    };
    if look.slanted { style.slanted() } else { style }
}

fn line_of(size: Size) -> f32 {
    match size {
        Size::Small => 17.0,
        Size::Usual => LINE,
        Size::Heading(1) => 32.0,
        Size::Heading(2) => 27.0,
        Size::Heading(_) => 24.0,
    }
}

/// The picture of an emoji that is `size` large.
pub fn emoji(name: &str, id: Id, size: f32) -> Want {
    let side = (size * kit::scale::now()).round() as u16;
    let from = if id == Id::NONE { name.to_string() } else { home::picture(&format!("/emojis/{id}.png?size={}", if side > 48 { 96 } else { 48 })) };
    Want { from: from.into(), w: side, h: side, round: 0, is_letter: id == Id::NONE, is_whole: true }
}

struct Pen<'a> {
    text: &'a mut Text,
    laid: Laid,
    left: f32,
    right: f32,
    x: f32,
    /// The middle of the current line.
    y: f32,
    line: f32,
}

impl Pen<'_> {
    fn turn(&mut self) {
        (self.x, self.y) = (self.left, self.y + self.line);
    }

    fn word(&mut self, text: &str, w: f32, style: Style, look: Look, goal: &Option<Goal>) {
        // Words of the same kind on one line are drawn in one go.
        if let Some(Run { area, what: What::Text(known, _, its), goal: whose }) = self.laid.runs.last_mut() {
            if *its == look && whose == goal && (area.right() - self.x).abs() < 0.01 && area.centre().1 == self.y {
                *known = format!("{known}{text}").into();
                area.w += w;
                self.x += w;
                return;
            }
        }
        let area = Rect::around(self.x + w / 2.0, self.y, w, self.line);
        self.laid.runs.push(Run { area: Rect { x: self.x, ..area }, what: What::Text(text.into(), style, look), goal: goal.clone() });
        self.x += w;
    }

    fn write(&mut self, text: &str, size: Size, look: Look, goal: &Option<Goal>) {
        let style = style(size, look);
        let cuts = self.text.cuts(text, style);
        let width = |from: usize, to: usize| {
            let at = |byte: usize| cuts[cuts.partition_point(|(cut, _)| *cut < byte).min(cuts.len() - 1)].1;
            at(to) - at(from)
        };
        let mut from = 0;
        for word in text.split_inclusive([' ', '\u{3000}']) {
            let (mut start, end) = (from, from + word.len());
            let solid = from + word.trim_end().len();
            if self.x > self.left && self.x + width(start, solid) > self.right {
                self.turn();
            }
            // A word longer than a line is cut wherever the line ends.
            while width(start, solid) > self.right - self.x {
                let room = width(0, start) + self.right - self.x;
                let cut = cuts[cuts.partition_point(|(_, so_far)| *so_far <= room).saturating_sub(1)].0;
                let cut = if cut > start { cut } else { cuts.iter().map(|(cut, _)| *cut).find(|cut| *cut > start).unwrap_or(end) };
                self.word(&text[start..cut], width(start, cut), style, look, goal);
                start = cut;
                if start >= solid {
                    break;
                }
                self.turn();
            }
            if start < end {
                self.word(&text[start..end], width(start, end), style, look, goal);
            }
            from = end;
        }
    }

    fn emoji(&mut self, name: &str, id: Id, size: f32) {
        if self.x > self.left && self.x + size > self.right {
            self.turn();
        }
        let area = Rect::around(self.x + size / 2.0 + 1.0, self.y, size, size);
        self.laid.runs.push(Run { area, what: What::Emoji(emoji(name, id, size)), goal: None });
        self.x += size + 2.0;
    }
}

pub fn lay(blocks: &[Block], text: &mut Text, width: f32) -> Laid {
    let large = is_only_emoji(blocks);
    let mut pen = Pen { text, laid: Laid::default(), left: 0.0, right: width, x: 0.0, y: 0.0, line: LINE };
    let mut top = 0.0;
    for block in blocks {
        match block {
            Block::Line { bits, size, quoted, point, depth } => {
                let begin = top;
                pen.line = if large { LARGE + 4.0 } else { line_of(*size) };
                let point = point.as_ref().map(|point| {
                    let style = style(*size, Look::default());
                    (point, style, pen.text.width(point, style))
                });
                let room = point.map_or(0.0, |(.., w)| POINT * *depth as f32 + (w + GAP).max(POINT));
                pen.left = room + if *quoted { QUOTE } else { 0.0 };
                (pen.x, pen.y) = (pen.left, top + pen.line / 2.0);
                if let Some((point, style, w)) = point {
                    pen.x -= w + GAP;
                    pen.word(point, w, style, Look::default(), &None);
                    pen.x = pen.left;
                }
                for bit in bits {
                    match bit {
                        Bit::Text(text, look, goal) => pen.write(text, *size, *look, goal),
                        Bit::Emoji(name, id) => pen.emoji(name, *id, if large { LARGE } else { EMOJI }),
                    }
                }
                top = pen.y + pen.line / 2.0;
                if *quoted {
                    match pen.laid.quotes.last_mut().filter(|quote| (quote.bottom() - begin).abs() < 0.5) {
                        Some(quote) => quote.h = top - quote.y,
                        None => pen.laid.quotes.push(Rect::new(0.0, begin, 3.0, top - begin)),
                    }
                }
            }
            Block::Code(code) => {
                let look = Look { code: true, ..Default::default() };
                let style = style(Size::Usual, look);
                let begin = top + 3.0;
                (pen.line, pen.left) = (19.0, PAD);
                pen.y = begin + PAD - 2.0 - pen.line / 2.0;
                for line in code.lines() {
                    let starts = pen.text.rows(line, style, width - PAD * 2.0);
                    for (i, start) in starts.iter().enumerate() {
                        pen.turn();
                        let part = &line[*start as usize..starts.get(i + 1).map_or(line.len(), |end| *end as usize)];
                        if !part.is_empty() {
                            let w = pen.text.cuts(part, style).last().map_or(0.0, |(_, w)| *w);
                            pen.word(part, w, style, look, &None);
                        }
                    }
                }
                top = pen.y + pen.line / 2.0 + PAD - 2.0;
                pen.laid.codes.push(Rect::new(0.0, begin, width, top - begin));
                top += 3.0;
            }
        }
    }
    Laid { h: top, ..pen.laid }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::{read, Names};

    struct Nobody;

    impl Names for Nobody {
        fn person(&self, _: Id) -> String {
            "Ann".into()
        }
        fn channel(&self, _: Id) -> String {
            "talk".into()
        }
    }

    fn laid(text: &str, width: f32) -> Laid {
        lay(&read(text, &Nobody), &mut Text::new(), width)
    }

    fn words(laid: &Laid) -> String {
        laid.runs.iter().map(|run| if let What::Text(text, ..) = &run.what { &**text } else { "?" }).collect()
    }

    #[test]
    fn everything_fits_and_nothing_is_lost() {
        let long = "a".repeat(300);
        let text = format!("Some **words that are bold** and {long} then https://example.com/a/very/long/address/that/goes/on and \u{1F600} `code here` \u{fc}\u{4e2d}\u{6587} end");
        for width in [90.0, 200.0, 431.0, 900.0] {
            let laid = laid(&text, width);
            assert_eq!(words(&laid).replace(' ', ""), text.replace(['*', '`', ' '], "").replace('\u{1F600}', "?"), "at {width}");
            for run in &laid.runs {
                let blank = if let What::Text(text, ..) = &run.what { (text.len() - text.trim_end().len()) as f32 * 9.0 } else { 0.0 };
                assert!(run.area.right() <= width + blank + 0.6, "{} sticks out at {width}", run.area.right());
            }
            assert!(laid.runs.iter().all(|run| run.area.bottom() <= laid.h + 0.1));
        }
    }

    #[test]
    fn lines_are_shared() {
        let laid = laid("one two three\nfour", 400.0);
        assert_eq!((laid.runs.len(), laid.h), (2, LINE * 2.0));
        assert!(super::lay(&read("\u{1F600}", &Nobody), &mut Text::new(), 400.0).h > 40.0);
    }

    #[test]
    fn quotes_and_code_have_backs() {
        let laid = laid("> a\n> b\nc\n```\nx\n\ny\n```", 300.0);
        assert_eq!((laid.quotes.len(), laid.quotes[0].h, laid.codes.len()), (1, LINE * 2.0, 1));
        assert!(laid.codes[0].bottom() <= laid.h && laid.codes[0].h > 57.0);
    }
}
