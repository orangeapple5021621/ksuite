//! Rich text, which is what Windows' editor speaks.

use crate::lists::{link_of, Counts, Level, Sign};
use crate::model::*;
use std::collections::HashMap;
use std::fmt::Write;

const SYMBOL: &str = "Symbol";

/// Numbers fonts and colours as they come up.
struct Writer {
    out: String,
    fonts: Vec<String>,
    inks: Vec<u32>,
}

/// A whole document. Its last line is ended as well, or Windows' editor would forget how that is set.
pub fn write(document: &Document) -> Vec<u8> {
    written(document, true)
}

/// Something that is put into a line, which goes on behind it.
pub fn part(document: &Document) -> Vec<u8> {
    written(document, false)
}

fn written(document: &Document, is_whole: bool) -> Vec<u8> {
    let mut writer = Writer { out: String::new(), fonts: vec![Look::default().font, SYMBOL.into()], inks: Vec::new() };
    let last = document.blocks.len().saturating_sub(1);
    for (at, block) in document.blocks.iter().enumerate() {
        match block {
            Block::Line(line) => {
                writer.line(line, false);
                writer.out.push_str(if at < last || is_whole { "\\par\n" } else { "" });
            }
            Block::Table(rows) => {
                rows.iter().for_each(|row| writer.row(row));
                writer.out.push_str("\\pard\n");
            }
        }
    }
    let Sheet { w, h, left, right, top, bottom } = document.sheet;
    let mut all = String::from("{\\rtf1\\ansi\\ansicpg1252\\deff0\\uc1{\\fonttbl");
    for (at, font) in writer.fonts.iter().enumerate() {
        let _ = write!(all, "{{\\f{at}\\fnil\\fcharset{} {};}}", if is_symbol(font) { 2 } else { 0 }, escaped(&font.replace(';', "")));
    }
    all.push_str("}{\\colortbl ;");
    for ink in &writer.inks {
        let _ = write!(all, "\\red{}\\green{}\\blue{};", ink >> 16 & 255, ink >> 8 & 255, ink & 255);
    }
    let _ = write!(all, "}}\\paperw{w}\\paperh{h}\\margl{left}\\margr{right}\\margt{top}\\margb{bottom}\n{}}}", writer.out);
    all.into_bytes()
}

fn is_symbol(font: &str) -> bool {
    ["symbol", "wingdings", "webdings", "marlett"].iter().any(|known| font.to_lowercase().starts_with(known)) && font != "Segoe UI Symbol"
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '\\' | '{' | '}' => out.extend(['\\', letter]),
            '\t' => out.push_str("\\tab "),
            '\n' => out.push_str("\\line "),
            '\u{C}' => out.push_str("\\page "),
            '\u{A0}' => out.push_str("\\~"),
            '\u{AD}' => out.push_str("\\-"),
            ' '..='~' => out.push(letter),
            _ if letter.is_control() => {}
            _ => letter.encode_utf16(&mut [0; 2]).iter().for_each(|unit| _ = write!(out, "\\u{}?", *unit as i16)),
        }
    }
    out
}

fn number(list: &mut Vec<u32>, ink: u32) -> usize {
    let at = list.iter().position(|known| *known == ink).unwrap_or_else(|| {
        list.push(ink);
        list.len() - 1
    });
    at + 1
}

impl Writer {
    fn font(&mut self, font: &str) -> usize {
        self.fonts.iter().position(|known| known == font).unwrap_or_else(|| {
            self.fonts.push(font.into());
            self.fonts.len() - 1
        })
    }

    fn line(&mut self, line: &Line, is_in_table: bool) {
        let form = &line.form;
        self.out.push_str(if is_in_table { "\\pard\\intbl" } else { "\\pard" });
        self.mark(&form.mark);
        self.out.push_str(match form.side {
            Side::Left => "\\ql",
            Side::Centre => "\\qc",
            Side::Right => "\\qr",
            Side::Both => "\\qj",
        });
        for (word, value) in [("li", form.left), ("ri", form.right), ("fi", form.first), ("sb", form.before), ("sa", form.after)] {
            if value != 0 {
                let _ = write!(self.out, "\\{word}{value}");
            }
        }
        let _ = match form.gap {
            None | Some(Gap::Times(240)) => Ok(()),
            Some(Gap::Times(by)) => write!(self.out, "\\sl{by}\\slmult1"),
            Some(Gap::Exactly(high)) => write!(self.out, "\\sl-{high}\\slmult0"),
            Some(Gap::AtLeast(high)) => write!(self.out, "\\sl{high}\\slmult0"),
        };
        for (side, at) in &form.tabs {
            let how = match side {
                Side::Centre => "\\tqc",
                Side::Right => "\\tqr",
                _ => "",
            };
            let _ = write!(self.out, "{how}\\tx{at}");
        }
        let last = line.pieces.iter().rev().find_map(|piece| if let Piece::Text(_, look) = piece { Some((look.font.clone(), look.size)) } else { None });
        let (font, size) = last.or(line.bare.clone()).unwrap_or((Look::default().font, Look::default().size));
        let font = self.font(&font);
        let _ = write!(self.out, "\\plain\\f{font}\\fs{size} ");
        if form.new_page {
            // Windows' editor knows new pages only as a letter.
            self.out.push_str("\\page ");
        }
        for piece in &line.pieces {
            match piece {
                Piece::Text(text, look) => self.text(text, look),
                Piece::Picture(picture) => self.picture(picture),
            }
        }
    }

    fn mark(&mut self, mark: &Mark) {
        let _ = match mark {
            Mark::None => Ok(()),
            Mark::Dot => write!(self.out, "{{\\pntext\\f1\\'B7\\tab}}{{\\*\\pn\\pnlvlblt\\pnf1\\pnindent0{{\\pntxtb\\'B7}}}}"),
            Mark::Number(count, at, after) => {
                let how = match count {
                    Count::Digits => "pndec",
                    Count::Small => "pnlcltr",
                    Count::Large => "pnucltr",
                    Count::SmallRoman => "pnlcrm",
                    Count::LargeRoman => "pnucrm",
                };
                write!(self.out, "{{\\pntext {}{after}\\tab}}{{\\*\\pn\\pnlvlbody\\pnf0\\pnindent0\\pnstart{at}\\{how}{{\\pntxta{after}}}}}", count.write(*at))
            }
        };
    }

    fn text(&mut self, text: &str, look: &Look) {
        let mut how = format!("\\f{}\\fs{}", self.font(&look.font), look.size);
        for (is_on, word) in [(look.bold, "\\b"), (look.italic, "\\i"), (look.under, "\\ul"), (look.through, "\\strike"), (look.raised > 0, "\\super"), (look.raised < 0, "\\sub"), (look.hidden, "\\v")] {
            how.push_str(if is_on { word } else { "" });
        }
        for (ink, word) in [(look.ink, "cf"), (look.back, "highlight")] {
            if let Some(ink) = ink {
                let _ = write!(how, "\\{word}{}", number(&mut self.inks, ink));
            }
        }
        let text = escaped(text);
        let _ = match &look.link {
            Some(link) => write!(self.out, "{{\\field{{\\*\\fldinst{{HYPERLINK \"{}\"}}}}{{\\fldrslt{{{how} {text}}}}}}}", escaped(&link.replace('"', "%22"))),
            None => write!(self.out, "{{{how} {text}}}"),
        };
    }

    fn picture(&mut self, picture: &Picture) {
        let kind = match picture.kind {
            Kind::Png => "pngblip",
            Kind::Jpeg => "jpegblip",
            Kind::Emf => "emfblip",
            Kind::Wmf => "wmetafile8",
        };
        // The size as drawn, in hundredths of a millimetre, and the one that is wanted.
        let real = |long: i32| long as i64 * 2540 / INCH as i64;
        let _ = write!(self.out, "{{\\pict\\{kind}\\picw{}\\pich{}\\picwgoal{}\\pichgoal{} ", real(picture.w), real(picture.h), picture.w, picture.h);
        // Rich text knows this kind without the header that files have.
        let bytes = if picture.kind == Kind::Wmf && picture.bytes.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) { picture.bytes.get(22..).unwrap_or_default() } else { &picture.bytes };
        self.out.reserve(bytes.len() * 2 + 1);
        for byte in bytes {
            let digit = |half: u8| char::from(b"0123456789abcdef"[half as usize]);
            self.out.extend([digit(byte >> 4), digit(byte & 15)]);
        }
        self.out.push('}');
    }

    fn row(&mut self, row: &Row) {
        let _ = write!(self.out, "\\trowd\\trgaph108\\trleft{}", row.left);
        let mut edge = row.left;
        for cell in &row.cells {
            if cell.has_frame {
                for side in ["l", "t", "r", "b"] {
                    let _ = write!(self.out, "\\clbrdr{side}\\brdrs\\brdrw10");
                }
            }
            if let Some(back) = cell.back {
                let at = number(&mut self.inks, back);
                let _ = write!(self.out, "\\clcbpat{at}");
            }
            self.out.push_str(if cell.goes_on { "\\clvmrg" } else if cell.begins { "\\clvmgf" } else { "" });
            edge += cell.w.max(60);
            let _ = write!(self.out, "\\cellx{edge}");
        }
        self.out.push('\n');
        for cell in &row.cells {
            for (at, line) in cell.lines.iter().enumerate() {
                self.line(line, true);
                self.out.push_str(if at + 1 == cell.lines.len() { "" } else { "\\par\n" });
            }
            if cell.lines.is_empty() {
                self.out.push_str("\\pard\\intbl ");
            }
            self.out.push_str("\\cell\n");
        }
        self.out.push_str("\\row\n");
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Into {
    Text,
    Nothing,
    Fonts,
    Inks,
    Picture,
    /// The words that say where a link leads.
    Link,
    /// The number of a list, and what follows it.
    Mark,
    After,
    /// Word's lists, what stands in front of a line of a level, and the numbers that the lines call them by.
    Lists,
    Level,
    Calls,
}

#[derive(Clone)]
struct State {
    into: Into,
    look: Look,
    form: Form,
    /// How many letters stand in for one that old programs do not know.
    skips: usize,
    is_in_table: bool,
    font: i32,
    /// The list that the line belongs to by its number, and how deep in it.
    list: (i32, usize),
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    state: State,
    before: Vec<State>,
    fonts: HashMap<i32, (String, u32)>,
    usual: i32,
    inks: Vec<Option<u32>>,
    ink: Option<u32>,
    document: Document,
    line: Line,
    /// Letters of an old code that belong together.
    raw: Vec<u8>,
    half: Option<u16>,
    skip: usize,
    link: String,
    hex: String,
    kind: Option<Kind>,
    goal: (i32, i32),
    /// In hundredths.
    shrunk: (i32, i32),
    lists: Vec<List>,
    /// The name of a list and its levels, for each number that lines call it by.
    called: HashMap<i32, (String, Vec<Level>)>,
    call: i32,
    counts: Counts,
    cells: Vec<Cell>,
    lines: Vec<Line>,
    row: Row,
    cell: Cell,
    is_edge: bool,
}

#[derive(Default)]
struct List {
    id: i32,
    levels: Vec<Level>,
}

pub fn read(bytes: &[u8]) -> Document {
    let state = State { into: Into::Text, look: Look::default(), form: Form::default(), skips: 1, is_in_table: false, font: 0, list: (0, 0) };
    let mut reader = Reader {
        bytes,
        at: 0,
        state,
        before: Vec::new(),
        fonts: HashMap::new(),
        usual: 0,
        inks: Vec::new(),
        ink: None,
        document: Document::default(),
        line: Line::default(),
        raw: Vec::new(),
        half: None,
        skip: 0,
        link: String::new(),
        hex: String::new(),
        kind: None,
        goal: (0, 0),
        shrunk: (100, 100),
        lists: Vec::new(),
        called: HashMap::new(),
        call: 0,
        counts: Counts::default(),
        cells: Vec::new(),
        lines: Vec::new(),
        row: Row::default(),
        cell: Cell::default(),
        is_edge: false,
    };
    reader.run();
    reader.document
}

/// How a level counts, by Word's numbers.
fn sign_of(kind: i32) -> Sign {
    match kind {
        1 => Sign::Count(Count::LargeRoman),
        2 => Sign::Count(Count::SmallRoman),
        3 => Sign::Count(Count::Large),
        4 => Sign::Count(Count::Small),
        23 => Sign::Dot,
        255 => Sign::None,
        _ => Sign::Count(Count::Digits),
    }
}

/// The text of a level, which begins with its length and holds the numbers of levels as letters 0 to 8.
fn level_text(told: &str) -> String {
    let mut letters = told.chars();
    let long = letters.next().map_or(0, |letter| letter as usize);
    letters.take(long).fold(String::new(), |text, letter| if letter < '\u{9}' { format!("{text}%{}", letter as u32 + 1) } else { format!("{text}{letter}") })
}

/// The code page of the letters of a font.
fn page_of(charset: i32) -> u32 {
    match charset {
        128 => 932,
        129 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        2 => 42,
        _ => 1252,
    }
}

impl Reader<'_> {
    fn run(&mut self) {
        while let Some(&byte) = self.bytes.get(self.at) {
            self.at += 1;
            if !(byte == b'\\' && self.bytes.get(self.at) == Some(&b'\'')) {
                self.settle();
            }
            match byte {
                b'{' => {
                    self.skip = 0;
                    self.before.push(self.state.clone());
                }
                b'}' => self.leave(),
                b'\\' => self.word(),
                b'\r' | b'\n' | 0 => {}
                _ if self.skip > 0 => self.skip -= 1,
                _ => self.letter(byte as char),
            }
        }
        self.settle();
        if !self.line.pieces.is_empty() || self.document.blocks.is_empty() {
            self.end_line();
        }
    }

    /// A group ends, and with it everything that was set in it.
    fn leave(&mut self) {
        if self.before.len() == 1 && self.state.into == Into::Text && !self.line.pieces.is_empty() {
            // The last line, whose form ends with the group.
            self.end_line();
        }
        let Some(before) = self.before.pop() else { return };
        let ended = std::mem::replace(&mut self.state, before);
        if ended.into == self.state.into {
            return;
        }
        match ended.into {
            Into::Link => {
                let link = std::mem::take(&mut self.link);
                self.state.look.link = link_of(&link);
            }
            Into::Picture => {
                let hex = std::mem::take(&mut self.hex);
                let digits: Vec<u8> = hex.chars().filter_map(|digit| digit.to_digit(16)).map(|digit| digit as u8).collect();
                let bytes: Vec<u8> = digits.chunks_exact(2).map(|pair| pair[0] << 4 | pair[1]).collect();
                if let Some(kind) = self.kind.take().filter(|_| !bytes.is_empty()) {
                    self.line.pieces.push(Piece::Picture(Picture { kind, bytes, w: self.goal.0 * self.shrunk.0 / 100, h: self.goal.1 * self.shrunk.1 / 100 }));
                }
            }
            Into::Mark => self.state.form.mark = ended.form.mark,
            Into::After => self.state.form.mark = ended.form.mark,
            Into::Level => {
                if let Some(level) = self.lists.last_mut().and_then(|list| list.levels.last_mut()) {
                    level.text = level_text(&level.text);
                }
            }
            _ => {}
        }
    }

    fn letter(&mut self, letter: char) {
        match self.state.into {
            Into::Text => {
                let look = self.state.look.clone();
                self.line.write(letter.encode_utf8(&mut [0; 4]), &look);
            }
            Into::Fonts if letter != ';' => self.fonts.entry(self.state.font).or_default().0.push(letter),
            Into::Inks if letter == ';' => self.inks.push(self.ink.take()),
            Into::Picture => self.hex.push(letter),
            Into::Link => self.link.push(letter),
            Into::After => {
                if let Mark::Number(_, _, after) = &mut self.state.form.mark {
                    *after = letter;
                }
            }
            Into::Level => {
                if let Some(level) = self.lists.last_mut().and_then(|list| list.levels.last_mut()) {
                    level.text.push(letter);
                }
            }
            _ => {}
        }
    }

    /// Turns letters of an old code into those of today.
    fn settle(&mut self) {
        if self.raw.is_empty() {
            return;
        }
        let raw = std::mem::take(&mut self.raw);
        let page = if self.state.into == Into::Text { self.fonts.get(&self.state.font).map_or(1252, |(_, page)| *page) } else { 1252 };
        kit::old::read(page, &raw).unwrap_or_default().chars().for_each(|letter| self.letter(letter));
    }

    fn word(&mut self) {
        let rest = &self.bytes[self.at..];
        let Some(&first) = rest.first() else { return };
        if !first.is_ascii_alphabetic() {
            self.at += 1;
            return self.sign(first);
        }
        let long = rest.iter().take_while(|byte| byte.is_ascii_alphabetic()).count();
        let word = std::str::from_utf8(&rest[..long]).unwrap_or_default();
        let digits = &rest[long..];
        let many = digits.iter().enumerate().take_while(|(at, byte)| byte.is_ascii_digit() || (*at == 0 && **byte == b'-')).count();
        let value: Option<i32> = std::str::from_utf8(&digits[..many]).ok().and_then(|digits| digits.parse().ok());
        self.at += long + many + (digits.get(many) == Some(&b' ')) as usize;
        self.does(word, value);
    }

    fn sign(&mut self, sign: u8) {
        match sign {
            b'\'' => {
                let digits = self.bytes.get(self.at..self.at + 2).and_then(|digits| std::str::from_utf8(digits).ok());
                self.at = (self.at + 2).min(self.bytes.len());
                match digits.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
                    _ if self.skip > 0 => self.skip -= 1,
                    Some(byte) => self.raw.push(byte),
                    None => {}
                }
            }
            // What follows may be skipped by whoever does not know it, and is known here by its name alone.
            b'*' => self.state.into = if self.state.into == Into::Nothing { Into::Nothing } else { self.starred() },
            b'~' => self.letter('\u{A0}'),
            b'-' => self.letter('\u{AD}'),
            b'_' => self.letter('\u{2011}'),
            b'\r' | b'\n' => self.does("par", None),
            _ => self.letter(sign as char),
        }
    }

    fn starred(&self) -> Into {
        let rest = &self.bytes[self.at..];
        let known = ["\\fldinst", "\\pn", "\\shppict", "\\listtable", "\\listoverridetable"].iter().any(|word| rest.starts_with(word.as_bytes()) && !rest.get(word.len()).is_some_and(u8::is_ascii_alphabetic));
        if known { self.state.into } else { Into::Nothing }
    }

    fn does(&mut self, word: &str, value: Option<i32>) {
        if self.state.into == Into::Nothing {
            return;
        }
        let (number, is_on) = (value.unwrap_or(0), value != Some(0));
        let is_text = self.state.into == Into::Text;
        let state = &mut self.state;
        match word {
            "fonttbl" => state.into = Into::Fonts,
            "colortbl" => state.into = Into::Inks,
            "stylesheet" | "info" | "header" | "footer" | "headerl" | "headerr" | "headerf" | "footerl" | "footerr" | "footerf" | "footnote" | "pntext" | "nonshppict" | "generator" | "listtext" | "objdata" | "themedata" => state.into = Into::Nothing,
            "fldinst" => state.into = Into::Link,
            "pict" => {
                state.into = Into::Picture;
                (self.kind, self.goal, self.shrunk) = (None, (0, 0), (100, 100));
            }
            "bin" => {
                let end = self.at.saturating_add(number.max(0) as usize).min(self.bytes.len());
                if state.into == Into::Picture {
                    self.bytes[self.at..end].iter().for_each(|byte| _ = write!(self.hex, "{byte:02x}"));
                }
                self.at = end;
            }
            "pngblip" => self.kind = Some(Kind::Png),
            "jpegblip" => self.kind = Some(Kind::Jpeg),
            "emfblip" => self.kind = Some(Kind::Emf),
            "wmetafile" => self.kind = Some(Kind::Wmf),
            "picwgoal" => self.goal.0 = number,
            "pichgoal" => self.goal.1 = number,
            "picscalex" => self.shrunk.0 = number.clamp(1, 1000),
            "picscaley" => self.shrunk.1 = number.clamp(1, 1000),
            "deff" => self.usual = number,
            "f" if state.into == Into::Fonts => state.font = number,
            "fcharset" => self.fonts.entry(state.font).or_default().1 = page_of(number),
            "red" => self.ink = Some(self.ink.unwrap_or(0) | ((number & 255) as u32) << 16),
            "green" => self.ink = Some(self.ink.unwrap_or(0) | ((number & 255) as u32) << 8),
            "blue" => self.ink = Some(self.ink.unwrap_or(0) | (number & 255) as u32),
            "pn" => {
                state.into = Into::Mark;
                state.form.mark = Mark::Number(Count::Digits, 1, '.');
            }
            "pnlvlblt" => state.form.mark = Mark::Dot,
            "pntxta" if state.into == Into::Mark => state.into = Into::After,
            "pntxtb" => state.into = Into::Nothing,
            "pnstart" | "pndec" | "pnlcltr" | "pnucltr" | "pnlcrm" | "pnucrm" => {
                if let Mark::Number(count, at, _) = &mut state.form.mark {
                    match word {
                        "pnstart" => *at = number,
                        "pnlcltr" => *count = Count::Small,
                        "pnucltr" => *count = Count::Large,
                        "pnlcrm" => *count = Count::SmallRoman,
                        "pnucrm" => *count = Count::LargeRoman,
                        _ => *count = Count::Digits,
                    }
                }
            }
            "listtable" => state.into = Into::Lists,
            "listoverridetable" => state.into = Into::Calls,
            "levelnumbers" | "listname" | "liststylename" => state.into = Into::Nothing,
            "list" if state.into == Into::Lists => self.lists.push(List::default()),
            "listlevel" | "levelnfc" | "levelnfcn" | "levelstartat" | "leveltext" | "listid" if state.into == Into::Lists => {
                let Some(list) = self.lists.last_mut() else { return };
                match (word, list.levels.last_mut()) {
                    ("listlevel", _) => list.levels.push(Level { start: 1, ..Level::default() }),
                    ("listid", _) => list.id = number,
                    ("leveltext", Some(_)) => state.into = Into::Level,
                    ("levelstartat", Some(level)) => level.start = number,
                    (_, Some(level)) => level.sign = sign_of(number),
                    _ => {}
                }
            }
            "listid" if state.into == Into::Calls => self.call = number,
            "ls" if state.into == Into::Calls => {
                if let Some(list) = self.lists.iter().find(|list| list.id == self.call) {
                    let mut levels = list.levels.clone();
                    levels.resize(9, Level::default());
                    self.called.insert(number, (list.id.to_string(), levels));
                }
            }
            "u" => self.unit(number as i16 as u16),
            "uc" => state.skips = number.max(0) as usize,
            "paperw" => self.document.sheet.w = number,
            "paperh" => self.document.sheet.h = number,
            "margl" => self.document.sheet.left = number,
            "margr" => self.document.sheet.right = number,
            "margt" => self.document.sheet.top = number,
            "margb" => self.document.sheet.bottom = number,
            _ if !is_text => {}
            "f" => {
                state.font = number;
                state.look.font = self.fonts.get(&number).map_or_else(String::new, |(name, _)| name.clone());
            }
            "fs" => state.look.size = number,
            "plain" => {
                let usual = self.fonts.get(&self.usual).map(|(name, _)| name.clone());
                state.font = self.usual;
                state.look = Look { link: state.look.link.take(), size: 24, font: usual.unwrap_or_else(|| Look::default().font), ..Look::default() };
            }
            "b" => state.look.bold = is_on,
            "i" => state.look.italic = is_on,
            "ulnone" => state.look.under = false,
            "strike" | "striked" => state.look.through = is_on,
            "super" => state.look.raised = is_on as i8,
            "sub" => state.look.raised = -(is_on as i8),
            "nosupersub" => state.look.raised = 0,
            "v" => state.look.hidden = is_on,
            "cf" => state.look.ink = self.inks.get(number as usize).copied().flatten(),
            "highlight" | "cb" | "chcbpat" => state.look.back = self.inks.get(number as usize).copied().flatten(),
            // The colour of the line.
            "ulc" => {}
            _ if word.starts_with("ul") => state.look.under = is_on,
            "pard" => (state.form, state.is_in_table, state.list) = (Form::default(), false, (0, 0)),
            "ls" => state.list.0 = number,
            "ilvl" => state.list.1 = number.clamp(0, 8) as usize,
            "ql" => state.form.side = Side::Left,
            "qc" => state.form.side = Side::Centre,
            "qr" => state.form.side = Side::Right,
            "qj" => state.form.side = Side::Both,
            "li" | "lin" => state.form.left = number,
            "ri" | "rin" => state.form.right = number,
            "fi" => state.form.first = number,
            "sb" => state.form.before = number,
            "sa" => state.form.after = number,
            "sl" => state.form.gap = (number != 0).then(|| if number < 0 { Gap::Exactly(-number) } else { Gap::AtLeast(number) }),
            "slmult" if number == 1 => {
                if let Some(Gap::AtLeast(by) | Gap::Exactly(by)) = state.form.gap {
                    // Windows' editor cuts Word's usual 1.08 down to a twentieth, and nobody else has 1.05.
                    state.form.gap = Some(Gap::Times(if by == 252 { 259 } else { by }));
                }
            }
            "tqc" => state.form.tabs.push((Side::Centre, 0)),
            "tqr" | "tqdec" => state.form.tabs.push((Side::Right, 0)),
            "tx" => match state.form.tabs.last_mut() {
                Some((_, at)) if *at == 0 => *at = number,
                _ => state.form.tabs.push((Side::Left, number)),
            },
            "pagebb" => state.form.new_page = is_on,
            "intbl" => state.is_in_table = true,
            "tab" => self.letter('\t'),
            "line" => self.letter('\n'),
            "page" => self.letter('\u{C}'),
            "lquote" => self.letter('\u{2018}'),
            "rquote" => self.letter('\u{2019}'),
            "ldblquote" => self.letter('\u{201C}'),
            "rdblquote" => self.letter('\u{201D}'),
            "bullet" => self.letter('\u{2022}'),
            "endash" => self.letter('\u{2013}'),
            "emdash" => self.letter('\u{2014}'),
            "par" | "sect" => self.end_line(),
            "trowd" => (self.row, self.cell) = (Row::default(), Cell::default()),
            "trleft" => self.row.left = number,
            "clvmgf" => self.cell.begins = true,
            "clvmrg" => self.cell.goes_on = true,
            "clcbpat" => self.cell.back = self.inks.get(number as usize).copied().flatten(),
            "clbrdrt" | "clbrdrl" | "clbrdrb" | "clbrdrr" => self.is_edge = true,
            "brdrt" | "brdrl" | "brdrb" | "brdrr" | "trbrdrt" | "trbrdrl" | "trbrdrb" | "trbrdrr" | "trbrdrh" | "trbrdrv" => self.is_edge = false,
            "brdrs" | "brdrth" | "brdrdb" | "brdrdot" | "brdrdash" | "brdrdashsm" | "brdrdashd" | "brdrdashdd" | "brdrhair" | "brdrtriple" | "brdrsh" => {
                self.cell.has_frame |= self.is_edge;
            }
            "cellx" => {
                let taken = self.row.left + self.row.cells.iter().map(|cell| cell.w).sum::<i32>();
                let cell = std::mem::take(&mut self.cell);
                self.is_edge = false;
                self.row.cells.push(Cell { w: number - taken, ..cell });
            }
            "cell" | "nestcell" => {
                self.state.is_in_table = true;
                self.end_line();
                let lines = std::mem::take(&mut self.lines);
                self.cells.push(Cell { lines, ..Cell::default() });
            }
            "row" => self.end_row(),
            _ => {}
        }
    }

    /// Half of a letter or a whole one, after which those for old programs are skipped.
    fn unit(&mut self, unit: u16) {
        let units: Vec<u16> = self.half.take().into_iter().chain([unit]).collect();
        match String::from_utf16(&units) {
            Ok(text) => text.chars().for_each(|letter| self.letter(letter)),
            Err(_) if (0xD800..0xDC00).contains(&unit) => self.half = Some(unit),
            Err(_) => {}
        }
        self.skip = self.state.skips;
    }

    fn end_line(&mut self) {
        let mut line = std::mem::take(&mut self.line);
        line.form = self.state.form.clone();
        self.count(&mut line);
        if let Some(Piece::Text(text, _)) = line.pieces.first_mut().filter(|piece| matches!(piece, Piece::Text(text, _) if text.starts_with('\u{C}'))) {
            line.form.new_page = true;
            text.remove(0);
            if text.is_empty() {
                line.pieces.remove(0);
            }
        }
        if line.pieces.is_empty() {
            line.bare = Some((self.state.look.font.clone(), self.state.look.size));
        }
        // The next line counts on, unless it says something else.
        if let Mark::Number(_, number, _) = &mut self.state.form.mark {
            *number += 1;
        }
        if self.state.is_in_table {
            self.lines.push(line);
        } else {
            self.document.blocks.push(Block::Line(line));
        }
    }

    /// Lines of Word's lists say only which list they are in.
    fn count(&mut self, line: &mut Line) {
        let Some((name, levels)) = self.called.get(&self.state.list.0).filter(|_| line.form.mark == Mark::None) else { return };
        let (mut front, mut form) = (Line::default(), std::mem::take(&mut line.form));
        self.counts.mark(name, levels, self.state.list.1, &mut form, &mut front, &self.state.look);
        front.pieces.append(&mut line.pieces);
        (line.pieces, line.form) = (front.pieces, form);
    }

    fn end_row(&mut self) {
        let told = self.row.clone();
        let cells = std::mem::take(&mut self.cells).into_iter().enumerate();
        let cells: Vec<Cell> = cells.map(|(at, cell)| Cell { lines: cell.lines, ..told.cells.get(at).cloned().unwrap_or(Cell { w: 1500, ..Cell::default() }) }).collect();
        let row = Row { left: told.left, cells };
        match self.document.blocks.last_mut() {
            Some(Block::Table(rows)) => rows.push(row),
            _ => self.document.blocks.push(Block::Table(vec![row])),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A document with everything in it.
    pub fn everything() -> Document {
        let plain = Look::default();
        let line = |text: &str, look: &Look, form: Form| Block::Line(Line { form, pieces: vec![Piece::Text(text.into(), look.clone())], bare: None });
        let mark = |mark: Mark| Form { mark, left: 720, first: -360, ..Form::default() };
        let cell = |text: &str, back: Option<u32>| Cell { w: 3000, lines: vec![Line { pieces: vec![Piece::Text(text.into(), Look::default())], ..Line::default() }], back, has_frame: true, ..Cell::default() };
        Document {
            blocks: vec![
                line("A title {with} back\\slashes", &Look { font: "Georgia".into(), size: 40, bold: true, ink: Some(0x2F5496), ..plain.clone() }, Form { side: Side::Centre, after: 160, ..Form::default() }),
                Block::Line(Line {
                    form: Form { side: Side::Both, first: 300, gap: Some(Gap::Times(276)), tabs: vec![(Side::Right, 4000)], ..Form::default() },
                    pieces: vec![
                        Piece::Text("Grüße, \u{4F60}\u{597D} \u{1F600}\tand ".into(), plain.clone()),
                        Piece::Text("more".into(), Look { italic: true, under: true, through: true, raised: 1, back: Some(0xFFFF00), ..plain.clone() }),
                        Piece::Text(" to read".into(), Look { link: Some("https://example.com/a?b=1".into()), ink: Some(0x0000FF), under: true, ..plain.clone() }),
                        Piece::Text("\nbelow".into(), plain.clone()),
                    ],
                    bare: None,
                }),
                line("one", &plain, mark(Mark::Dot)),
                line("two", &plain, mark(Mark::Number(Count::Digits, 1, '.'))),
                line("three", &plain, mark(Mark::Number(Count::Small, 3, ')'))),
                Block::Table(vec![Row { left: 0, cells: vec![cell("a", Some(0xDDEEFF)), cell("b", None)] }, Row { left: 0, cells: vec![cell("c", None), cell("d", None)] }]),
                Block::Line(Line { pieces: vec![Piece::Picture(Picture { kind: Kind::Png, bytes: vec![0x89, b'P', b'N', b'G', 1, 2, 255], w: 1440, h: 720 })], ..Line::default() }),
                Block::Line(Line { bare: Some(("Georgia".into(), 60)), ..Line::default() }),
                line("The end", &plain, Form { new_page: true, ..Form::default() }),
            ],
            sheet: Sheet { left: 1000, ..Sheet::default() },
            lost: Vec::new(),
        }
    }

    #[test]
    fn everything_survives_the_way_there_and_back() {
        let document = everything();
        let back = read(&write(&document));
        for (one, other) in document.blocks.iter().zip(&back.blocks) {
            assert_eq!(one, other);
        }
        assert_eq!(document, back);
    }

    #[test]
    fn lists_of_word_and_libreoffice_are_read() {
        let level = |kind: i32, text: &str| format!(r"{{\listlevel\levelnfc{kind}\leveljc0\levelstartat1\levelfollow0{{\leveltext {text};}}{{\levelnumbers\'01;}}\fi-360\li720}}");
        let lists = format!(
            r"{{\*\listtable{{\list\listtemplateid1{}{{\listname ;}}\listid7}}{{\list{}{}\listid8}}}}{{\*\listoverridetable{{\listoverride\listid7\listoverridecount0\ls1}}{{\listoverride\listid8\ls2}}}}",
            level(23, r"\'01\u61623 ?"),
            level(0, r"\'02\'00."),
            level(0, r"\'04\'00.\'01."),
        );
        let text = format!(r"{{\rtf1\deff3{{\fonttbl{{\f3 Arial;}}}}{lists}\pard\plain{{\listtext x\tab}}\ilvl0\ls1\fi-360\li720 dot\par\pard\ls2\ilvl0 one\par\pard\ls2\ilvl1 deep\par\pard\ls2\ilvl0 two\par\pard{{\ul\ulc0 under}} none\par}}");
        let document = read(text.as_bytes());
        let lines: Vec<&Line> = document.blocks.iter().filter_map(|block| if let Block::Line(line) = block { Some(line) } else { None }).collect();
        let number = |at| Mark::Number(Count::Digits, at, '.');
        assert_eq!(lines.iter().map(|line| line.form.mark.clone()).collect::<Vec<_>>(), [Mark::Dot, number(1), Mark::None, number(2), Mark::None]);
        assert_eq!(lines.iter().map(|line| line.text()).collect::<Vec<_>>(), ["dot", "one", "1.1.\tdeep", "two", "under none"]);
        assert!(matches!(&lines[0].pieces[0], Piece::Text(_, look) if look.font == "Arial"));
        assert!(matches!(&lines[4].pieces[0], Piece::Text(text, look) if text == "under" && look.under));
    }

    #[test]
    fn frames_and_pictures_say_how_they_are() {
        let text = r"{\rtf1\trowd\clbrdrt\brdrnone\cellx1000\clbrdrt\brdrw10\brdrs\cellx2000\pard\intbl a\cell b\cell\row\pard{\pict\pngblip\picwgoal400\pichgoal200\picscalex50\bin3 }}{\par}";
        let document = read(text.as_bytes());
        let Some(Block::Table(rows)) = document.blocks.first() else { panic!("no table") };
        assert_eq!(rows[0].cells.iter().map(|cell| cell.has_frame).collect::<Vec<_>>(), [false, true]);
        let Some(Block::Line(line)) = document.blocks.get(1) else { panic!("no line") };
        assert_eq!(line.pieces, [Piece::Picture(Picture { kind: Kind::Png, bytes: b"}}{".to_vec(), w: 200, h: 200 })]);
    }

    #[test]
    fn lists_count_on() {
        let list = r"\pard{\pntext 1.\tab}{\*\pn\pnlvlbody\pnstart1\pndec{\pntxta.}}a\par{\pntext 2.\tab}b\par\pard c\par";
        let document = read(format!(r"{{\rtf1 {list}{list}}}").as_bytes());
        let marks: Vec<Mark> = document.blocks.iter().filter_map(|block| if let Block::Line(line) = block { Some(line.form.mark.clone()) } else { None }).collect();
        let number = |at| Mark::Number(Count::Digits, at, '.');
        assert_eq!(marks, [number(1), number(2), Mark::None, number(1), number(2), Mark::None]);
    }

    #[test]
    fn old_letters_are_read() {
        let text = |rtf: &str| read(rtf.as_bytes()).blocks.iter().filter_map(|block| if let Block::Line(line) = block { Some(line.text()) } else { None }).collect::<Vec<_>>();
        assert_eq!(text(r"{\rtf1\ansi{\fonttbl{\f0 Arial;}{\f1\fcharset204 Arial;}{\f2\fcharset128 Gothic;}}\f0 Gr\'fc\'dfe\par\f1\'cf\'f0\'e8\'e2\'e5\'f2\par\f2\'93\'fa\'96\'7b}"), ["Grüße", "Привет", "日本"]);
        assert_eq!(text(r"{\rtf1\uc1{\*\unknown secret}{\info{\title hidden}}A\u8364 ?B\line C\~D}"), ["A€B\nC\u{A0}D"]);
        assert_eq!(text("{\\rtf1 one\\par\r\ntwo\\par}"), ["one", "two"]);
    }

    #[test]
    fn damaged_text_does_no_harm() {
        let whole = write(&everything());
        for cut in (0..whole.len()).step_by(7) {
            read(&whole[..cut]);
            let mut bent = whole.clone();
            bent[cut] = b'}';
            read(&bent);
            bent[cut] = b'\\';
            read(&bent);
        }
    }
}
