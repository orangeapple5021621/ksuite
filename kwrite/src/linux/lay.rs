//! Where every letter stands. All lengths are in twentieths of a point, as on paper, whatever the zoom.

use super::text::{Frame, Paper, Para, Run, Spot};
use crate::model::{Form, Gap, Look, Mark, Sheet, Side, INCH};
use kit::glyphs::{self, About, Face};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// The room at the left and right in a cell.
const CELL: f32 = 108.0;
/// Where tabs stop if nothing was said.
const TAB: f32 = INCH as f32 / 2.0;
/// How large raised and lowered letters are, and how far they go up or down, in parts of their size.
const RAISED: (f32, f32, f32) = (0.65, 0.35, -0.14);

/// A part of a row: letters that look the same, or a picture.
#[derive(Debug, Default)]
pub struct Part {
    pub x: f32,
    pub w: f32,
    pub from: usize,
    pub to: usize,
    pub run: usize,
    /// How far it is above the line that the row stands on.
    pub up: f32,
    /// Everywhere a caret may stand in it, and how far right that is.
    pub stops: Vec<(usize, f32)>,
}

#[derive(Debug, Default)]
pub struct Line {
    /// From the top of its paragraph.
    pub top: f32,
    pub high: f32,
    /// How far down its letters stand.
    pub base: f32,
    pub from: usize,
    pub to: usize,
    pub parts: Vec<Part>,
    /// Where it begins, even if nothing stands in it.
    pub left: f32,
    pub ends_page: bool,
}

/// A paragraph as it is laid out for one width.
#[derive(Debug, Default)]
pub struct Laid {
    wide: f32,
    pub lines: Vec<Line>,
    pub high: f32,
    /// What stands in front of it in a list, and where.
    pub mark: Option<(String, f32)>,
}

pub fn size_of(look: &Look) -> f32 {
    let size = look.size.max(1) as f32 * 10.0;
    if look.raised == 0 { size } else { size * RAISED.0 }
}

pub fn face(look: &Look, size: f32) -> Face<'_> {
    Face { family: known(&look.font), size, weight: if look.bold { 700 } else { 400 }, is_slanted: look.italic }
}

/// The font itself, or one whose letters are as wide. Otherwise one of its kind.
pub fn known(name: &str) -> &'static str {
    const ALIKE: [(&str, &[&str]); 14] = [
        ("Calibri", &["Carlito"]),
        ("Cambria", &["Caladea"]),
        ("Arial", &["Liberation Sans", "Arimo", "Nimbus Sans", "FreeSans"]),
        ("Helvetica", &["Nimbus Sans", "Liberation Sans", "Arimo"]),
        ("Times New Roman", &["Liberation Serif", "Tinos", "Nimbus Roman", "FreeSerif"]),
        ("Times", &["Nimbus Roman", "Liberation Serif", "Tinos"]),
        ("Courier New", &["Liberation Mono", "Cousine", "Nimbus Mono PS", "FreeMono"]),
        ("Courier", &["Nimbus Mono PS", "Liberation Mono", "Cousine"]),
        ("Georgia", &["Gelasio"]),
        ("Segoe UI", &["Selawik", "Open Sans"]),
        ("Verdana", &["DejaVu Sans"]),
        ("Symbol", &["Standard Symbols PS", "DejaVu Sans"]),
        ("Consolas", &["Inconsolata"]),
        ("Comic Sans MS", &["Comic Neue", "Comic Relief"]),
    ];
    const SERIF: [&str; 6] = ["Liberation Serif", "Tinos", "Noto Serif", "DejaVu Serif", "FreeSerif", "Nimbus Roman"];
    thread_local! {
        static KNOWN: RefCell<HashMap<String, &'static str>> = RefCell::default();
        static ALL: Vec<&'static str> = kit::text::families().into_iter().map(|name| &*name.leak()).collect();
    }
    if let Some(known) = KNOWN.with_borrow(|known| known.get(name).copied()) {
        return known;
    }
    let found = ALL.with(|all| {
        let there = |wanted: &str| all.iter().copied().find(|own| own.eq_ignore_ascii_case(wanted));
        let alike = ALIKE.iter().filter(|(own, _)| own.eq_ignore_ascii_case(name)).flat_map(|(_, others)| others.iter());
        let lower = name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
        there(name).or_else(|| alike.copied().find_map(there)).unwrap_or_else(|| {
            if has(&["mono", "courier", "consol", "code"]) {
                kit::text::fixed_font()
            } else if has(&["times", "roman", "serif", "garamond", "palatino", "book", "cambria", "georgia", "minion"]) && !has(&["sans"]) {
                SERIF.iter().copied().find_map(there).unwrap_or_else(kit::text::usual_font)
            } else {
                kit::text::usual_font()
            }
        })
    });
    KNOWN.with_borrow_mut(|known| known.insert(name.into(), found));
    found
}

/// What a font says about its letters, for letters of the size 1000.
fn about(look: &Look) -> About {
    const PLAIN: About = About { up: 900.0, down: 250.0, gap: 0.0, advance: 500.0, under: 120.0, strike: -300.0, line: 60.0 };
    thread_local!(static KNOWN: RefCell<HashMap<(&'static str, bool, bool), About>> = RefCell::default());
    let key = (known(&look.font), look.bold, look.italic);
    if let Some(about) = KNOWN.with_borrow(|known| known.get(&key).copied()) {
        return about;
    }
    let about = glyphs::about(face(look, 1000.0)).unwrap_or(PLAIN);
    KNOWN.with_borrow_mut(|known| known.insert(key, about));
    about
}

/// How thick the line under letters is, and how far down, and the same for the one through them.
pub fn strokes(look: &Look) -> ((f32, f32), (f32, f32)) {
    let (about, by) = (about(look), size_of(look) / 1000.0);
    let thick = (about.line * by).max(10.0);
    ((about.under.max(60.0) * by, thick), (about.strike * by, thick))
}

/// How high letters go, and how deep.
fn reach(look: &Look) -> (f32, f32) {
    let (about, size) = (about(look), look.size.max(1) as f32 / 100.0);
    ((about.up + about.gap.max(0.0)) * size, about.down.max(0.0) * size)
}

/// What can't be divided: a letter with its accents, a tab, or a picture.
struct Bit {
    from: usize,
    to: usize,
    w: f32,
    run: usize,
}

fn is_from_the_right(text: &str) -> bool {
    text.chars().any(|c| matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC))
}

fn bits_of(para: &Para) -> Vec<Bit> {
    let mut bits = Vec::with_capacity(para.text.len());
    for (number, (start, run)) in para.starts().enumerate() {
        let text = &para.text[start..run.end];
        if run.look.hidden {
            bits.push(Bit { from: start, to: run.end, w: 0.0, run: number });
            continue;
        }
        if let Some(picture) = &run.picture {
            bits.push(Bit { from: start, to: run.end, w: picture.w as f32, run: number });
            continue;
        }
        let mut at = start;
        // Fonts only know what stands between tabs and new rows.
        for part in text.split_inclusive(is_order) {
            let letters = part.trim_end_matches(is_order);
            add_letters(&mut bits, letters, at, number, &run.look);
            at += part.len();
            if letters.len() < part.len() {
                bits.push(Bit { from: at - (part.len() - letters.len()), to: at, w: 0.0, run: number });
            }
        }
    }
    bits
}

pub fn is_order(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

fn add_letters(bits: &mut Vec<Bit>, text: &str, start: usize, run: usize, look: &Look) {
    let mut letters = glyphs::set(text, face(look, size_of(look)));
    letters.sort_by_key(|letter| letter.from);
    let mut end = start;
    for letter in letters {
        // Accents are drawn over the letter before.
        if start + letter.from < end {
            if let Some(last) = bits.last_mut() {
                (last.w, last.to) = (last.w + letter.w, last.to.max(start + letter.to));
                end = last.to;
            }
            continue;
        }
        bits.push(Bit { from: end, to: start + letter.to, w: letter.w, run });
        end = start + letter.to;
    }
    if end < start + text.len() {
        bits.push(Bit { from: end, to: start + text.len(), w: 0.0, run });
    }
}

/// How far a tab goes, and how wide what follows it may be taken into account.
fn tab_width(form: &Form, x: f32, follows: f32) -> f32 {
    let stop = form.tabs.iter().find(|(_, at)| *at as f32 > x + 1.0);
    let hanging = (form.first < 0 && form.left as f32 > x + 1.0).then_some((Side::Left, form.left));
    let stop = match (stop, hanging) {
        (Some(stop), Some(own)) if own.1 < stop.1 => own,
        (Some(stop), _) => *stop,
        (None, Some(own)) => own,
        (None, None) => return ((x / TAB + 0.01).floor() + 1.0) * TAB - x,
    };
    let room = stop.1 as f32 - x;
    match stop.0 {
        Side::Left | Side::Both => room,
        Side::Right => (room - follows).max(0.0),
        Side::Centre => (room - follows / 2.0).max(0.0),
    }
}

pub fn mark_of(form: &Form) -> Option<String> {
    match form.mark {
        Mark::None => None,
        Mark::Dot => Some("\u{2022}".into()),
        Mark::Number(count, number, sign) => Some(format!("{}{}", count.write(number), if sign == '\0' { String::new() } else { sign.to_string() })),
    }
}

/// Breaks a paragraph into rows that are at most `wide`.
pub fn lay(para: &Para, wide: f32) -> Rc<Laid> {
    if let Some(laid) = para.laid.borrow().as_ref().filter(|laid| laid.wide == wide) {
        return laid.clone();
    }
    let laid = Rc::new(laid_out(para, wide));
    para.laid.replace(Some(laid.clone()));
    laid
}

fn laid_out(para: &Para, wide: f32) -> Laid {
    let (form, text, bits) = (&para.form, &para.text, bits_of(para));
    let (left, right) = (form.left as f32, (wide - form.right as f32).max(form.left as f32 + 200.0));
    let breaks: Vec<usize> = unicode_linebreak::linebreaks(text).map(|(at, _)| at).collect();
    let mut laid = Laid { wide, high: form.before.max(0) as f32, ..Laid::default() };
    let mut first_left = (form.left + form.first) as f32;
    if let Some(mark) = mark_of(form) {
        let look = para.runs.first().map_or(&para.bare, |run| &run.look);
        let long: f32 = glyphs::set(&mark, face(look, size_of(look))).iter().map(|letter| letter.w).sum();
        laid.mark = Some((mark, first_left.max(0.0)));
        first_left = if form.first < 0 && first_left + long < left { left } else { first_left.max(0.0) + long + 120.0 };
    }
    let mut at = 0;
    loop {
        let begin = if laid.lines.is_empty() { first_left } else { left };
        let (end, xs, ends_page) = row_of(form, text, &bits, at, begin, right, &breaks);
        let is_last = end >= bits.len();
        let mut line = Line { top: laid.high, from: bits.get(at).map_or(text.len(), |bit| bit.from), to: bits.get(end).map_or(text.len(), |bit| bit.from), left: begin, ends_page, ..Line::default() };
        fill(&mut line, para, &bits[at..end], &xs, right, is_last);
        laid.high += line.high;
        let ends_with_row = text[..line.to].ends_with(['\n', '\u{C}']) && line.to > line.from;
        laid.lines.push(line);
        at = end;
        if is_last {
            // What ends with a new row has an empty one behind it.
            if ends_with_row {
                let mut line = Line { top: laid.high, from: text.len(), to: text.len(), left, ..Line::default() };
                fill(&mut line, para, &[], &[], right, true);
                laid.high += line.high;
                laid.lines.push(line);
            }
            break;
        }
    }
    laid.high += form.after.max(0) as f32;
    laid
}

/// How many bits fit into a row, and where each of them begins and the last one ends.
fn row_of(form: &Form, text: &str, bits: &[Bit], start: usize, begin: f32, right: f32, breaks: &[usize]) -> (usize, Vec<f32>, bool) {
    let (mut x, mut xs, mut last_break) = (begin, Vec::new(), None);
    let mut next_break = breaks.partition_point(|at| *at <= bits.get(start).map_or(0, |bit| bit.from));
    for (i, bit) in bits.iter().enumerate().skip(start) {
        while breaks.get(next_break).is_some_and(|at| *at < bit.from) {
            next_break += 1;
        }
        if i > start && breaks.get(next_break) == Some(&bit.from) {
            last_break = Some(i);
        }
        let sign = &text[bit.from..bit.to];
        let w = if sign == "\t" {
            let rest = bits[i + 1..].iter().take_while(|bit| !matches!(&text[bit.from..bit.to], "\t" | "\n" | "\u{C}"));
            tab_width(form, x, rest.map(|bit| bit.w).sum())
        } else {
            bit.w
        };
        let is_space = sign.chars().all(|c| c == ' ' || c == '\n' || c == '\u{C}');
        if x + w > right + 0.5 && !is_space && i > start {
            let end = last_break.unwrap_or(i);
            xs.push(x);
            xs.truncate(end - start + 1);
            return (end, xs, false);
        }
        xs.push(x);
        x += w;
        if sign.ends_with(['\n', '\u{C}']) {
            xs.push(x);
            return (i + 1, xs, sign.ends_with('\u{C}'));
        }
    }
    xs.push(x);
    (bits.len(), xs, false)
}

/// Puts the bits of a row side by side, and says how high it is.
fn fill(line: &mut Line, para: &Para, bits: &[Bit], xs: &[f32], right: f32, is_last: bool) {
    let text = &para.text;
    let is_space = |bit: &Bit| text[bit.from..bit.to].chars().all(char::is_whitespace);
    let shown = bits.iter().rposition(|bit| !is_space(bit)).map_or(0, |last| last + 1);
    let end = |i: usize| if text[bits[i].from..bits[i].to] == *"\t" { xs[i + 1] } else { xs[i] + bits[i].w };
    let room = right - if shown > 0 { end(shown - 1) } else { line.left };
    let last_tab = bits[..shown].iter().rposition(|bit| text[bit.from..bit.to] == *"\t").map_or(0, |tab| tab + 1);
    let spaces = bits[last_tab..shown].iter().filter(|bit| text[bit.from..bit.to] == *" ").count();
    let (mut shift, mut more) = (0.0, 0.0);
    match para.form.side {
        Side::Centre => shift = room / 2.0,
        Side::Right => shift = room,
        Side::Both if !is_last && spaces > 0 && !text[..line.to].ends_with('\n') => more = room.max(0.0) / spaces as f32,
        _ => {}
    }
    line.left += shift;
    let mut moved = shift;
    for (i, bit) in bits.iter().enumerate() {
        let (x, sign) = (xs[i] + moved, &text[bit.from..bit.to]);
        let is_stretched = more > 0.0 && (last_tab..shown).contains(&i) && sign == " ";
        let w = end(i) - xs[i] + if is_stretched { more } else { 0.0 };
        if is_stretched {
            moved += more;
        }
        let is_alone = sign == "\t" || para.runs[bit.run].picture.is_some() || (more > 0.0 && sign == " ");
        match line.parts.last_mut() {
            Some(last) if last.run == bit.run && !is_alone && !is_alone_part(text, last, more) => {
                (last.to, last.w) = (bit.to, x + w - last.x);
                last.stops.push((bit.to, x + w));
            }
            _ => line.parts.push(Part { x, w, from: bit.from, to: bit.to, run: bit.run, up: raised(&para.runs[bit.run]), stops: vec![(bit.from, x), (bit.to, x + w)] }),
        }
    }
    line.parts.iter_mut().for_each(|part| turn(part, para));
    height(line, para);
}

fn is_alone_part(text: &str, part: &Part, more: f32) -> bool {
    let text = &text[part.from..part.to];
    text == "\t" || text == "\u{FFFC}" || (more > 0.0 && text == " ")
}

fn raised(run: &Run) -> f32 {
    let size = run.look.size as f32 * 10.0;
    match run.look.raised {
        0 => 0.0,
        up if up > 0 => size * RAISED.1,
        _ => size * RAISED.2,
    }
}

/// Letters that are written from the right have their places the other way round.
fn turn(part: &mut Part, para: &Para) {
    let (text, run) = (&para.text[part.from..part.to], &para.runs[part.run]);
    if !is_from_the_right(text) {
        return;
    }
    let letters = glyphs::set(text, face(&run.look, size_of(&run.look)));
    let is_right = |at: usize| text[at..].chars().next().is_some_and(|c| is_from_the_right(c.encode_utf8(&mut [0; 4])));
    for letter in &letters {
        for (at, x) in part.stops.iter_mut().filter(|(at, _)| (part.from + letter.from..part.from + letter.to).contains(at)) {
            *x = part.x + letter.x + if is_right(*at - part.from) { letter.w } else { 0.0 };
        }
    }
    if let (Some(last), Some(letter)) = (part.stops.last_mut(), letters.iter().max_by_key(|letter| letter.from)) {
        last.1 = part.x + letter.x + if is_right(letter.from) { 0.0 } else { letter.w };
    }
}

fn height(line: &mut Line, para: &Para) {
    let (mut up, mut down) = (0f32, 0f32);
    for part in &line.parts {
        let run = &para.runs[part.run];
        let (high, deep) = run.picture.as_ref().map_or_else(|| reach(&run.look), |picture| (picture.h as f32, 0.0));
        (up, down) = (up.max(high), down.max(deep));
    }
    if line.parts.is_empty() {
        (up, down) = reach(&para.look_at(line.from));
    }
    let own = up + down;
    line.high = match para.form.gap {
        None => own,
        Some(Gap::Times(part)) => own * part.max(1) as f32 / 240.0,
        Some(Gap::Exactly(high)) => high.max(1) as f32,
        Some(Gap::AtLeast(high)) => own.max(high as f32),
    };
    line.base = line.high - down - if line.high < own { (line.high - own) * 0.2 } else { 0.0 };
}

/// Where a paragraph lies on the long sheet that the window shows.
#[derive(Clone, Debug)]
pub struct Put {
    pub x: f32,
    pub y: f32,
    pub laid: Rc<Laid>,
}

/// The ground and the frame of a cell.
pub struct Ground {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub frame: Frame,
    /// The cell below is one with it.
    pub is_open: bool,
}

/// A paragraph alone, or a row of a table, which pages do not divide.
pub struct Block {
    pub paras: Range<usize>,
    pub y: f32,
    pub high: f32,
    pub grounds: Vec<Ground>,
}

#[derive(Default)]
pub struct Whole {
    pub puts: Vec<Put>,
    pub blocks: Vec<Block>,
    pub high: f32,
}

pub fn whole(paper: &Paper, wide: f32) -> Whole {
    let mut whole = Whole { puts: Vec::with_capacity(paper.all.len()), ..Whole::default() };
    let mut at = 0;
    while at < paper.all.len() {
        let Some(table) = paper.all[at].cell.as_ref().map(|cell| cell.table) else {
            let laid = lay(&paper.all[at], wide);
            whole.blocks.push(Block { paras: at..at + 1, y: whole.high, high: laid.high, grounds: Vec::new() });
            whole.puts.push(Put { x: 0.0, y: whole.high, laid: laid.clone() });
            whole.high += laid.high;
            at += 1;
            continue;
        };
        let end = at + paper.all[at..].iter().take_while(|para| para.cell.as_ref().is_some_and(|cell| cell.table == table)).count();
        put_table(&mut whole, paper, at..end);
        at = end;
    }
    whole
}

/// The left end of a column and how wide it is.
fn column(cells: &[Frame], at: usize, left: i32) -> (f32, f32) {
    let before: i32 = cells.iter().take(at).map(|cell| cell.w.max(200)).sum();
    ((left + before) as f32, cells.get(at).map_or(200, |cell| cell.w.max(200)) as f32)
}

/// Whether a cell is one with that below it.
fn goes_on(paper: &Paper, rows: &[Range<usize>], row: usize, at: usize) -> bool {
    let shape = |row: usize| rows.get(row).and_then(|row| paper.all[row.start].cell.as_ref()).map(|cell| &cell.shape);
    let (Some(own), Some(below)) = (shape(row), shape(row + 1)) else { return false };
    let left = column(&own.cells, at, own.left).0;
    let is_one = own.cells[at].begins || own.cells[at].goes_on;
    is_one && (0..below.cells.len()).any(|other| below.cells[other].goes_on && (column(&below.cells, other, below.left).0 - left).abs() < 20.0)
}

fn put_table(whole: &mut Whole, paper: &Paper, range: Range<usize>) {
    let row_of = |i: usize| paper.all[i].cell.as_ref().map_or(0, |cell| cell.row);
    let mut rows: Vec<Range<usize>> = Vec::new();
    for i in range {
        match rows.last_mut() {
            Some(last) if row_of(last.start) == row_of(i) => last.end = i + 1,
            _ => rows.push(i..i + 1),
        }
    }
    // First how high each row is. A cell that goes on below leaves what it lacks to the last of its rows.
    let mut highs = vec![0f32; rows.len()];
    let mut owed: HashMap<i64, f32> = HashMap::new();
    for (number, row) in rows.iter().enumerate() {
        let Some(shape) = paper.all[row.start].cell.as_ref().map(|cell| cell.shape.clone()) else { continue };
        let mut inside = vec![0f32; shape.cells.len()];
        for para in &paper.all[row.clone()] {
            let at = para.cell.as_ref().map_or(0, |cell| cell.column);
            let (_, w) = column(&shape.cells, at, shape.left);
            if let Some(high) = inside.get_mut(at) {
                *high += lay(para, (w - CELL * 2.0).max(200.0)).high;
            }
        }
        let mut high = 0f32;
        for (at, cell) in shape.cells.iter().enumerate() {
            let left = column(&shape.cells, at, shape.left).0;
            let need = if cell.goes_on { owed.remove(&(left as i64)).unwrap_or(0.0) } else { inside[at] };
            if goes_on(paper, &rows, number, at) { _ = owed.insert(left as i64, need) } else { high = high.max(need) }
        }
        highs[number] = high.max(if inside.iter().any(|high| *high > 0.0) { 200.0 } else { 0.0 });
        let paid = highs[number];
        owed.values_mut().for_each(|left| *left = (*left - paid).max(0.0));
    }
    for (number, row) in rows.iter().enumerate() {
        let Some(shape) = paper.all[row.start].cell.as_ref().map(|cell| cell.shape.clone()) else { continue };
        let (top, high) = (whole.high, highs[number]);
        let grounds = shape.cells.iter().enumerate().map(|(at, frame)| {
            let (x, w) = column(&shape.cells, at, shape.left);
            Ground { x, y: top, w, h: high, frame: *frame, is_open: goes_on(paper, &rows, number, at) }
        }).collect();
        let mut downs = vec![top; shape.cells.len()];
        for para in &paper.all[row.clone()] {
            let at = para.cell.as_ref().map_or(0, |cell| cell.column).min(shape.cells.len() - 1);
            let (x, w) = column(&shape.cells, at, shape.left);
            let laid = lay(para, (w - CELL * 2.0).max(200.0));
            whole.puts.push(Put { x: x + CELL, y: downs[at], laid: laid.clone() });
            downs[at] += laid.high;
        }
        whole.blocks.push(Block { paras: row.clone(), y: top, high, grounds });
        whole.high += high;
    }
}

impl Laid {
    /// The row that a place is in. The end of one is the beginning of the next, unless the caret leans back.
    pub fn line_at(&self, at: usize, leans_back: bool) -> usize {
        let last = self.lines.iter().rposition(|line| line.from <= at).unwrap_or(0);
        if leans_back && last > 0 && self.lines[last].from == at { last - 1 } else { last }
    }
}

impl Line {
    /// How far right a place in it is.
    pub fn x_of(&self, at: usize) -> f32 {
        let stops = || self.parts.iter().flat_map(|part| &part.stops);
        stops().find(|(stop, _)| *stop >= at).or(stops().last()).map_or(self.left, |(_, x)| *x)
    }

    /// The place nearest to `x`, and whether it is the end of a row that goes on below.
    pub fn at(&self, x: f32, text: &str) -> usize {
        let nearest = self.parts.iter().flat_map(|part| &part.stops).min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()));
        let at = nearest.map_or(self.from, |(at, _)| *at);
        // Behind a new row is the next one.
        if at == self.to && at > self.from && text[..at].ends_with(['\n', '\u{C}']) { at - 1 } else { at }
    }
}

impl Whole {
    /// Where the caret stands: left end, top, and how high it is.
    pub fn caret(&self, spot: Spot, leans_back: bool) -> (f32, f32, f32) {
        let Some(put) = self.puts.get(spot.para) else { return (0.0, 0.0, 240.0) };
        let line = &put.laid.lines[put.laid.line_at(spot.at, leans_back)];
        (put.x + line.x_of(spot.at), put.y + line.top, line.high)
    }

    /// The place nearest to a point, and whether the caret then leans back.
    pub fn spot_at(&self, paper: &Paper, x: f32, y: f32) -> (Spot, bool) {
        let block = self.blocks.partition_point(|block| block.y + block.high <= y).min(self.blocks.len() - 1);
        let block = &self.blocks[block];
        let column = block.grounds.iter().rposition(|ground| ground.x <= x).unwrap_or(0);
        let inside = |i: &usize| paper.all[*i].cell.as_ref().is_none_or(|cell| cell.column == column);
        let mut paras: Vec<usize> = block.paras.clone().filter(inside).collect();
        if paras.is_empty() {
            paras = block.paras.clone().collect();
        }
        let para = paras.iter().copied().find(|i| y < self.puts[*i].y + self.puts[*i].laid.high).or(paras.last().copied()).unwrap_or(0);
        let put = &self.puts[para];
        let lines = &put.laid.lines;
        let line = lines.iter().position(|line| y < put.y + line.top + line.high).unwrap_or(lines.len() - 1);
        self.on_line(paper, para, line, x)
    }

    fn on_line(&self, paper: &Paper, para: usize, line: usize, x: f32) -> (Spot, bool) {
        let (put, text) = (&self.puts[para], &paper.all[para].text);
        let own = &put.laid.lines[line];
        let at = own.at(x - put.x, text);
        (Spot::new(para, at), at == own.to && at > own.from && line + 1 < put.laid.lines.len())
    }

    /// The place above or below the caret, as far right as `x`.
    pub fn beside(&self, paper: &Paper, spot: Spot, leans_back: bool, x: f32, is_up: bool) -> Option<(Spot, bool)> {
        let put = &self.puts[spot.para];
        let line = put.laid.line_at(spot.at, leans_back);
        if if is_up { line > 0 } else { line + 1 < put.laid.lines.len() } {
            return Some(self.on_line(paper, spot.para, if is_up { line - 1 } else { line + 1 }, x));
        }
        let cell = &paper.all[spot.para].cell;
        let next = if is_up { spot.para.checked_sub(1)? } else { spot.para + 1 };
        let is_next_to = paper.all.get(next)?.cell == *cell;
        let para = if is_next_to {
            next
        } else {
            let own = self.blocks.iter().position(|block| block.paras.contains(&spot.para))?;
            let block = self.blocks.get(if is_up { own.checked_sub(1)? } else { own + 1 })?;
            let column = block.grounds.iter().rposition(|ground| ground.x <= x).unwrap_or(0);
            let mut inside = block.paras.clone().filter(|i| paper.all[*i].cell.as_ref().is_none_or(|cell| cell.column == column));
            if is_up { inside.next_back() } else { inside.next() }.unwrap_or(block.paras.start)
        };
        let lines = self.puts[para].laid.lines.len();
        Some(self.on_line(paper, para, if is_up { lines - 1 } else { 0 }, x))
    }
}

/// What stands on one page: for each block, which rows of it, and how far down it begins there.
pub struct Page {
    pub blocks: Vec<(usize, Range<usize>, f32)>,
    /// The first place on it.
    pub from: Spot,
}

/// Divides everything into pages.
pub fn pages(paper: &Paper, whole: &Whole, sheet: &Sheet) -> Vec<Page> {
    let room = (sheet.h - sheet.top - sheet.bottom).max(INCH) as f32;
    let mut pages = vec![Page { blocks: Vec::new(), from: Spot::default() }];
    let mut down = 0f32;
    let turn = |pages: &mut Vec<Page>, from: Spot| pages.push(Page { blocks: Vec::new(), from });
    for (number, block) in whole.blocks.iter().enumerate() {
        let first = block.paras.start;
        if paper.all[first].form.new_page && down > 0.0 {
            turn(&mut pages, Spot::new(first, 0));
            down = 0.0;
        }
        if !block.grounds.is_empty() {
            if down + block.high > room + 1.0 && down > 0.0 {
                turn(&mut pages, Spot::new(first, 0));
                down = 0.0;
            }
            pages.last_mut().into_iter().for_each(|page| page.blocks.push((number, 0..usize::MAX, down)));
            down += block.high;
            continue;
        }
        let lines = &whole.puts[first].laid.lines;
        let mut from = 0;
        // Where the paragraph would begin on this page, even if its first rows are on the one before.
        let mut top = down;
        for (i, line) in lines.iter().enumerate() {
            if top + line.top + line.high > room + 1.0 && top + line.top > 1.0 && (i > from || down > 0.0) {
                if i > from {
                    pages.last_mut().into_iter().for_each(|page| page.blocks.push((number, from..i, top)));
                }
                turn(&mut pages, Spot::new(first, line.from));
                (from, down, top) = (i, 0.0, -line.top);
            }
            if line.ends_page {
                pages.last_mut().into_iter().for_each(|page| page.blocks.push((number, from..i + 1, top)));
                turn(&mut pages, Spot::new(first, line.to));
                let next = lines.get(i + 1).map_or(line.top + line.high, |next| next.top);
                (from, down, top) = (i + 1, 0.0, -next);
            }
        }
        if from < lines.len() {
            pages.last_mut().into_iter().for_each(|page| page.blocks.push((number, from..lines.len(), top)));
            down = top + block.high;
        }
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::text::tests::paper;
    use crate::model::{self, Document, Piece, Row};

    const WIDE: f32 = 9000.0;

    fn words(count: usize) -> String {
        (0..count).map(|i| format!("word{i}")).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn rows_end_between_words() {
        let paper = paper(&words(60));
        let laid = lay(&paper.all[0], WIDE);
        assert!(laid.lines.len() > 2, "{}", laid.lines.len());
        for line in &laid.lines {
            assert!(paper.all[0].text[line.from..line.to].starts_with("word"));
            let last = line.parts.last().unwrap();
            assert!(last.x + last.w <= WIDE + 200.0, "only a space may stand out");
        }
        assert!(laid.lines.windows(2).all(|two| two[0].to == two[1].from && (two[0].top + two[0].high - two[1].top).abs() < 0.1));
        assert_eq!((laid.lines[0].from, laid.lines.last().unwrap().to), (0, paper.all[0].text.len()));
    }

    #[test]
    fn a_word_without_end_is_divided() {
        let paper = paper(&"x".repeat(400));
        let laid = lay(&paper.all[0], WIDE);
        assert!(laid.lines.len() > 1 && laid.lines.iter().all(|line| line.to > line.from && line.parts[0].w <= WIDE + 1.0));
    }

    #[test]
    fn both_sides_are_filled() {
        let mut paper = paper(&words(60));
        paper.all[0].form.side = Side::Both;
        let laid = lay(&paper.all[0], WIDE);
        let ends: Vec<f32> = laid.lines.iter().map(|line| {
            let text = paper.all[0].text[line.from..line.to].trim_end();
            line.x_of(line.from + text.len())
        }).collect();
        let (last, rest) = ends.split_last().unwrap();
        assert!(rest.iter().all(|end| (end - WIDE).abs() < 2.0), "{ends:?}");
        assert!(*last < WIDE);
    }

    #[test]
    fn tabs_stop_where_they_should() {
        let mut paper = paper("a\tb\tc\nright");
        paper.all[0].form.tabs = vec![(Side::Left, 3000), (Side::Right, 6000)];
        paper.all[1].form.side = Side::Right;
        let laid = lay(&paper.all[0], WIDE);
        let line = &laid.lines[0];
        assert!((line.x_of(2) - 3000.0).abs() < 1.0);
        assert!((line.x_of(5) - 6000.0).abs() < 1.0, "what follows ends there");
        assert!((lay(&paper.all[1], WIDE).lines[0].x_of(5) - WIDE).abs() < 1.0);
        let mut line = self::paper("sign:\t");
        line.all[0].form.tabs = vec![(Side::Right, 6000)];
        assert!((lay(&line.all[0], WIDE).lines[0].x_of(6) - 6000.0).abs() < 1.0, "nothing has to follow");
    }

    #[test]
    fn carets_are_found_where_they_are_shown() {
        let paper = paper(&format!("{}\n\nshort", words(40)));
        let whole = whole(&paper, WIDE);
        for spot in [Spot::new(0, 0), Spot::new(0, 7), Spot::new(0, paper.all[0].text.len()), Spot::new(1, 0), Spot::new(2, 3)] {
            let (x, y, high) = whole.caret(spot, false);
            assert_eq!(whole.spot_at(&paper, x + 1.0, y + high / 2.0).0, spot);
        }
        let below = whole.beside(&paper, Spot::new(0, 3), false, 300.0, false).unwrap().0;
        assert_eq!(whole.beside(&paper, below, false, 300.0, true).unwrap().0.para, 0);
        assert!(below.at > 20 && whole.beside(&paper, Spot::new(0, 3), false, 300.0, true).is_none());
        assert_eq!(whole.beside(&paper, Spot::new(2, 0), false, 0.0, true).unwrap().0, Spot::new(1, 0));
    }

    fn table(cells: [&[&str]; 2]) -> Document {
        let cell = |text: &str| model::Cell { w: 2000, has_frame: true, lines: vec![model::Line { pieces: vec![Piece::Text(text.into(), Look::default())], ..model::Line::default() }], ..model::Cell::default() };
        Document { blocks: vec![model::Block::Table(cells.iter().map(|row| Row { left: 0, cells: row.iter().map(|text| cell(text)).collect() }).collect())], ..Document::default() }
    }

    #[test]
    fn cells_lie_side_by_side() {
        let paper = Paper::new(&table([&["a", &words(12)], &["c", "d"]]));
        let whole = whole(&paper, WIDE);
        assert_eq!((whole.puts[0].y, whole.puts[1].y), (0.0, 0.0));
        assert!((whole.puts[1].x - whole.puts[0].x - 2000.0).abs() < 0.1 && whole.puts[2].y >= whole.puts[1].laid.high);
        assert_eq!(whole.spot_at(&paper, 2500.0, whole.puts[3].y + 50.0).0.para, 3);
        assert_eq!(whole.beside(&paper, Spot::new(0, 0), false, 200.0, false).unwrap().0.para, 2, "down in the same column");
    }

    #[test]
    fn everything_is_on_some_page_once() {
        let text: Vec<String> = (0..120).map(|i| words(i % 30 + 1)).collect();
        let mut paper = paper(&text.join("\n"));
        paper.all[40].form.new_page = true;
        let sheet = Sheet::default();
        let whole = whole(&paper, (sheet.w - sheet.left - sheet.right) as f32);
        let pages = pages(&paper, &whole, &sheet);
        assert!(pages.len() > 3 && pages.iter().any(|page| page.from == Spot::new(40, 0)));
        let mut lines = vec![0; paper.all.len()];
        for page in &pages {
            for (block, range, top) in &page.blocks {
                let laid = &whole.puts[*block].laid;
                assert_eq!(range.start, lines[*block]);
                lines[*block] = range.end;
                let (first, last) = (&laid.lines[range.start], &laid.lines[range.end - 1]);
                assert!(top + first.top > -1.0 && top + last.top + last.high <= (sheet.h - sheet.top - sheet.bottom) as f32 + 2.0);
            }
        }
        assert!(lines.iter().zip(&whole.puts).all(|(count, put)| *count == put.laid.lines.len()));
    }

    #[test]
    fn a_page_ends_where_it_was_asked_to() {
        let paper = paper("one\u{C}two");
        let whole = whole(&paper, WIDE);
        let pages = pages(&paper, &whole, &Sheet::default());
        assert_eq!(pages.iter().map(|page| page.from).collect::<Vec<_>>(), [Spot::new(0, 0), Spot::new(0, 4)]);
    }

    #[test]
    fn what_is_written_from_the_right_begins_there() {
        let paper = paper("\u{5E9}\u{5DC}\u{5D5}\u{5DD}");
        let line = &lay(&paper.all[0], WIDE).lines[0];
        assert!(line.x_of(0) > line.x_of(4) && line.x_of(4) > line.x_of(8));
    }
}
