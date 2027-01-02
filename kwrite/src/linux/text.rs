//! The text on the paper: its lines, what is chosen of it, and every way to change it.

use super::lay::Laid;
use crate::model::{Block, Cell, Document, Form, Line, Look, Mark, Picture, Piece, Row, Sheet, INCH};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

/// What stands for a picture among the letters.
pub const PICTURE: char = '\u{FFFC}';
/// How far in lists and quotes go at a time.
const STEP: i32 = INCH / 2;
const MOST_STEPS: usize = 500;

/// Letters that look the same, from the end of the run before up to `end`, in bytes.
#[derive(Clone, PartialEq, Debug)]
pub struct Run {
    pub end: usize,
    pub look: Rc<Look>,
    pub picture: Option<Rc<Picture>>,
}

/// A cell without what is written in it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Frame {
    pub w: i32,
    pub back: Option<u32>,
    pub has_frame: bool,
    pub goes_on: bool,
    pub begins: bool,
}

#[derive(PartialEq, Debug)]
pub struct Shape {
    pub left: i32,
    pub cells: Vec<Frame>,
}

/// The cell that a line is in.
#[derive(Clone, Debug)]
pub struct Place {
    pub table: u32,
    pub row: usize,
    pub column: usize,
    pub shape: Rc<Shape>,
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        (self.table, self.row, self.column) == (other.table, other.row, other.column)
    }
}

/// Text up to the next Enter.
#[derive(Clone, Default)]
pub struct Para {
    pub form: Form,
    pub text: String,
    pub runs: Vec<Run>,
    /// How letters look that come to an empty line.
    pub bare: Rc<Look>,
    pub cell: Option<Place>,
    /// Where its letters stand, until it changes.
    pub laid: RefCell<Option<Rc<Laid>>>,
}

/// A place between two letters: in which line, and behind how many of its bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
pub struct Spot {
    pub para: usize,
    pub at: usize,
}

impl Spot {
    pub fn new(para: usize, at: usize) -> Self {
        Self { para, at }
    }
}

impl Para {
    fn like(&self) -> Self {
        Self { form: self.form.clone(), bare: self.bare.clone(), cell: self.cell.clone(), ..Self::default() }
    }

    pub fn starts(&self) -> impl Iterator<Item = (usize, &Run)> {
        std::iter::once(0).chain(self.runs.iter().map(|run| run.end)).zip(&self.runs)
    }

    fn push(&mut self, text: &str, look: &Rc<Look>, picture: Option<Rc<Picture>>) {
        if text.is_empty() {
            return;
        }
        self.text.push_str(text);
        let end = self.text.len();
        match self.runs.last_mut() {
            Some(last) if picture.is_none() && last.picture.is_none() && last.look == *look => last.end = end,
            _ => self.runs.push(Run { end, look: look.clone(), picture }),
        }
    }

    /// Adds a part of another line.
    fn add(&mut self, from: &Self, part: Range<usize>) {
        for (start, run) in from.starts() {
            let (start, end) = (start.max(part.start), run.end.min(part.end));
            if start < end {
                self.push(&from.text[start..end], &run.look, run.picture.clone());
            }
        }
    }

    fn part(&self, part: Range<usize>) -> Self {
        let mut out = self.like();
        out.add(self, part);
        out
    }

    /// The look that letters get at a place: that of the one before, or of the first.
    pub fn look_at(&self, at: usize) -> Rc<Look> {
        let run = self.runs.iter().find(|run| at <= run.end);
        run.or(self.runs.last()).map_or(&self.bare, |run| &run.look).clone()
    }

    /// The run with the letter that begins there.
    pub fn run_from(&self, at: usize) -> Option<(usize, &Run)> {
        self.starts().find(|(_, run)| at < run.end)
    }

    fn before(&self, at: usize) -> usize {
        self.stops(..at).next_back().unwrap_or(0)
    }

    fn after(&self, at: usize) -> usize {
        self.stops(..).find(|stop| *stop > at).unwrap_or(self.text.len())
    }

    /// Everywhere a caret may stand: not between a letter and its accents.
    fn stops(&self, part: impl std::slice::SliceIndex<str, Output = str>) -> impl DoubleEndedIterator<Item = usize> + '_ {
        let is_joined = |c: char| matches!(c as u32, 0x300..=0x36F | 0x200D | 0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF | 0x20D0..=0x20FF);
        let text = self.text.get(part).unwrap_or_default();
        text.char_indices().filter(move |(at, c)| !is_joined(*c) && !text[..*at].ends_with('\u{200D}')).map(|(at, _)| at)
    }

    fn count(&self) -> usize {
        self.text.chars().count()
    }

    fn forget(&self) {
        self.laid.take();
    }
}

fn same_list(a: &Mark, b: &Mark) -> bool {
    matches!((a, b), (Mark::Number(a, _, x), Mark::Number(b, _, y)) if (a, x) == (b, y))
}

fn paras_of(blocks: &[Block], tables: &mut u32) -> Vec<Para> {
    let mut all = Vec::new();
    for block in blocks {
        match block {
            Block::Line(line) => all.push(para_of(line, None)),
            Block::Table(rows) => {
                *tables += 1;
                for (number, row) in rows.iter().enumerate().filter(|(_, row)| !row.cells.is_empty()) {
                    let cells = row.cells.iter().map(|cell| Frame { w: cell.w, back: cell.back, has_frame: cell.has_frame, goes_on: cell.goes_on, begins: cell.begins }).collect();
                    let shape = Rc::new(Shape { left: row.left, cells });
                    for (column, cell) in row.cells.iter().enumerate() {
                        let place = Place { table: *tables, row: number, column, shape: shape.clone() };
                        let lines = if cell.lines.is_empty() { &[Line::default()][..] } else { &cell.lines };
                        all.extend(lines.iter().map(|line| para_of(line, Some(place.clone()))));
                    }
                }
            }
        }
    }
    all
}

fn para_of(line: &Line, cell: Option<Place>) -> Para {
    let bare = line.bare.as_ref().map(|(font, size)| Look { font: font.clone(), size: *size, ..Look::default() });
    let mut para = Para { form: line.form.clone(), cell, ..Para::default() };
    for piece in &line.pieces {
        match piece {
            Piece::Text(text, look) => para.push(text, &Rc::new(look.clone()), None),
            Piece::Picture(picture) => para.push(PICTURE.encode_utf8(&mut [0; 4]), &para.look_at(usize::MAX), Some(Rc::new(picture.clone()))),
        }
    }
    para.bare = bare.map(Rc::new).unwrap_or_else(|| para.look_at(usize::MAX));
    para
}

fn line_of(para: &Para) -> Line {
    let mut line = Line { form: para.form.clone(), ..Line::default() };
    for (start, run) in para.starts() {
        match &run.picture {
            Some(picture) => line.pieces.push(Piece::Picture(Picture::clone(picture))),
            None => line.write(&para.text[start..run.end], &run.look),
        }
    }
    line.bare = line.pieces.is_empty().then(|| (para.bare.font.clone(), para.bare.size));
    line
}

fn blocks_of(all: &[Para]) -> Vec<Block> {
    let table = |para: &Para| para.cell.as_ref().map(|cell| cell.table);
    let mut blocks = Vec::new();
    for part in all.chunk_by(|a, b| table(a).is_some() && table(a) == table(b)) {
        if table(&part[0]).is_none() {
            blocks.push(Block::Line(line_of(&part[0])));
            continue;
        }
        let mut rows: Vec<(usize, Row)> = Vec::new();
        for para in part {
            let Some(cell) = &para.cell else { continue };
            if rows.last().is_none_or(|(row, _)| *row != cell.row) {
                let cells = cell.shape.cells.iter().map(|one| Cell { w: one.w, back: one.back, has_frame: one.has_frame, goes_on: one.goes_on, begins: one.begins, lines: Vec::new() }).collect();
                rows.push((cell.row, Row { left: cell.shape.left, cells }));
            }
            if let Some(to) = rows.last_mut().and_then(|(_, row)| row.cells.get_mut(cell.column)) {
                to.lines.push(line_of(para));
            }
        }
        blocks.push(Block::Table(rows.into_iter().map(|(_, row)| row).collect()));
    }
    blocks
}

/// What one change took away, and how many lines stand there instead.
struct Step {
    at: usize,
    before: Vec<Para>,
    count: usize,
    carets: [(Spot, Spot); 2],
    /// More letters of the same word belong to it.
    is_typing: bool,
}

pub struct Paper {
    pub all: Vec<Para>,
    pub caret: Spot,
    /// Where the choosing began.
    pub anchor: Spot,
    /// The caret is at the end of a row, and not at the beginning of the next.
    pub leans_back: bool,
    /// How far right the caret wants to be when it goes up and down.
    pub wish: Option<f32>,
    /// How the next letter looks, if that was said without choosing any.
    next: Option<Rc<Look>>,
    done: Vec<Step>,
    undone: Vec<Step>,
    pub is_changed: bool,
    tables: u32,
}

impl Paper {
    pub fn new(document: &Document) -> Self {
        let mut tables = 0;
        let mut all = paras_of(&document.blocks, &mut tables);
        if all.last().is_none_or(|para| para.cell.is_some()) {
            all.push(Para::default());
        }
        Self { all, caret: Spot::default(), anchor: Spot::default(), leans_back: false, wish: None, next: None, done: Vec::new(), undone: Vec::new(), is_changed: false, tables }
    }

    pub fn document(&self, sheet: Sheet) -> Document {
        Document { blocks: blocks_of(&self.all), sheet, lost: Vec::new() }
    }

    /// What is chosen, as a document of its own.
    pub fn chosen_part(&self) -> Document {
        let (from, to) = self.chosen();
        let part: Vec<Para> = (from.para..=to.para).map(|i| {
            let para = &self.all[i];
            para.part(if i == from.para { from.at } else { 0 }..if i == to.para { to.at } else { para.text.len() })
        }).collect();
        Document { blocks: blocks_of(&part), ..Document::default() }
    }

    // Letters are counted for the window: each line has one more than it shows.

    pub fn length(&self) -> usize {
        self.all.iter().map(|para| para.count() + 1).sum::<usize>() - 1
    }

    pub fn number_of(&self, spot: Spot) -> i32 {
        let before: usize = self.all[..spot.para].iter().map(|para| para.count() + 1).sum();
        (before + self.all[spot.para].text[..spot.at].chars().count()) as i32
    }

    pub fn spot_of(&self, number: i32) -> Spot {
        let mut left = number.max(0) as usize;
        for (i, para) in self.all.iter().enumerate() {
            let count = para.count();
            if left <= count {
                return Spot::new(i, para.text.char_indices().nth(left).map_or(para.text.len(), |(at, _)| at));
            }
            left -= count + 1;
        }
        self.end()
    }

    pub fn end(&self) -> Spot {
        let last = self.all.len() - 1;
        Spot::new(last, self.all[last].text.len())
    }

    pub fn text_between(&self, from: Spot, to: Spot) -> String {
        let mut out = String::new();
        for i in from.para..=to.para {
            let text = &self.all[i].text;
            let part = if i == from.para { from.at } else { 0 }..if i == to.para { to.at } else { text.len() };
            if i > from.para {
                out.push('\n');
            }
            out.push_str(&text[part]);
        }
        out
    }

    // What is chosen.

    pub fn chosen(&self) -> (Spot, Spot) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn has_chosen(&self) -> bool {
        self.caret != self.anchor
    }

    pub fn go(&mut self, to: Spot, chooses: bool) {
        self.caret = to;
        if !chooses {
            self.anchor = to;
        }
        (self.next, self.wish, self.leans_back) = (None, None, false);
        if let Some(step) = self.done.last_mut() {
            step.is_typing = false;
        }
    }

    pub fn choose(&mut self, from: Spot, to: Spot) {
        self.go(from, false);
        self.go(to, true);
    }

    /// One letter on, or one back.
    pub fn beside(&self, spot: Spot, is_back: bool) -> Spot {
        let para = &self.all[spot.para];
        match is_back {
            true if spot.at > 0 => Spot::new(spot.para, para.before(spot.at)),
            true if spot.para > 0 => Spot::new(spot.para - 1, self.all[spot.para - 1].text.len()),
            false if spot.at < para.text.len() => Spot::new(spot.para, para.after(spot.at)),
            false if spot.para + 1 < self.all.len() => Spot::new(spot.para + 1, 0),
            _ => spot,
        }
    }

    /// The beginning of the next word, or of this one or the one before.
    pub fn next_word(&self, spot: Spot, is_back: bool) -> Spot {
        let text = &self.all[spot.para].text;
        if if is_back { spot.at == 0 } else { spot.at == text.len() } {
            return self.beside(spot, is_back);
        }
        let at = if is_back {
            let words = text[..spot.at].trim_end_matches(char::is_whitespace);
            let Some(last) = words.chars().next_back() else { return Spot::new(spot.para, 0) };
            words.trim_end_matches(|c| sort(c) == sort(last)).len()
        } else {
            let rest = &text[spot.at..];
            let first = rest.chars().next().map(sort);
            let behind = rest.trim_start_matches(|c| !char::is_whitespace(c) && Some(sort(c)) == first);
            text.len() - behind.trim_start_matches(char::is_whitespace).len()
        };
        Spot::new(spot.para, at)
    }

    /// The word around a place, without the spaces beside it.
    pub fn word_at(&self, spot: Spot) -> (Spot, Spot) {
        let text = &self.all[spot.para].text;
        let kind = text[spot.at..].chars().next().or(text[..spot.at].chars().next_back()).map(sort);
        let is_same = |c: char| Some(sort(c)) == kind;
        let from = text[..spot.at].trim_end_matches(is_same).len();
        let to = text.len() - text[spot.at..].trim_start_matches(is_same).len();
        (Spot::new(spot.para, from), Spot::new(spot.para, to))
    }

    // Changing it.

    /// Puts other lines in place of some, and remembers them.
    fn replace(&mut self, range: Range<usize>, new: Vec<Para>, caret: Spot, is_typing: bool) {
        let chain = self.chain(range.end);
        let (at, count, carets) = (range.start, new.len(), (self.anchor, self.caret));
        let before: Vec<Para> = self.all.splice(range.clone(), new).collect();
        self.follow_numbers(at, at + count, chain);
        (self.caret, self.anchor, self.is_changed) = (caret, caret, true);
        (self.wish, self.leans_back) = (None, false);
        self.undone.clear();
        if let Some(last) = self.done.last_mut().filter(|last| is_typing && last.is_typing && last.at == at && last.count == before.len() && last.carets[1].1 == carets.1) {
            (last.count, last.carets[1]) = (count, (caret, caret));
            return;
        }
        self.done.push(Step { at, before, count, carets: [carets, (caret, caret)], is_typing });
        if self.done.len() > MOST_STEPS {
            self.done.remove(0);
        }
    }

    pub fn can_undo(&self) -> (bool, bool) {
        (!self.done.is_empty(), !self.undone.is_empty())
    }

    pub fn undo(&mut self, is_again: bool) {
        let Some(mut step) = (if is_again { &mut self.undone } else { &mut self.done }).pop() else { return };
        let chain = self.chain(step.at + step.count);
        let count = step.before.len();
        let after = self.all.splice(step.at..step.at + step.count, std::mem::take(&mut step.before)).collect();
        self.follow_numbers(step.at, step.at + count, chain);
        (self.anchor, self.caret) = step.carets[is_again as usize];
        (self.wish, self.next, self.leans_back, self.is_changed) = (None, None, false, true);
        let step = Step { before: after, count, is_typing: false, ..step };
        if is_again { &mut self.done } else { &mut self.undone }.push(step);
    }

    /// The line of the same list before this one, if it counts on from there.
    fn listed_before(&self, i: usize) -> Option<usize> {
        let own = &self.all.get(i)?.form;
        for (j, para) in self.all[..i].iter().enumerate().rev() {
            if para.form.mark == Mark::None || para.cell != self.all[i].cell || para.form.left < own.left {
                return None;
            }
            if para.form.left == own.left {
                return same_list(&para.form.mark, &own.mark).then_some(j);
            }
        }
        None
    }

    /// The lines from here on that count on from what stands before.
    fn chain(&self, from: usize) -> Vec<bool> {
        let number = |i: usize| if let Mark::Number(_, number, _) = self.all[i].form.mark { number } else { 0 };
        let marked = (from..self.all.len()).take_while(|i| self.all[*i].form.mark != Mark::None);
        marked.map(|i| self.listed_before(i).is_some_and(|before| number(i) == number(before) + 1)).collect()
    }

    /// New lines of a list take the next numbers, and those behind them that counted on do so again.
    fn follow_numbers(&mut self, from: usize, end: usize, chain: Vec<bool>) {
        let new = (from..end).map(|i| (i, i > from));
        let behind = (end..).zip(chain).filter(|(_, counts)| *counts).map(|(i, _)| (i, true));
        for (i, counts) in new.chain(behind).collect::<Vec<_>>() {
            let Some(before) = self.listed_before(i).filter(|_| counts) else { continue };
            if let (Mark::Number(_, last, _), Mark::Number(kind, number, sign)) = (self.all[before].form.mark.clone(), self.all[i].form.mark.clone()) {
                // A number that does not follow was meant to begin anew.
                if number != last + 1 && (i >= end || number == last) {
                    self.all[i].form.mark = Mark::Number(kind, last + 1, sign);
                    self.all[i].forget();
                }
            }
        }
    }

    /// What is left of the lines between two places without what stands between them. Cells stay, tables that are
    /// wholly in between do not.
    fn without(&self, from: Spot, to: Spot) -> Vec<Para> {
        let (first, last) = (&self.all[from.para], &self.all[to.para]);
        if first.cell == last.cell {
            // An empty line gives way to the one below.
            let mut joined = if from.at == 0 && to.para > from.para { last.like() } else { first.like() };
            if let (Mark::Number(_, number, _), Mark::Number(kind, _, sign)) = (&first.form.mark, &joined.form.mark) {
                joined.form.mark = Mark::Number(*kind, *number, *sign);
            }
            joined.add(first, 0..from.at);
            joined.add(last, to.at..last.text.len());
            return vec![joined];
        }
        let table = |para: &Para| para.cell.as_ref().map(|cell| cell.table);
        let ends = [table(first), table(last)];
        let mut left = vec![first.part(0..from.at)];
        for para in &self.all[from.para + 1..to.para] {
            let is_kept = para.cell.is_some() && ends.contains(&table(para)) && left.last().is_some_and(|before| before.cell != para.cell) && para.cell != last.cell;
            if is_kept {
                left.push(para.like());
            }
        }
        left.push(last.part(to.at..last.text.len()));
        left
    }

    pub fn erase(&mut self, from: Spot, to: Spot) {
        if from < to {
            self.replace(from.para..to.para + 1, self.without(from, to), from, false);
        }
    }

    pub fn erase_chosen(&mut self) -> bool {
        let (from, to) = self.chosen();
        self.erase(from, to);
        from != to
    }

    /// Takes away the letter before the caret or behind it, or the word.
    pub fn take_away(&mut self, is_back: bool, is_word: bool) {
        if self.erase_chosen() {
            return;
        }
        let here = self.caret;
        let form = &self.all[here.para].form;
        if is_back && here.at == 0 && form.mark != Mark::None {
            return self.set(|form, _| unlisted(form));
        }
        let to = if is_word { self.next_word(here, is_back) } else { self.beside(here, is_back) };
        // A cell is only emptied, and a table in the way stays.
        if self.all[to.para].cell == self.all[here.para].cell {
            self.erase(here.min(to), here.max(to));
        }
    }

    /// How letters look that are typed now.
    pub fn look(&self) -> Rc<Look> {
        if let Some(next) = &self.next {
            return next.clone();
        }
        let (from, _) = self.chosen();
        let para = &self.all[from.para];
        let look = if self.has_chosen() { para.run_from(from.at).map_or_else(|| para.look_at(from.at), |(_, run)| run.look.clone()) } else { para.look_at(from.at) };
        // Behind a link its look does not go on.
        let is_behind = look.link.is_some() && para.run_from(from.at).is_none_or(|(_, run)| run.look.link != look.link);
        if is_behind { Rc::new(Look { link: None, under: false, ink: None, ..Look::clone(&look) }) } else { look }
    }

    /// Writes in place of what is chosen. Each `\n` begins another line.
    pub fn write(&mut self, text: &str, is_typing: bool) {
        self.put(&text.split('\n').collect::<Vec<_>>(), is_typing);
    }

    /// Another row in the same line.
    pub fn begin_row(&mut self) {
        self.put(&["\n"], false);
    }

    fn put(&mut self, lines: &[&str], is_typing: bool) {
        let look = self.look();
        let (from, to) = self.chosen();
        let mut all = if from == to { vec![self.all[from.para].clone()] } else { self.without(from, to) };
        let first = all.remove(0);
        let mut now = first.part(0..from.at);
        let mut new = Vec::new();
        for (i, part) in lines.iter().enumerate() {
            if i > 0 {
                let next = Para { form: Form { new_page: false, ..first.form.clone() }, bare: look.clone(), ..first.like() };
                new.push(std::mem::replace(&mut now, next));
            }
            now.push(part, &look, None);
        }
        let caret = Spot::new(from.para + new.len(), now.text.len());
        now.add(&first, from.at..first.text.len());
        if now.text.is_empty() {
            now.bare = look;
        }
        new.push(now);
        new.append(&mut all);
        // A word is one step back, and the space behind it belongs to it.
        let begins = is_typing && !lines[0].starts_with(char::is_whitespace) && self.all[from.para].text[..from.at].ends_with(char::is_whitespace);
        if let Some(last) = self.done.last_mut().filter(|_| begins) {
            last.is_typing = false;
        }
        self.replace(from.para..to.para + 1, new, caret, is_typing && from == to);
    }

    /// Enter: another line, or the end of a list if nothing stands in this one.
    pub fn begin_line(&mut self) {
        let para = &self.all[self.caret.para];
        if !self.has_chosen() && para.text.is_empty() && para.form.mark != Mark::None {
            return self.set(|form, _| unlisted(form));
        }
        self.write("\n", false);
    }

    /// Puts a document in place of what is chosen.
    pub fn insert(&mut self, document: &Document) {
        let mut new = paras_of(&document.blocks, &mut self.tables);
        if new.is_empty() {
            return;
        }
        let (from, to) = self.chosen();
        let mut rest = self.without(from, to);
        let first = rest.remove(0);
        if first.cell.is_some() {
            // Tables are not put into each other.
            new.iter_mut().for_each(|para| para.cell = first.cell.clone());
        }
        let (mut start, tail) = (first.part(0..from.at), first.part(from.at..first.text.len()));
        let count = new.len();
        let mut all = Vec::new();
        if new[0].cell == first.cell {
            let head = new.remove(0);
            // What comes as a line of its own brings its form along.
            if count > 1 && start.text.is_empty() {
                start.form = head.form.clone();
            }
            start.add(&head, 0..head.text.len());
            all.push(start);
        } else if !start.text.is_empty() {
            all.push(start);
        }
        all.append(&mut new);
        if all.last().is_none_or(|last| last.cell != first.cell) {
            all.push(first.like());
        }
        let place = all.len() - 1;
        let last = &mut all[place];
        let caret = Spot::new(from.para + place, last.text.len());
        last.add(&tail, 0..tail.text.len());
        all.append(&mut rest);
        self.replace(from.para..to.para + 1, all, caret, false);
    }

    /// The first cell of the table at the caret or right before it.
    pub fn first_cell(&self) -> Option<Spot> {
        let table = |i: usize| self.all.get(i)?.cell.as_ref().map(|cell| cell.table);
        let last = (0..=self.caret.para).rev().find(|i| table(*i).is_some())?;
        let first = (0..=last).rev().take_while(|i| table(*i) == table(last)).last()?;
        Some(Spot::new(first, 0))
    }

    /// The next cell, or the one before.
    pub fn next_cell(&self, is_back: bool) -> Option<Spot> {
        let own = self.all[self.caret.para].cell.as_ref()?;
        let is_other = |i: &usize| self.all[*i].cell.as_ref() != Some(own);
        let to = if is_back { (0..self.caret.para).rev().find(is_other)? } else { (self.caret.para..self.all.len()).find(is_other)? };
        let other = self.all[to].cell.as_ref().filter(|other| other.table == own.table)?;
        (0..=to).rev().take_while(|i| self.all[*i].cell.as_ref() == Some(other)).last().map(|first| Spot::new(first, 0))
    }

    /// Changes how the chosen letters look, or the next ones if none are chosen.
    pub fn change(&mut self, change: impl Fn(&mut Look)) {
        let changed = |look: &Rc<Look>| {
            let mut look = Look::clone(look);
            change(&mut look);
            Rc::new(look)
        };
        if !self.has_chosen() {
            let look = changed(&self.look());
            if self.all[self.caret.para].text.is_empty() {
                // It stays, even if the caret leaves before anything is written.
                self.all[self.caret.para].bare = look.clone();
                self.all[self.caret.para].forget();
            }
            self.next = Some(look);
            return;
        }
        let (from, to) = self.chosen();
        let carets = (self.anchor, self.caret);
        let new = (from.para..=to.para).map(|i| {
            let para = &self.all[i];
            let part = if i == from.para { from.at } else { 0 }..if i == to.para { to.at } else { para.text.len() };
            let mut new = para.like();
            new.add(para, 0..part.start);
            for (start, run) in para.starts() {
                let (start, end) = (start.max(part.start), run.end.min(part.end));
                if start < end {
                    new.push(&para.text[start..end], &changed(&run.look), run.picture.clone());
                }
            }
            new.add(para, part.end..para.text.len());
            if part.end == para.text.len() {
                new.bare = changed(&para.bare);
            }
            new
        }).collect();
        self.replace(from.para..to.para + 1, new, to, false);
        self.keep_chosen(carets);
    }

    fn keep_chosen(&mut self, (anchor, caret): (Spot, Spot)) {
        (self.anchor, self.caret) = (anchor, caret);
        if let Some(step) = self.done.last_mut() {
            step.carets[1] = (anchor, caret);
        }
    }

    /// Changes the form of every line that something is chosen of. `form` also gets how many there were before it.
    pub fn set(&mut self, form: impl Fn(&mut Form, usize)) {
        let (from, to) = self.chosen();
        // The beginning of a line does not choose it.
        let last = if to.para > from.para && to.at == 0 { to.para - 1 } else { to.para };
        let carets = (self.anchor, self.caret);
        let new = (from.para..=last).enumerate().map(|(i, at)| {
            let mut para = self.all[at].clone();
            para.forget();
            form(&mut para.form, i);
            para
        }).collect();
        self.replace(from.para..last + 1, new, to, false);
        self.keep_chosen(carets);
    }

    /// Every look among the chosen letters.
    pub fn looks(&self) -> Vec<Rc<Look>> {
        let (from, to) = self.chosen();
        if from == to {
            return vec![self.look()];
        }
        let mut all = Vec::new();
        for i in from.para..=to.para {
            let (para, start, end) = (&self.all[i], if i == from.para { from.at } else { 0 }, if i == to.para { to.at } else { usize::MAX });
            if para.text.is_empty() {
                all.push(para.bare.clone());
            }
            all.extend(para.starts().filter(|(begin, run)| *begin < end && run.end > start).map(|(_, run)| run.look.clone()));
        }
        if all.is_empty() { vec![self.look()] } else { all }
    }

    pub fn forms(&self) -> &[Para] {
        let (from, to) = self.chosen();
        &self.all[from.para..=to.para]
    }

    // Looking for text.

    /// Every place where a text stands.
    pub fn places_of(&self, text: &str, is_exact: bool) -> Vec<(Spot, Spot)> {
        let folded = |c: char| if is_exact { c } else { c.to_lowercase().next().unwrap_or(c) };
        let wanted: Vec<char> = text.chars().map(folded).collect();
        let mut found = Vec::new();
        if wanted.is_empty() {
            return found;
        }
        for (i, para) in self.all.iter().enumerate() {
            let letters: Vec<(usize, char)> = para.text.char_indices().map(|(at, c)| (at, folded(c))).collect();
            let mut at = 0;
            while at + wanted.len() <= letters.len() {
                if letters[at..at + wanted.len()].iter().zip(&wanted).all(|((_, own), c)| own == c) {
                    let end = letters.get(at + wanted.len()).map_or(para.text.len(), |(end, _)| *end);
                    found.push((Spot::new(i, letters[at].0), Spot::new(i, end)));
                    at += wanted.len();
                } else {
                    at += 1;
                }
            }
        }
        found
    }

    pub fn replace_all(&mut self, text: &str, with: &str, is_exact: bool) -> usize {
        let places = self.places_of(text, is_exact);
        let (Some((first, _)), Some((last, _))) = (places.first(), places.last()) else { return 0 };
        let (range, caret) = (first.para..last.para + 1, Spot::new(self.chosen().0.para, 0));
        let new = range.clone().map(|i| {
            let para = &self.all[i];
            let (mut new, mut at) = (para.like(), 0);
            for (from, to) in places.iter().filter(|(from, _)| from.para == i) {
                new.add(para, at..from.at);
                let look = para.run_from(from.at).map_or(para.bare.clone(), |(_, run)| run.look.clone());
                new.push(with, &look, None);
                at = to.at;
            }
            new.add(para, at..para.text.len());
            new
        }).collect();
        self.replace(range, new, caret, false);
        places.len()
    }

    /// Makes an address that was just written lead to what it says. A space or Enter follows it.
    pub fn notice_address(&mut self) {
        let Spot { para: i, at } = self.caret;
        let para = &self.all[i];
        let start = para.text[..at].rfind(char::is_whitespace).map_or(0, |space| space + para.text[space..].chars().next().map_or(1, char::len_utf8));
        let word = para.text[start..at].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '"']);
        let is_address = ["http://", "https://", "www."].iter().any(|begin| word.len() > begin.len() + 3 && word.to_lowercase().starts_with(begin));
        if !is_address || para.run_from(start).is_some_and(|(_, run)| run.look.link.is_some()) {
            return;
        }
        let (link, end) = (if word.starts_with("www.") { format!("https://{word}") } else { word.to_string() }, start + word.len());
        let (caret, next) = (self.caret, self.next.take());
        self.choose(Spot::new(i, start), Spot::new(i, end));
        self.change(|look| look.link = Some(link.clone()));
        self.go(caret, false);
        self.next = next;
    }
}

fn unlisted(form: &mut Form) {
    (form.mark, form.left, form.first) = (Mark::None, 0, 0);
}

pub fn list(form: &mut Form, mark: Mark) {
    match mark {
        Mark::None => unlisted(form),
        mark => (form.mark, form.left, form.first) = (mark, form.left.max(STEP), -STEP / 2),
    }
}

pub fn indent(form: &mut Form, is_more: bool) {
    form.left = (form.left + if is_more { STEP } else { -STEP }).max(0);
    form.first = form.first.max(-form.left);
}

/// Letters that belong together in a word.
fn sort(c: char) -> u8 {
    match c {
        _ if c.is_whitespace() => 0,
        _ if c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}' | '_') || (c as u32 >= 0x300 && !c.is_ascii_punctuation() && !(0x2000..0x3000).contains(&(c as u32))) => 1,
        _ => 2,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::model::Count;

    pub fn paper(text: &str) -> Paper {
        Paper::new(&crate::file::plain(text))
    }

    fn all(paper: &Paper) -> String {
        paper.text_between(Spot::default(), paper.end())
    }

    fn numbers(paper: &Paper) -> Vec<i32> {
        paper.all.iter().map(|para| if let Mark::Number(_, number, _) = para.form.mark { number } else { 0 }).collect()
    }

    #[test]
    fn what_is_read_is_written_again() {
        let document = crate::rtf::tests::everything();
        let paper = Paper::new(&document);
        let again = Paper::new(&paper.document(document.sheet)).document(document.sheet);
        assert_eq!(paper.document(document.sheet), again);
        let pieces = |document: &Document| format!("{:?}", document.blocks.iter().filter(|block| matches!(block, Block::Table(_))).collect::<Vec<_>>());
        assert_eq!(pieces(&document), pieces(&again));
    }

    #[test]
    fn letters_are_counted_and_found_again() {
        let paper = paper("Grüße\n\nzwei 👍 Daumen");
        assert_eq!(paper.length(), all(&paper).chars().count());
        for number in 0..=paper.length() as i32 {
            assert_eq!(paper.number_of(paper.spot_of(number)), number);
        }
        assert_eq!(paper.spot_of(6), Spot::new(1, 0));
        assert_eq!(paper.spot_of(999), paper.end());
    }

    #[test]
    fn typing_goes_back_word_by_word() {
        let mut paper = paper("");
        "one two".chars().for_each(|c| paper.write(&c.to_string(), true));
        paper.begin_line();
        paper.write("x", true);
        assert_eq!(all(&paper), "one two\nx");
        for left in ["one two\n", "one two", "one ", ""] {
            paper.undo(false);
            assert_eq!(all(&paper), left);
        }
        assert_eq!(paper.can_undo(), (false, true));
        (0..4).for_each(|_| paper.undo(true));
        assert_eq!((all(&paper).as_str(), paper.caret), ("one two\nx", Spot::new(1, 1)));
    }

    #[test]
    fn a_look_only_changes_what_is_chosen() {
        let mut paper = paper("one two three");
        paper.choose(Spot::new(0, 4), Spot::new(0, 7));
        paper.change(|look| look.bold = true);
        assert_eq!(paper.all[0].runs.iter().map(|run| (run.end, run.look.bold)).collect::<Vec<_>>(), [(4, false), (7, true), (13, false)]);
        assert_eq!(paper.chosen(), (Spot::new(0, 4), Spot::new(0, 7)), "it stays chosen");
        paper.go(Spot::new(0, 7), false);
        assert!(paper.look().bold);
        paper.change(|look| look.bold = false);
        paper.write("!", true);
        assert_eq!(paper.all[0].runs.iter().map(|run| (run.end, run.look.bold)).collect::<Vec<_>>(), [(4, false), (7, true), (14, false)]);
    }

    #[test]
    fn lists_count_on() {
        let mut paper = paper("a\nb\nc\nafter");
        paper.choose(Spot::default(), Spot::new(2, 1));
        paper.set(|form, i| list(form, Mark::Number(Count::Digits, i as i32 + 1, '.')));
        assert_eq!(numbers(&paper), [1, 2, 3, 0]);
        paper.go(Spot::new(0, 1), false);
        paper.begin_line();
        assert_eq!(numbers(&paper), [1, 2, 3, 4, 0]);
        paper.begin_line();
        assert_eq!(numbers(&paper), [1, 0, 3, 4, 0], "nothing in it, so the list ends there");
        paper.undo(false);
        paper.undo(false);
        assert_eq!(numbers(&paper), [1, 2, 3, 0]);
        paper.erase(Spot::new(0, 0), Spot::new(1, 0));
        assert_eq!((numbers(&paper), all(&paper)), (vec![1, 2, 0], "b\nc\nafter".into()));
        paper.go(Spot::new(1, 0), false);
        paper.take_away(true, false);
        assert_eq!((numbers(&paper), all(&paper)), (vec![1, 0, 0], "b\nc\nafter".into()), "first the number goes, and then the line");
    }

    fn with_table() -> Paper {
        let cell = |text: &str| Cell { w: 2000, has_frame: true, lines: vec![Line { pieces: vec![Piece::Text(text.into(), Look::default())], ..Line::default() }], ..Cell::default() };
        let row = |a: &str, b: &str| Row { left: 0, cells: vec![cell(a), cell(b)] };
        let mut paper = paper("before\nafter");
        paper.go(Spot::new(0, 6), false);
        paper.insert(&Document { blocks: vec![Block::Table(vec![row("a", "b"), row("c", "d")]), Block::Line(Line::default())], ..Document::default() });
        paper
    }

    #[test]
    fn cells_are_emptied_and_tables_removed() {
        let mut paper = with_table();
        assert_eq!(all(&paper), "before\na\nb\nc\nd\n\nafter");
        assert_eq!(paper.first_cell(), Some(Spot::new(1, 0)));
        paper.go(Spot::new(1, 0), false);
        assert_eq!((paper.next_cell(false), paper.next_cell(true)), (Some(Spot::new(2, 0)), None));
        paper.take_away(true, false);
        assert_eq!(all(&paper), "before\na\nb\nc\nd\n\nafter", "a cell stays where it is");
        paper.erase(Spot::new(1, 0), Spot::new(3, 1));
        assert_eq!(all(&paper), "before\n\n\n\nd\n\nafter");
        paper.undo(false);
        paper.erase(Spot::new(0, 3), Spot::new(6, 2));
        assert_eq!(all(&paper), "befter");
        paper.undo(false);
        paper.erase(Spot::new(0, 3), Spot::new(3, 1));
        assert_eq!(all(&paper), "bef\n\n\n\nd\n\nafter");
    }

    #[test]
    fn a_part_is_put_in_where_the_caret_is() {
        let mut paper = with_table();
        paper.choose(Spot::new(0, 3), Spot::new(1, 1));
        let part = paper.chosen_part();
        assert_eq!(part.blocks.len(), 2);
        let mut other = self::paper("one two");
        other.go(Spot::new(0, 3), false);
        other.insert(&Document { blocks: vec![Block::Line(Line { pieces: vec![Piece::Text("!".into(), Look { bold: true, ..Look::default() })], ..Line::default() })], ..Document::default() });
        assert_eq!((all(&other).as_str(), other.caret), ("one! two", Spot::new(0, 4)));
        other.insert(&part);
        assert_eq!(all(&other), "one!ore\na\n\n two");
        assert!(other.all[1].cell.is_some() && other.all[3].cell.is_none());
    }

    #[test]
    fn words_and_places_are_found() {
        let mut paper = paper("The cat's hat. The HAT");
        let at = |at: usize| Spot::new(0, at);
        assert_eq!(paper.word_at(at(6)), (at(4), at(9)));
        assert_eq!((paper.next_word(at(0), false), paper.next_word(at(4), false), paper.next_word(at(10), false)), (at(4), at(10), at(13)));
        assert_eq!((paper.next_word(at(13), true), paper.next_word(at(6), true)), (at(10), at(4)));
        assert_eq!(paper.places_of("hat", false), [(at(10), at(13)), (at(19), at(22))]);
        assert_eq!(paper.places_of("hat", true).len(), 1);
        assert_eq!(paper.replace_all("hat", "coat", false), 2);
        assert_eq!(all(&paper), "The cat's coat. The coat");
        paper.undo(false);
        assert_eq!(all(&paper), "The cat's hat. The HAT");
    }

    #[test]
    fn an_address_leads_somewhere() {
        let mut paper = paper("");
        paper.write("see www.example.org/a.", true);
        paper.notice_address();
        paper.write(" x", true);
        let links: Vec<_> = paper.all[0].starts().map(|(start, run)| (&paper.all[0].text[start..run.end], run.look.link.as_deref())).collect();
        assert_eq!(links, [("see ", None), ("www.example.org/a", Some("https://www.example.org/a")), (". x", None)]);
    }
}
