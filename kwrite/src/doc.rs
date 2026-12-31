//! Word's files from 1997 to 2003. One stream has the letters, another says where each look begins and ends.

use crate::lists::{link_of, Counts, Level, Sign};
use crate::model::*;
use crate::picture;
use crate::store::Store;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;
use std::collections::HashMap;

/// A page of the lists that say which look letters have.
const PAGE: usize = 512;
/// Nobody asks for a style, a font or a list with this number.
const NONE: u16 = 0x0FFF;
/// No drawing of a document is larger.
const MOST: usize = 256 << 20;

/// Reads a document, or says why it cannot.
pub fn read(bytes: &[u8]) -> Result<Document, &'static str> {
    const NO_WORD: &str = "it is damaged, or not from Word";
    let store = Store::open(bytes).map_err(|_| NO_WORD)?;
    if store.read("EncryptedPackage").is_some() {
        return Err(HAS_PASSWORD);
    }
    let text = store.read("WordDocument").ok_or(NO_WORD)?;
    let flags = text.short(10).ok_or(NO_WORD)?;
    if flags & 0x100 != 0 {
        return Err(HAS_PASSWORD);
    }
    if text.short(2).unwrap_or(0) < 0xC1 {
        return before_1997(&text).ok_or(NO_WORD);
    }
    let table = store.read(if flags & 0x200 != 0 { "1Table" } else { "0Table" }).ok_or(NO_WORD)?;
    let data = store.read("Data").unwrap_or_default();
    Reader::new(&text, &table, &data).map(Reader::document).ok_or(NO_WORD)
}

const HAS_PASSWORD: &str = "it has a password, and only Word can take that off";

/// Numbers in a file. What is not there is none.
trait Numbers {
    fn short(&self, at: usize) -> Option<u16>;
    fn long(&self, at: usize) -> Option<u32>;
    fn place(&self, at: usize) -> Option<usize>;
    fn part(&self, at: usize, long: usize) -> Option<&[u8]>;
}

impl Numbers for [u8] {
    fn short(&self, at: usize) -> Option<u16> {
        self.part(at, 2).map(|part| u16::from_le_bytes([part[0], part[1]]))
    }

    fn long(&self, at: usize) -> Option<u32> {
        self.part(at, 4).map(|part| u32::from_le_bytes([part[0], part[1], part[2], part[3]]))
    }

    fn place(&self, at: usize) -> Option<usize> {
        self.long(at).map(|place| place as usize)
    }

    fn part(&self, at: usize, long: usize) -> Option<&[u8]> {
        self.get(at..at.checked_add(long)?)
    }
}

/// A letter as Windows had them before there were so many.
fn letter(byte: u8) -> char {
    const OWN: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&byte) { OWN[byte as usize - 0x80] } else { byte as char }
}

/// Older files only give their text.
fn before_1997(text: &[u8]) -> Option<Document> {
    let own = text.part(text.place(0x18)?, text.place(0x34)?)?;
    let clean: String = own.iter().filter(|byte| **byte >= 32 || [7, 9, 11, 12, 13].contains(*byte)).map(|byte| if [7, 11, 12].contains(byte) { '\n' } else { letter(*byte) }).collect();
    Some(crate::file::plain(&clean))
}

/// What a file says about looks and lines comes as orders, one after the other.
fn orders(mut bytes: &[u8]) -> Vec<(u16, &[u8])> {
    let mut all = Vec::new();
    while let Some(order) = bytes.short(0) {
        let rest = &bytes[2..];
        let long = match order >> 13 {
            0 | 1 => 1,
            2 | 4 | 5 => 2,
            3 => 4,
            7 => 3,
            // These say themselves how long they are. A table's order needs two bytes for it.
            _ if order == 0xD608 => rest.short(0).map_or(2, |long| long as usize + 1),
            _ if order == 0xC615 && rest.first() == Some(&255) => {
                let away = rest.get(1).map_or(0, |count| *count as usize);
                2 + away * 4 + rest.get(2 + away * 4).map_or(0, |count| 1 + *count as usize * 3)
            }
            _ => rest.first().map_or(1, |long| *long as usize + 1),
        };
        let Some(told) = rest.get(..long) else { break };
        all.push((order, told));
        bytes = &rest[long..];
    }
    all
}

const COLOURS: [Option<u32>; 17] = [
    None,
    Some(0x000000),
    Some(0x0000FF),
    Some(0x00FFFF),
    Some(0x00FF00),
    Some(0xFF00FF),
    Some(0xFF0000),
    Some(0xFFFF00),
    Some(0xFFFFFF),
    Some(0x000080),
    Some(0x008080),
    Some(0x008000),
    Some(0x800080),
    Some(0x800000),
    Some(0x808000),
    Some(0x808080),
    Some(0xC0C0C0),
];

fn numbered(at: u16) -> Option<u32> {
    COLOURS.get(at as usize).copied().flatten()
}

/// Red comes first in these, and 255 at the end stands for whatever is usual.
fn colour(told: &[u8]) -> Option<u32> {
    told.part(0, 4).filter(|told| told[3] != 0xFF).map(|told| u32::from_be_bytes([0, told[0], told[1], told[2]]))
}

/// What is behind something: a colour in front, one behind it, and how much of each is seen.
fn shade(told: &[u8]) -> Option<u32> {
    match told.short(8)? {
        1 => colour(told).or(Some(0)),
        // Shares of the colour in front, of which most are only used for grey.
        how @ 2..=13 => {
            const SHARES: [u32; 12] = [5, 10, 20, 25, 30, 40, 50, 60, 70, 75, 80, 90];
            let (front, behind) = (colour(told).unwrap_or(0), colour(&told[4..]).unwrap_or(0xFFFFFF));
            let share = SHARES[how as usize - 2];
            Some([16, 8, 0].iter().fold(0, |all, at| all | ((front >> at & 255) * share + (behind >> at & 255) * (100 - share)) / 100 << at))
        }
        _ => colour(&told[4..]),
    }
}

/// How a line is set, and what else Word knows of it.
#[derive(Clone, Default)]
struct Set {
    form: Form,
    list: u16,
    depth: usize,
    is_close: bool,
    is_in_table: bool,
    ends_row: bool,
    /// The end of a row in a table inside a cell, whose lines simply follow each other here.
    ends_inner_row: bool,
}

/// How letters look, and what they stand for.
#[derive(Clone, Default)]
struct Shown {
    look: Look,
    is_gone: bool,
    picture: Option<usize>,
    symbol: Option<char>,
}

#[derive(Default)]
struct Style {
    of: u16,
    line: Vec<u8>,
    letters: Vec<u8>,
}

#[derive(Default)]
struct List {
    key: String,
    levels: Vec<Level>,
    /// How each level sets its lines.
    sets: Vec<Vec<u8>>,
}

/// Letters that lie next to each other in the file.
struct Stretch {
    from: usize,
    letters: usize,
    at: usize,
    is_wide: bool,
    /// What a quick save changed about them.
    change: usize,
}

/// From where to where in the file something holds, and what.
struct Span {
    from: usize,
    to: usize,
    style: u16,
    told: Vec<u8>,
}

struct Reader<'a> {
    text: &'a [u8],
    table: &'a [u8],
    data: &'a [u8],
    changes: Vec<Vec<u8>>,
    looks: Vec<Span>,
    lines: Vec<Span>,
    styles: Vec<Style>,
    fonts: Vec<String>,
    lists: Vec<List>,
    counts: Counts,
    document: Document,
    /// Links and other fields: what they are told to do, and whether their words have begun.
    fields: Vec<(String, bool)>,
    drawings: HashMap<usize, Picture>,
    ready: HashMap<u16, (Set, Look)>,
}

#[derive(Clone, Copy)]
struct Letter {
    sign: char,
    /// Where in the file, and how many bytes it takes there.
    at: usize,
    long: usize,
    /// Where in the text.
    place: usize,
    change: usize,
}

impl<'a> Reader<'a> {
    fn new(text: &'a [u8], table: &'a [u8], data: &'a [u8]) -> Option<Self> {
        let mut reader = Self {
            text,
            table,
            data,
            changes: Vec::new(),
            looks: Vec::new(),
            lines: Vec::new(),
            styles: Vec::new(),
            fonts: Vec::new(),
            lists: Vec::new(),
            counts: Counts::default(),
            document: Document { sheet: crate::file::usual_sheet(), ..Document::default() },
            fields: Vec::new(),
            drawings: HashMap::new(),
            ready: HashMap::new(),
        };
        reader.looks = reader.spans(12, |page, at| {
            let long = *page.get(at)? as usize;
            Some((0, page.part(at + 1, long)?.to_vec()))
        });
        reader.lines = reader.spans(13, |page, at| {
            // The length is in words, and its first byte is left out where it is not needed.
            let (at, long) = match *page.get(at)? {
                0 => (at + 2, *page.get(at + 1)? as usize * 2),
                half => (at + 1, half as usize * 2 - 1),
            };
            let told = page.part(at, long.min(page.len().checked_sub(at)?))?;
            Some((told.short(0)?, told.get(2..)?.to_vec()))
        });
        reader.read_styles();
        reader.read_fonts();
        reader.read_lists();
        reader.read_drawings();
        Some(reader)
    }

    /// One of the parts that the beginning of the file points to.
    fn told(&self, number: usize) -> &'a [u8] {
        let at = 0x9A + number * 8;
        let place = self.text.place(at).zip(self.text.place(at + 4));
        place.and_then(|(from, long)| self.table.part(from, long)).unwrap_or_default()
    }

    /// Lists that tell for every stretch of the file where its looks are written.
    fn spans(&self, number: usize, read: impl Fn(&[u8], usize) -> Option<(u16, Vec<u8>)>) -> Vec<Span> {
        let list = self.told(number);
        let count = list.len().saturating_sub(4) / 8;
        // Each says in front how many it has, and where. Those of lines have 13 bytes for it, of which one counts.
        let each = if number == 12 { 1 } else { 13 };
        let mut all = Vec::new();
        for page in (0..count).filter_map(|at| self.text.part((list.long((count + 1) * 4 + at * 4)? as usize & 0x3FFFFF) * PAGE, PAGE)) {
            let count = page[PAGE - 1] as usize;
            for at in 0..count {
                let (Some(from), Some(to), Some(place)) = (page.place(at * 4), page.place(at * 4 + 4), page.get((count + 1) * 4 + at * each)) else { break };
                let (style, told) = if *place == 0 { None } else { read(page, *place as usize * 2) }.unwrap_or_default();
                all.push(Span { from, to, style, told });
            }
        }
        all.sort_by_key(|span| span.from);
        all
    }

    fn find(spans: &[Span], at: usize) -> Option<&Span> {
        let next = spans.partition_point(|span| span.from <= at);
        spans.get(next.checked_sub(1)?).filter(|span| at < span.to)
    }

    fn stretches(&mut self) -> Option<Vec<Stretch>> {
        let mut told = self.told(33);
        while told.first() == Some(&1) {
            let long = told.short(1)? as usize;
            self.changes.push(told.part(3, long)?.to_vec());
            told = &told[3 + long..];
        }
        let list = told.part(5, told.place(1)?).filter(|_| told[0] == 2)?;
        let count = list.len().checked_sub(4)? / 12;
        let stretch = |at: usize| {
            let (from, to) = (list.place(at * 4)?, list.place(at * 4 + 4)?);
            let about = list.part((count + 1) * 4 + at * 8, 8)?;
            let (place, change) = (about.place(2)?, about.short(6)?);
            let is_wide = place & 0x4000_0000 == 0;
            let place = place & 0x3FFF_FFFF;
            // Other changes stand in the number itself. No Word since 1997 writes those.
            let change = if change & 1 == 1 { change as usize / 2 } else { usize::MAX };
            Some(Stretch { from, letters: to.checked_sub(from)?, at: if is_wide { place } else { place / 2 }, is_wide, change })
        };
        (0..count).map(stretch).collect()
    }

    /// The letters of the text itself. Headers and notes follow after them.
    fn letters(&mut self) -> Option<Vec<Letter>> {
        let whole = self.text.place(0x4C)?;
        let mut letters = Vec::with_capacity(whole.min(self.text.len()));
        for stretch in self.stretches()? {
            let long = if stretch.is_wide { 2 } else { 1 };
            for step in 0..stretch.letters.min(whole.saturating_sub(stretch.from)) {
                let at = stretch.at + step * long;
                let sign = if stretch.is_wide { char::from_u32(self.text.short(at)? as u32).unwrap_or('\u{FFFD}') } else { letter(*self.text.get(at)?) };
                letters.push(Letter { sign, at, long, place: stretch.from + step, change: stretch.change });
            }
        }
        // Signs that need two places are only half a sign each.
        for at in 1..letters.len() {
            let halves = [at - 1, at].map(|at| self.text.short(letters[at].at).filter(|_| letters[at].sign == '\u{FFFD}'));
            if let [Some(first), Some(second)] = halves {
                if let Some(Ok(sign)) = char::decode_utf16([first, second]).next() {
                    (letters[at - 1].sign, letters[at].sign) = (sign, '\0');
                }
            }
        }
        Some(letters)
    }

    fn read_styles(&mut self) {
        let told = self.told(1);
        let Some(about) = told.short(0).map(|long| long as usize) else { return };
        let (count, fixed) = (told.short(2).unwrap_or(0), told.short(4).unwrap_or(10) as usize);
        let mut at = 2 + about;
        for _ in 0..count {
            let long = told.short(at).unwrap_or(0) as usize;
            self.styles.push(told.part(at + 2, long).and_then(|told| Self::style(told, fixed)).unwrap_or(Style { of: NONE, ..Style::default() }));
            // Each begins at an even place.
            at += 2 + long.next_multiple_of(2);
        }
    }

    fn style(told: &[u8], fixed: usize) -> Option<Style> {
        const LINE: u16 = 1;
        const LETTERS: u16 = 2;
        let kind = told.short(2)?;
        let mut at = fixed + 2 + told.short(fixed)? as usize * 2 + 2;
        let mut next = || {
            let long = told.short(at)? as usize;
            let part = told.part(at + 2, long)?;
            at += 2 + long.next_multiple_of(2);
            Some(part.to_vec())
        };
        let (line, letters) = match kind & 15 {
            LINE => (next().and_then(|line| line.get(2..).map(<[u8]>::to_vec)).unwrap_or_default(), next().unwrap_or_default()),
            LETTERS => (Vec::new(), next().unwrap_or_default()),
            _ => return None,
        };
        Some(Style { of: kind >> 4, line, letters })
    }

    fn read_fonts(&mut self) {
        const NAME: usize = 39;
        let told = self.told(15);
        let mut at = 4;
        while let Some(font) = told.get(at).and_then(|long| told.part(at + 1, *long as usize)) {
            let name = font.get(NAME..).unwrap_or_default().chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).take_while(|sign| *sign != 0);
            self.fonts.push(char::decode_utf16(name).filter_map(Result::ok).collect());
            at += 1 + font.len();
        }
    }

    fn read_lists(&mut self) {
        let place = self.text.place(0x9A + 73 * 8).zip(self.text.place(0x9A + 73 * 8 + 4));
        let Some((from, long)) = place.filter(|(_, long)| *long > 2) else { return };
        let table = self.table;
        let Some(count) = table.short(from) else { return };
        // The levels of all lists follow after the lists.
        let mut at = from + long;
        let mut outlines = HashMap::new();
        for list in (0..count as usize).map_while(|list| table.part(from + 2 + list * 28, 28)) {
            let mut outline = List { key: list.long(0).unwrap_or(0).to_string(), levels: vec![Level::default(); 9], sets: vec![Vec::new(); 9] };
            for depth in 0..if list[26] & 1 == 1 { 1 } else { 9 } {
                let Some((level, set, next)) = level(table, at) else { return };
                (outline.levels[depth], outline.sets[depth], at) = (level, set, next);
            }
            outlines.insert(outline.key.clone(), outline);
        }
        let told = self.told(74);
        let count = told.place(0).unwrap_or(0).min(told.len() / 16);
        let mut at = 4 + count * 16;
        for list in (0..count).map_while(|list| told.part(4 + list * 16, 16)) {
            let key = list.long(0).unwrap_or(0).to_string();
            let mut own = outlines.get(&key).map(|outline| List { key: key.clone(), levels: outline.levels.clone(), sets: outline.sets.clone() }).unwrap_or_default();
            // What this list does otherwise than its outline.
            at += 4;
            for _ in 0..list[12] {
                let (Some(start), Some(how)) = (told.long(at), told.long(at + 4)) else { break };
                let depth = (how & 15) as usize;
                at += 8;
                own.key = format!("{key} {}", self.lists.len());
                if how & 32 != 0 {
                    let Some((level, set, next)) = level(told, at) else { break };
                    at = next;
                    if depth < own.levels.len() {
                        (own.levels[depth], own.sets[depth]) = (level, set);
                    }
                } else if how & 16 != 0 && depth < own.levels.len() {
                    own.levels[depth].start = start as i32;
                }
            }
            self.lists.push(own);
        }
    }

    /// Pictures that stand beside the text, by the place of the letter that holds them.
    fn read_drawings(&mut self) {
        let (places, art) = (self.told(40), self.told(50));
        let count = places.len().saturating_sub(4) / 30;
        if count == 0 {
            return;
        }
        let mut store = Vec::new();
        let mut shapes = HashMap::new();
        // The parts of a drawing are records in records. Between the first and the others stands one byte.
        let mut walk = vec![art];
        while let Some(mut bytes) = walk.pop() {
            while let Some((how, kind, told)) = record(bytes) {
                bytes = &bytes[8 + told.len()..];
                match kind {
                    0xF007 => store.push(told),
                    0xF004 => _ = shape(told).map(|(shape, picture)| shapes.insert(shape, picture)),
                    _ if how & 15 == 15 => walk.push(told),
                    _ => {}
                }
                if bytes.first().is_some_and(|byte| *byte < 2) && bytes.short(1).is_some_and(|how| how & 15 == 15) {
                    bytes = &bytes[1..];
                }
            }
        }
        for at in 0..count {
            let Some((place, about)) = places.place(at * 4).zip(places.part((count + 1) * 4 + at * 26, 26)) else { break };
            let side = |at: usize| about.long(at).unwrap_or(0) as i32;
            let size = (side(12).saturating_sub(side(4)), side(16).saturating_sub(side(8)));
            let own = about.long(0).and_then(|shape| shapes.get(&shape)).and_then(|picture| store.get(*picture as usize - 1));
            let picture = own.and_then(|own| {
                let own_bytes = own.get(36 + *own.get(33)? as usize..).and_then(record);
                own_bytes.or_else(|| record(self.text.get(own.place(28)?..)?))
            });
            if let Some(picture) = picture.and_then(|(how, kind, told)| drawn(how, kind, told)).and_then(|bytes| picture::ready(bytes, Some(size))) {
                self.drawings.insert(place, picture);
            }
        }
    }

    /// The picture that a letter stands for.
    fn picture(&self, at: usize) -> Option<Picture> {
        let whole = self.data.part(at, self.data.place(at)?)?;
        let mut rest = whole.get(whole.short(4)? as usize..)?;
        let side = |goal: usize, share: usize| Some((whole.short(goal)? as i64 * whole.short(share)? as i64 / 1000) as i32);
        let size = Some((side(28, 32)?, side(30, 34)?));
        // The name of the file it came from.
        if whole.short(6)? == 0x66 {
            rest = rest.get(1 + *rest.first()? as usize..)?;
        }
        if !matches!(record(rest), Some((_, 0xF004, _))) {
            return picture::ready(rest.to_vec(), size);
        }
        while let Some((how, kind, told)) = record(rest) {
            let own = if kind == 0xF007 { told.get(36 + *told.get(33)? as usize..).and_then(record) } else { Some((how, kind, told)) };
            if let Some(bytes) = own.and_then(|(how, kind, told)| drawn(how, kind, told)) {
                return picture::ready(bytes, size);
            }
            rest = &rest[8 + told.len()..];
        }
        None
    }

    fn lose(&mut self, what: &'static str) {
        if !self.document.lost.contains(&what) {
            self.document.lost.push(what);
        }
    }

    // Looks.

    /// Changes how letters look by what orders say. `usual` is how they look by their style.
    fn dress(&self, told: &[u8], shown: &mut Shown, usual: &Look) {
        for (order, told) in orders(told) {
            let look = &mut shown.look;
            let first = told[0];
            let number = told.short(0).unwrap_or(first as u16);
            let switch = |own: bool| match first {
                0 | 1 => first == 1,
                0x80 => own,
                0x81 => !own,
                _ => false,
            };
            match order {
                0x0835 => look.bold = switch(usual.bold),
                0x0836 => look.italic = switch(usual.italic),
                0x0837 | 0x2A53 => look.through = switch(usual.through),
                0x083C => look.hidden = switch(usual.hidden),
                0x2A3E => look.under = first != 0,
                0x4A43 => look.size = (number as i32).clamp(2, 3276),
                0x4A4F => look.font = self.fonts.get(number as usize).filter(|font| !font.is_empty()).unwrap_or(&look.font).clone(),
                0x2A42 => look.ink = numbered(first as u16),
                0x6870 => look.ink = colour(told),
                0x2A0C => look.back = numbered(first as u16),
                0x4866 => look.back = if number >> 10 == 1 { numbered(number & 31) } else { numbered(number >> 5 & 31) },
                0xCA71 => look.back = shade(&told[1..]),
                0x2A48 => look.raised = (first == 1) as i8 - (first == 2) as i8,
                0x2A33 => *look = usual.clone(),
                0x4A30 => {
                    let mut own = shown.clone();
                    self.chain(number).iter().for_each(|style| self.dress(&style.letters, &mut own, usual));
                    *shown = own;
                }
                0x0800 => shown.is_gone = first == 1,
                0x6A03 => shown.picture = told.place(0),
                0x6A09 => {
                    look.font = self.fonts.get(number as usize).unwrap_or(&look.font).clone();
                    shown.symbol = told.short(2).and_then(|sign| char::from_u32(sign as u32));
                }
                _ => {}
            }
        }
    }

    fn set(&self, told: &[u8], set: &mut Set) {
        for (order, told) in orders(told) {
            let form = &mut set.form;
            let first = told[0];
            let long = told.short(0).map_or(0, |long| long as i16 as i32);
            match order {
                0x2403 | 0x2461 => {
                    form.side = match first {
                        0 => Side::Left,
                        1 => Side::Centre,
                        2 => Side::Right,
                        _ => Side::Both,
                    }
                }
                0x840F | 0x845E => form.left = long,
                0x840E | 0x845D => form.right = long,
                0x8411 | 0x8460 => form.first = long,
                0xA413 => form.before = long,
                0xA414 => form.after = long,
                0x245B if first == 1 => form.before = 280,
                0x245C if first == 1 => form.after = 280,
                0x6412 => {
                    form.gap = match (long, told.short(2)) {
                        (0, _) => None,
                        (line, Some(1)) => Some(Gap::Times(line)),
                        (line, _) if line < 0 => Some(Gap::Exactly(-line)),
                        (line, _) => Some(Gap::AtLeast(line)),
                    }
                }
                0xC60D | 0xC615 => _ = tabs(&told[1..], order == 0xC615, &mut form.tabs),
                0x2407 => form.new_page = first == 1,
                0x246D => set.is_close = first == 1,
                0x260A => set.depth = first.min(8) as usize,
                0x460B => set.list = long as u16,
                0x2416 => set.is_in_table = first == 1,
                0x2417 => set.ends_row = first == 1,
                0x244C => set.ends_inner_row = first == 1,
                // Tables with many columns have their orders elsewhere.
                0x6646 | 0x6645 => {
                    let far = told.place(0).and_then(|at| self.data.part(at + 2, self.data.short(at)? as usize));
                    far.into_iter().for_each(|told| self.set(told, set));
                }
                _ => {}
            }
        }
    }

    /// A style and those it builds on, the lowest first.
    fn chain(&self, number: u16) -> Vec<&Style> {
        let mut chain: Vec<&Style> = Vec::new();
        let mut next = number;
        while let Some(style) = self.styles.get(next as usize).filter(|_| chain.len() < 20) {
            chain.push(style);
            next = style.of;
        }
        chain.reverse();
        chain
    }

    /// How lines of a style are set, and how their letters look.
    fn usual(&mut self, number: u16) -> (Set, Look) {
        if let Some(ready) = self.ready.get(&number) {
            return ready.clone();
        }
        let mut set = Set::default();
        let mut shown = Shown { look: Look { font: "Times New Roman".into(), size: 20, ..Look::default() }, ..Shown::default() };
        for style in self.chain(number) {
            self.set(&style.line, &mut set);
            let before = shown.look.clone();
            self.dress(&style.letters, &mut shown, &before);
        }
        self.ready.insert(number, (set.clone(), shown.look.clone()));
        (set, shown.look)
    }

    // The text.

    fn document(mut self) -> Document {
        let letters = self.letters().unwrap_or_default();
        let sections = self.sections();
        let counts = [(0x50, "footnotes"), (0x54, "headers and footers"), (0x5C, "comments"), (0x60, "endnotes"), (0x64, "text boxes")];
        for (_, name) in counts.iter().filter(|(at, _)| self.text.long(*at).is_some_and(|count| count > 0)) {
            self.lose(name);
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut cells: Vec<Vec<Line>> = Vec::new();
        let mut cell: Vec<Line> = Vec::new();
        let mut before: Option<(u16, bool)> = None;
        let mut from = 0;
        let mut is_new_page = false;
        for at in 0..letters.len() {
            let Letter { sign, long, place, .. } = letters[at];
            let line = Self::find(&self.lines, letters[at].at);
            let section = sections.iter().find(|(end, _)| *end == place + 1);
            // Such a sign also stands inside a line, where only the page ends.
            let is_end = match sign {
                '\r' | '\u{7}' => true,
                '\u{C}' => section.is_some() || line.is_some_and(|line| line.to == letters[at].at + long),
                _ => at + 1 == letters.len(),
            };
            if !is_end {
                continue;
            }
            let style = line.map_or(0, |line| line.style);
            let mut told = line.map(|line| line.told.clone()).unwrap_or_default();
            told.extend(self.changes.get(letters[at].change).into_iter().flatten());
            let part = &letters[from..at];
            from = at + 1;
            let (mut set, mut line) = self.line(style, &told, part);
            line.form.new_page |= std::mem::take(&mut is_new_page);
            is_new_page = sign == '\u{C}' && section.is_none_or(|(_, begins_page)| *begins_page);
            if set.ends_row {
                rows.extend(self.row(&told, std::mem::take(&mut cells)));
                before = None;
                continue;
            }
            let is_same = before.take().is_some_and(|(before, is_close)| before == style && is_close && set.is_close);
            before = Some((style, std::mem::take(&mut set.is_close)));
            let lines = if set.is_in_table { &mut cell } else { &mut Vec::new() };
            if is_same {
                line.form.before = 0;
                let last = match self.document.blocks.last_mut() {
                    Some(Block::Line(line)) if !set.is_in_table => Some(line),
                    _ => lines.last_mut(),
                };
                last.into_iter().for_each(|line| line.form.after = 0);
            }
            if !set.is_in_table {
                self.end_table(&mut rows);
                // What a section or a page ends with is no line if nothing is in it.
                if sign != '\u{C}' || !line.pieces.is_empty() {
                    self.document.blocks.push(Block::Line(line));
                }
                continue;
            }
            if !set.ends_inner_row {
                lines.push(line);
            }
            if sign == '\u{7}' {
                cells.push(std::mem::take(&mut cell));
            }
        }
        self.end_table(&mut rows);
        self.document
    }

    fn end_table(&mut self, rows: &mut Vec<Row>) {
        if !rows.is_empty() {
            joined(rows);
            self.document.blocks.push(Block::Table(std::mem::take(rows)));
        }
    }

    /// Where the parts of a document with their own paper end, and whether the next begins on a new page.
    fn sections(&mut self) -> Vec<(usize, bool)> {
        let told = self.told(6);
        let count = told.len().saturating_sub(4) / 16;
        let mut all: Vec<(usize, bool)> = Vec::new();
        for at in 0..count {
            let orders_of = |at: usize| {
                let place = told.place((count + 1) * 4 + at * 12 + 2)?;
                self.text.part(place + 2, self.text.short(place)? as usize)
            };
            let own = orders(orders_of(at).unwrap_or_default());
            let begins_page = |orders: &[(u16, &[u8])]| !orders.iter().any(|(order, told)| *order == 0x3009 && told[0] < 2);
            let next = orders(orders_of(at + 1).unwrap_or_default());
            all.push((told.place(at * 4 + 4).unwrap_or(0), begins_page(&next)));
            let has_columns = own.iter().any(|(order, told)| *order == 0x500B && told.short(0).is_some_and(|more| more > 0));
            if at == 0 {
                let sheet = &mut self.document.sheet;
                // Word leaves out what is as it always was: Letter with an inch and a quarter at the sides.
                *sheet = Sheet { w: 12240, h: 15840, left: 1800, right: 1800, top: INCH, bottom: INCH };
                for (order, told) in own {
                    let long = told.short(0).map_or(0, |long| (long as i16 as i32).abs());
                    match order {
                        0xB01F => sheet.w = long,
                        0xB020 => sheet.h = long,
                        0xB021 => sheet.left = long,
                        0xB022 => sheet.right = long,
                        0x9023 => sheet.top = long,
                        0x9024 => sheet.bottom = long,
                        _ => {}
                    }
                }
                let is_paper = sheet.w - sheet.left - sheet.right > 700 && sheet.h - sheet.top - sheet.bottom > 700;
                if !is_paper {
                    *sheet = crate::file::usual_sheet();
                }
            }
            if has_columns {
                self.lose("columns");
            }
        }
        all
    }

    fn line(&mut self, style: u16, told: &[u8], letters: &[Letter]) -> (Set, Line) {
        let (usual, look) = self.usual(style);
        let mut own = usual.clone();
        self.set(told, &mut own);
        let mut line = Line::default();
        // Both of these say that a line left its list.
        let list = (own.list as usize).checked_sub(1).filter(|_| own.list < 0x07FF).and_then(|at| self.lists.get(at));
        if let Some(list) = list.filter(|list| !list.levels.is_empty()) {
            // A list sets its lines, and what the line itself says stands above that.
            let (list_of, depth) = (own.list, own.depth);
            let mut set = usual;
            self.set(&list.sets[depth], &mut set);
            self.set(told, &mut set);
            own = Set { list: list_of, depth, ..set };
            self.counts.mark(&list.key, &list.levels, depth, &mut own.form, &mut line, &look);
        }
        line.form = std::mem::take(&mut own.form);
        let mut is_inserted = false;
        let mut at = 0;
        while at < letters.len() {
            let first = letters[at];
            let span = Self::find(&self.looks, first.at);
            let end = span.map_or(usize::MAX, |span| span.to);
            let mut shown = Shown { look: look.clone(), ..Shown::default() };
            let told = span.map(|span| span.told.as_slice()).unwrap_or_default();
            is_inserted |= orders(told).iter().any(|(order, told)| *order == 0x0801 && told[0] == 1);
            self.dress(told, &mut shown, &look);
            if let Some(change) = self.changes.get(first.change) {
                self.dress(change, &mut shown, &look);
            }
            let same = letters[at..].iter().take_while(|own| own.at >= first.at && own.at < end && own.change == first.change).count().max(1);
            if shown.is_gone {
                is_inserted = true;
            } else {
                self.write(&letters[at..at + same], &shown, &mut line);
            }
            at += same;
        }
        if is_inserted {
            self.lose("tracked changes");
        }
        if line.pieces.is_empty() {
            line.bare = Some((look.font, look.size));
        }
        (own, line)
    }

    /// Writes letters that all look the same.
    fn write(&mut self, letters: &[Letter], shown: &Shown, line: &mut Line) {
        for Letter { sign, place, .. } in letters {
            match sign {
                '\u{13}' => self.fields.push((String::new(), false)),
                '\u{14}' => self.fields.last_mut().into_iter().for_each(|field| field.1 = true),
                '\u{15}' => _ = self.fields.pop(),
                _ if self.fields.iter().any(|(_, has_begun)| !has_begun) => {
                    if let Some((told, false)) = self.fields.last_mut() {
                        told.push(*sign);
                    }
                }
                '\u{1}' => line.pieces.extend(shown.picture.and_then(|at| self.picture(at)).map(Piece::Picture)),
                '\u{8}' => line.pieces.extend(self.drawings.remove(place).map(Piece::Picture)),
                _ => {
                    let sign = match sign {
                        '(' if shown.symbol.is_some() => shown.symbol.unwrap_or('('),
                        '\u{B}' => '\n',
                        '\u{C}' | '\t' => *sign,
                        '\u{1E}' => '\u{2011}',
                        '\u{1F}' => '\u{AD}',
                        sign if sign.is_control() => continue,
                        sign => *sign,
                    };
                    let link = self.fields.iter().rev().find_map(|(told, _)| link_of(told));
                    let look = if link.is_some() { &Look { link, ..shown.look.clone() } } else { &shown.look };
                    line.write(sign.encode_utf8(&mut [0; 4]), look);
                }
            }
        }
    }

    fn row(&self, told: &[u8], lines: Vec<Vec<Line>>) -> Option<Row> {
        let mut far = Vec::new();
        for (_, told) in orders(told).into_iter().filter(|(order, _)| [0x6646, 0x6645].contains(order)) {
            far.extend(told.place(0).and_then(|at| self.data.part(at + 2, self.data.short(at)? as usize)).unwrap_or_default());
        }
        let all: Vec<(u16, &[u8])> = orders(told).into_iter().chain(orders(&far)).collect();
        let last = |wanted: u16| all.iter().rev().find(|(order, _)| *order == wanted).map(|(_, told)| *told);
        let about = &last(0xD608)?[2..];
        let count = *about.first()? as usize;
        let edge = |at: usize| about.short(1 + at * 2).map(|edge| edge as i16 as i32);
        // Four bytes for each side of a cell, or eight in newer orders. The kind of line is 0 where there is none.
        let has_line = |sides: &[u8], each: usize, kind: usize| sides.chunks_exact(each).any(|side| ![0, 255].contains(&side[kind]));
        let is_framed = last(0xD605).is_some_and(|told| has_line(&told[1..], 4, 1)) || last(0xD613).is_some_and(|told| has_line(&told[1..], 8, 5));
        let shades = last(0xD612).map(|told| told[1..].chunks_exact(10).map(shade).collect::<Vec<_>>());
        let old_shades = last(0xD609).map(|told| told[1..].chunks_exact(2).map(|told| told.short(0).and_then(|told| numbered(if told >> 10 == 1 { told & 31 } else { told >> 5 & 31 }))).collect::<Vec<_>>());
        let shades = shades.or(old_shades).unwrap_or_default();
        let mut row = Row { left: edge(0)?.max(0), cells: Vec::new() };
        let mut lines = lines.into_iter();
        for at in 0..count {
            let w = (edge(at + 1)? - edge(at)?).max(0);
            let own = about.part(1 + (count + 1) * 2 + at * 20, 20).unwrap_or(&[0; 20]);
            let how = own.short(0).unwrap_or(0);
            let mut lines = lines.next().unwrap_or_default();
            if lines.is_empty() {
                lines.push(Line::default());
            }
            match row.cells.last_mut() {
                Some(before) if how & 2 != 0 => before.w += w,
                _ => row.cells.push(Cell { w, lines, back: shades.get(at).copied().flatten(), has_frame: is_framed || has_line(&own[4..], 4, 1), goes_on: how & 0x60 == 0x20, begins: how & 0x60 == 0x60 }),
            }
        }
        (!row.cells.is_empty()).then_some(row)
    }
}

/// Cells only go on if there is one above that they belong to.
fn joined(rows: &mut [Row]) {
    let place = |row: &Row, at: usize| row.left + row.cells[..at].iter().map(|cell| cell.w).sum::<i32>();
    for down in 0..rows.len() {
        for at in 0..rows[down].cells.len() {
            if !rows[down].cells[at].goes_on {
                continue;
            }
            let own = place(&rows[down], at);
            let above = down.checked_sub(1).and_then(|above| rows[above].cells.iter().enumerate().find(|(at, _)| (place(&rows[above], *at) - own).abs() < 30));
            rows[down].cells[at].goes_on = above.is_some_and(|(_, cell)| cell.begins || cell.goes_on);
        }
    }
}

/// Takes tabs away and adds others.
fn tabs(told: &[u8], has_reach: bool, tabs: &mut Vec<(Side, i32)>) -> Option<()> {
    let away = *told.first()? as usize;
    for at in 0..away {
        let at = told.short(1 + at * 2)? as i16 as i32;
        tabs.retain(|(_, known)| (known - at).abs() > 25);
    }
    let added = 1 + away * if has_reach { 4 } else { 2 };
    let count = *told.get(added)? as usize;
    for at in 0..count {
        let place = told.short(added + 1 + at * 2)? as i16 as i32;
        let side = match told.get(added + 1 + count * 2 + at)? & 7 {
            1 => Side::Centre,
            2 | 3 => Side::Right,
            4 => continue,
            _ => Side::Left,
        };
        tabs.retain(|(_, known)| *known != place);
        tabs.push((side, place));
    }
    tabs.sort_by_key(|(_, at)| *at);
    Some(())
}

/// One level of a list: how it counts, how it sets its lines, and where the next begins.
fn level(told: &[u8], at: usize) -> Option<(Level, Vec<u8>, usize)> {
    let about = told.part(at, 28)?;
    let (letters, lines) = (about[24] as usize, about[25] as usize);
    let set = told.part(at + 28, lines)?.to_vec();
    let text = at + 28 + lines + letters;
    let count = told.short(text)? as usize;
    let sign = match about[4] {
        1 => Sign::Count(Count::LargeRoman),
        2 => Sign::Count(Count::SmallRoman),
        3 => Sign::Count(Count::Large),
        4 => Sign::Count(Count::Small),
        23 => Sign::Dot,
        255 => Sign::None,
        _ => Sign::Count(Count::Digits),
    };
    let text_of = |sign: &[u8]| match sign.short(0).unwrap_or(0) {
        depth @ 0..9 => format!("%{}", depth + 1),
        sign => char::from_u32(sign as u32).map(String::from).unwrap_or_default(),
    };
    let words = told.part(text + 2, count * 2)?.chunks_exact(2).map(text_of).collect();
    Some((Level { sign, text: words, start: about.long(0)? as i32 }, set, text + 2 + count * 2))
}

/// The first record of a drawing: how it is, which kind, and what is in it.
fn record(bytes: &[u8]) -> Option<(u16, u16, &[u8])> {
    let long = bytes.place(4)?;
    Some((bytes.short(0)?, bytes.short(2)?, bytes.part(8, long)?))
}

/// The number of a shape, and that of the picture in it.
fn shape(mut told: &[u8]) -> Option<(u32, u32)> {
    let (mut number, mut picture) = (None, None);
    while let Some((how, kind, inside)) = record(told) {
        told = &told[8 + inside.len()..];
        match kind {
            0xF00A => number = inside.long(0),
            0xF00B => picture = picture.or(inside.chunks_exact(6).take(how as usize >> 4).find(|told| told.short(0).is_some_and(|name| name & 0x3FFF == 0x104)).and_then(|told| told.long(2))),
            _ => {}
        }
    }
    number.zip(picture.filter(|picture| *picture > 0))
}

/// The picture in a record, as a file of its own.
fn drawn(how: u16, kind: u16, told: &[u8]) -> Option<Vec<u8>> {
    // In front of it stand one or two fingerprints.
    let own = told.get(if how >> 4 & 1 == 1 { 32 } else { 16 }..)?;
    match kind {
        0xF01A | 0xF01B => {
            let bytes = own.get(34..)?;
            if own[32] == 0 { decompress_to_vec_zlib_with_limit(bytes, MOST).ok() } else { Some(bytes.to_vec()) }
        }
        0xF01D | 0xF01E | 0xF029 | 0xF02A => Some(own.get(1..)?.to_vec()),
        0xF01F => {
            let bytes = own.get(1..)?;
            let colours = match (bytes.place(32)?, bytes.short(14)?) {
                (0, bits @ 1..=8) => 1 << bits,
                (count, _) => count,
            };
            let masks = if bytes.long(16)? == 3 && bytes.place(0)? == 40 { 12 } else { 0 };
            let begins = 14 + bytes.place(0)? + colours * 4 + masks;
            Some([b"BM", &(bytes.len() as u32 + 14).to_le_bytes()[..], &[0; 4], &(begins as u32).to_le_bytes(), bytes].concat())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::packing::packed;

    /// Puts a document together as Word would: its letters, and what is said of them and of the lines.
    struct Making {
        text: Vec<u8>,
        table: Vec<u8>,
        places: Vec<(usize, usize, usize)>,
        letters: usize,
    }

    const FRONT: usize = 0x400;

    impl Making {
        fn new() -> Self {
            let mut text = vec![0; FRONT];
            (text[0], text[1], text[2], text[11]) = (0xEC, 0xA5, 0xC1, 2);
            Self { text, table: vec![0], places: Vec::new(), letters: 0 }
        }

        /// Returns where the letters begin and end.
        fn write(&mut self, words: &str, is_wide: bool) -> (usize, usize) {
            let from = self.text.len();
            let count = words.encode_utf16().count();
            if is_wide {
                self.text.extend(words.encode_utf16().flat_map(u16::to_le_bytes));
            } else {
                self.text.extend(words.chars().map(|sign| sign as u8));
            }
            self.places.push((self.letters, self.letters + count, if is_wide { from } else { from * 2 | 0x4000_0000 }));
            self.letters += count;
            (from, self.text.len())
        }

        fn point(&mut self, number: usize, told: &[u8]) {
            let at = 0x9A + number * 8;
            self.text[at..at + 4].copy_from_slice(&(self.table.len() as u32).to_le_bytes());
            self.text[at + 4..at + 8].copy_from_slice(&(told.len() as u32).to_le_bytes());
            self.table.extend(told);
        }

        /// One page of looks or lines, which has to fit.
        fn page(&mut self, number: usize, all: &[(usize, Vec<u8>)], end: usize) {
            let each = if number == 12 { 1 } else { 13 };
            let mut page = vec![0u8; PAGE];
            let mut free = PAGE - 1;
            for (at, (from, told)) in all.iter().enumerate() {
                page[at * 4..at * 4 + 4].copy_from_slice(&(*from as u32).to_le_bytes());
                free = (free - told.len()) & !1;
                page[free..free + told.len()].copy_from_slice(told);
                page[(all.len() + 1) * 4 + at * each] = (free / 2) as u8;
            }
            page[all.len() * 4..all.len() * 4 + 4].copy_from_slice(&(end as u32).to_le_bytes());
            page[PAGE - 1] = all.len() as u8;
            self.text.resize(self.text.len().next_multiple_of(PAGE), 0);
            let told = [all[0].0 as u32, end as u32, (self.text.len() / PAGE) as u32].iter().flat_map(|number| number.to_le_bytes()).collect::<Vec<_>>();
            self.text.extend(page);
            self.point(number, &told);
        }

        fn done(mut self) -> Vec<u8> {
            let mut list: Vec<u8> = self.places.iter().map(|place| place.0).chain([self.letters]).flat_map(|place| (place as u32).to_le_bytes()).collect();
            list.extend(self.places.iter().flat_map(|(.., at)| [&[0, 0][..], &(*at as u32).to_le_bytes(), &[0, 0]].concat()));
            self.text[0x4C..0x50].copy_from_slice(&(self.letters as u32).to_le_bytes());
            self.point(33, &[&[2][..], &(list.len() as u32).to_le_bytes(), &list].concat());
            packed(&[("WordDocument", self.text), ("1Table", self.table)])
        }
    }

    /// What is said of a line: its style and its orders, with the length in front.
    fn lines(style: u16, orders: &[u8]) -> Vec<u8> {
        let told = [&style.to_le_bytes()[..], orders].concat();
        if told.len() % 2 == 1 { [&[(told.len() / 2 + 1) as u8][..], &told].concat() } else { [&[0, (told.len() / 2) as u8][..], &told].concat() }
    }

    fn looks(orders: &[u8]) -> Vec<u8> {
        [&[orders.len() as u8][..], orders].concat()
    }

    fn styles(all: &[(u16, u16, &[u8], &[u8])]) -> Vec<u8> {
        let mut told = [&18u16.to_le_bytes()[..], &(all.len() as u16).to_le_bytes(), &10u16.to_le_bytes(), &[0; 14]].concat();
        for (at, (kind, of, line, letters)) in all.iter().enumerate() {
            let mut style = [&[0, 0][..], &(kind | of << 4).to_le_bytes(), &[0; 6], &1u16.to_le_bytes(), b"S\0\0\0"].concat();
            let line = [&(at as u16).to_le_bytes()[..], line].concat();
            for part in if *kind == 1 { vec![&line[..], letters] } else { vec![*letters] } {
                style.extend((part.len() as u16).to_le_bytes());
                style.extend(part);
                style.resize(style.len().next_multiple_of(2), 0);
            }
            told.extend((style.len() as u16).to_le_bytes());
            told.extend(style);
        }
        told
    }

    fn fonts(names: &[&str]) -> Vec<u8> {
        let font = |name: &&str| {
            let name: Vec<u8> = name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            [&[(39 + name.len()) as u8][..], &[0; 39], &name].concat()
        };
        [&(names.len() as u16).to_le_bytes()[..], &[0, 0], &names.iter().flat_map(font).collect::<Vec<_>>()].concat()
    }

    fn texts(document: &Document) -> Vec<String> {
        let blocks = document.blocks.iter().map(|block| match block {
            Block::Line(line) => line.text(),
            Block::Table(rows) => rows.iter().map(|row| row.cells.iter().map(|cell| cell.lines.iter().map(Line::text).collect::<Vec<_>>().join("+")).collect::<Vec<_>>().join("|")).collect::<Vec<_>>().join("/"),
        });
        blocks.collect()
    }

    #[test]
    fn looks_of_letters_and_lines_come_from_styles_and_from_themselves() {
        let mut making = Making::new();
        let head = making.write("Title\r", false);
        let link = making.write("See \u{13} HYPERLINK \"https://example.com/\" \u{14}this\u{15}", true);
        let rest = making.write(" \u{93}now\u{94}\r", false);
        making.point(1, &styles(&[(1, NONE, &[], &[0x43, 0x4A, 24, 0]), (1, 0, &[0x03, 0x24, 1, 0x13, 0xA4, 240, 0], &[0x35, 0x08, 1]), (2, NONE, &[], &[0x36, 0x08, 1])]));
        making.point(15, &fonts(&["Arial", "Georgia"]));
        making.page(12, &[(head.0, looks(&[0x4F, 0x4A, 1, 0])), (link.0, looks(&[0x30, 0x4A, 2, 0])), (rest.0, looks(&[0x70, 0x68, 0xFF, 0x80, 0, 0]))], rest.1);
        making.page(13, &[(head.0, lines(1, &[])), (link.0, lines(0, &[0x0F, 0x84, 0xD0, 2]))], rest.1);
        let document = read(&making.done()).unwrap();
        assert_eq!(texts(&document), ["Title", "See this “now”"]);
        let [Block::Line(title), Block::Line(line)] = &document.blocks[..] else { panic!() };
        assert_eq!((title.form.side, title.form.before, line.form.left), (Side::Centre, 240, 720));
        let Piece::Text(_, look) = &title.pieces[0] else { panic!() };
        assert!(look.bold && look.size == 24 && look.font == "Georgia");
        let looks: Vec<&Look> = line.pieces.iter().map(|piece| if let Piece::Text(_, look) = piece { look } else { panic!() }).collect();
        assert!(looks[0].italic && looks[0].link.is_none() && looks[1].link.as_deref() == Some("https://example.com/"));
        assert_eq!((looks[2].ink, looks[2].italic), (Some(0xFF8000), false));
    }

    #[test]
    fn tables_have_their_cells_and_colours() {
        let mut making = Making::new();
        let first = making.write("a\rb\u{7}c\u{7}\u{7}", false);
        let second = making.write("d\u{7}\u{7}\u{7}", false);
        let after = making.write("after\r", false);
        making.point(1, &styles(&[(1, NONE, &[], &[])]));
        let cell = [0x16, 0x24, 1];
        let table = |flags: [u16; 2]| {
            let mut told = vec![2];
            told.extend([0i16, 2000, 5000].iter().flat_map(|edge| edge.to_le_bytes()));
            told.extend(flags.iter().flat_map(|flags| [&flags.to_le_bytes()[..], &[0; 2], &[4, 1, 0, 0], &[0; 12]].concat()));
            [&cell[..], &[0x17, 0x24, 1, 0x08, 0xD6], &(told.len() as u16 + 1).to_le_bytes(), &told, &[0x12, 0xD6, 10, 0, 0, 0, 0xFF, 0x11, 0x22, 0x33, 0, 0, 0]].concat()
        };
        let row_end = |at: (usize, usize)| at.1 - 1;
        making.page(12, &[(first.0, looks(&[]))], after.1);
        making.page(13, &[(first.0, lines(0, &cell)), (row_end(first), lines(0, &table([0x60, 0]))), (second.0, lines(0, &cell)), (row_end(second), lines(0, &table([0x20, 0]))), (after.0, lines(0, &[]))], after.1);
        let document = read(&making.done()).unwrap();
        assert_eq!(texts(&document), ["a+b|c/d|", "after"]);
        let Block::Table(rows) = &document.blocks[0] else { panic!() };
        assert_eq!(rows[0].cells.iter().map(|cell| (cell.w, cell.back, cell.has_frame)).collect::<Vec<_>>(), [(2000, Some(0x112233), true), (3000, None, true)]);
        assert!(rows[0].cells[0].begins && rows[1].cells[0].goes_on);
    }

    #[test]
    fn lists_count() {
        let mut making = Making::new();
        let all = making.write("one\rtwo\rdeep\r", false);
        making.point(1, &styles(&[(1, NONE, &[], &[])]));
        making.page(12, &[(all.0, looks(&[]))], all.1);
        let list = |depth: u8| lines(0, &[0x0A, 0x26, depth, 0x0B, 0x46, 1, 0]);
        making.page(13, &[(all.0, list(0)), (all.0 + 8, list(1))], all.1);
        let level = |kind: u8, words: &[u16]| {
            let mut level = [&3i32.to_le_bytes()[..], &[kind], &[0; 19], &[0, 8, 0, 0], &[0x5E, 0x84, 0xD0, 2, 0x60, 0x84, 0x98, 0xFE]].concat();
            level.extend((words.len() as u16).to_le_bytes());
            level.extend(words.iter().flat_map(|sign| sign.to_le_bytes()));
            level
        };
        let mut outline = [&1u16.to_le_bytes()[..], &7i32.to_le_bytes(), &[0; 24]].concat();
        making.point(73, &outline);
        outline = [level(0, &[0, 46]), level(4, &[0, 46, 1, 41])].concat();
        (2..9).for_each(|_| outline.extend(level(23, &[0xB7])));
        making.table.extend(outline);
        making.point(74, &[&1i32.to_le_bytes()[..], &7i32.to_le_bytes(), &[0; 12], &[0xFF; 4]].concat());
        let document = read(&making.done()).unwrap();
        let form = |at: usize| if let Block::Line(line) = &document.blocks[at] { line.form.clone() } else { panic!() };
        assert_eq!((form(0).mark, form(1).mark, form(0).left, form(0).first), (Mark::Number(Count::Digits, 3, '.'), Mark::Number(Count::Digits, 4, '.'), 720, -360));
        assert_eq!(texts(&document)[2], "4.c)\tdeep");
    }

    #[test]
    fn a_dib_becomes_a_file() {
        let head = [&40u32.to_le_bytes()[..], &[0; 10], &8u16.to_le_bytes(), &[0; 16], &4u32.to_le_bytes(), &[0; 4]].concat();
        let told = [&[0; 17][..], &head, &[9; 16], &[1; 3]].concat();
        let file = drawn(0x7A80, 0xF01F, &told).unwrap();
        assert_eq!((&file[..2], file.long(10), file.len()), (&b"BM"[..], Some(14 + 40 + 16), 14 + 40 + 16 + 3));
    }

    #[test]
    fn damaged_files_bring_nothing_down() {
        let mut making = Making::new();
        let all = making.write("some words\r", false);
        making.point(1, &styles(&[(1, NONE, &[], &[0x43, 0x4A, 24, 0])]));
        making.page(12, &[(all.0, looks(&[0x35, 8, 1]))], all.1);
        making.page(13, &[(all.0, lines(0, &[]))], all.1);
        let (text, table) = (making.text.clone(), making.table.clone());
        assert!(read(&making.done()).is_ok());
        let mut chance = 7u32;
        for _ in 0..3000 {
            let (mut text, mut table) = (text.clone(), table.clone());
            for _ in 0..6 {
                chance = chance.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let at = chance as usize >> 8;
                if chance & 0x40 == 0 { text[at % 0x400] = chance as u8 } else { let count = table.len(); table[at % count] = chance as u8 }
            }
            let _ = Reader::new(&text, &table, &text).map(Reader::document);
        }
    }

    /// `DOC=file cargo test -p kwrite -- --ignored --nocapture old_files`
    #[test]
    #[ignore]
    fn old_files_are_read() {
        let bytes = std::fs::read(std::env::var("DOC").unwrap()).unwrap();
        let document = read(&bytes).unwrap();
        println!("{:?} {:?}", document.sheet, document.lost);
        for block in &document.blocks {
            match block {
                Block::Line(line) => println!("{:?} {:?}", line.form, line.pieces),
                Block::Table(rows) => rows.iter().for_each(|row| println!("ROW {} {:?}", row.left, row.cells)),
            }
        }
    }
}
