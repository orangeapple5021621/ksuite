//! Web pages as documents that can be put on paper. Programs in them never run.

use crate::css::{self, colour, length, Place, Rule};
use crate::dom::{self, Node, Part};
use kit::text::usual_font;
use kwrite::model::{Block, Cell, Count, Document, Form, Line, Look, Mark, Piece, Row, Side};
use kwrite::picture;

/// Stands where a link into the page leads, until the page is shown.
pub const HERE: char = '\u{E0F1}';
const LINK: u32 = 0x0B57D0;
const QUIET: u32 = 0x70757A;
/// How large letters are where nobody says so, and what shares of that are shares of. In half points.
const USUAL: f32 = 22.0;
const WHOLE: f32 = 24.0;
const SMALLEST: f32 = 15.0;
const INDENT: i32 = 420;
/// Around what is in a cell.
const CELL: i32 = 220;

pub struct Page {
    pub document: Document,
    /// Pictures that could not be had, by their addresses.
    pub missing: Vec<String>,
    /// Pages that belong into frames of this one.
    pub frames: Vec<String>,
}

pub struct Reader<'a> {
    /// Fetches a picture or a style sheet by the address in the page.
    pub get: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// What a link into the page names.
    pub mark: Option<&'a str>,
    /// Help pages hide what a program in them would open again.
    pub shows_hidden: bool,
}

#[derive(Clone)]
struct State {
    look: Look,
    size: f32,
    is_usual: bool,
    side: Side,
    left: i32,
    before: i32,
    after: i32,
    is_kept: bool,
    behind: Option<u32>,
    list: Option<(bool, Count)>,
}

/// What an element says that its state does not hold.
struct Told {
    is_hidden: bool,
    has_frame: bool,
    width: Option<String>,
}

struct Work<'a> {
    reader: &'a Reader<'a>,
    rules: Vec<Rule>,
    path: Vec<Place>,
    blocks: Vec<Block>,
    line: Line,
    /// The next letters begin a line, or follow a space.
    is_loose: bool,
    /// Something wants a line of its own even if nothing is in it.
    is_wanted: bool,
    numbers: Vec<i32>,
    mark: Mark,
    width: i32,
    missing: Vec<String>,
}

pub fn read(text: &str, reader: &Reader) -> Page {
    let page = dom::parse(text);
    let sheet = kwrite::file::usual_sheet();
    let mut rules = Vec::new();
    let mut found = Vec::new();
    page.all(&["style", "link"], &mut found);
    for node in found {
        if node.name == "style" {
            css::parse(&node.text(), &mut rules);
        } else if node.get("rel").is_some_and(|what| what.to_lowercase().split_whitespace().any(|word| word == "stylesheet")) {
            if let Some(sheet) = node.get("href").and_then(|address| (reader.get)(address)) {
                css::parse(&String::from_utf8_lossy(&sheet), &mut rules);
            }
        }
    }
    let mut frames = Vec::new();
    page.all(&["frame", "iframe"], &mut frames);
    let look = Look { font: usual_font().into(), ..Look::default() };
    let state = State { look, size: USUAL, is_usual: true, side: Side::Left, left: 0, before: 0, after: 0, is_kept: false, behind: None, list: None };
    let width = sheet.w - sheet.left - sheet.right;
    let mut work = Work { reader, rules, path: Vec::new(), blocks: Vec::new(), line: Line::default(), is_loose: true, is_wanted: false, numbers: Vec::new(), mark: Mark::None, width, missing: Vec::new() };
    work.inside(&page, &state);
    work.end(&state);
    let mut blocks = work.blocks;
    while matches!(blocks.last(), Some(Block::Line(line)) if line.pieces.is_empty()) {
        blocks.pop();
    }
    Page {
        document: Document { blocks, sheet, lost: Vec::new() },
        missing: work.missing,
        frames: frames.iter().filter_map(|frame| frame.get("src")).map(String::from).collect(),
    }
}

/// A text in one row.
pub fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_block(name: &str) -> bool {
    const BLOCKS: [&str; 35] = [
        "address", "article", "aside", "blockquote", "body", "caption", "center", "dd", "details", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "legend", "li", "main", "nav", "p", "pre", "section", "summary", "ul", "ol",
    ];
    BLOCKS.contains(&name)
}

/// What is not on the page.
fn is_silent(node: &Node) -> bool {
    const SILENT: [&str; 16] = ["script", "style", "title", "head", "link", "meta", "base", "input", "select", "textarea", "param", "template", "applet", "map", "xml", "button-icon"];
    // The buttons that Microsoft's help puts into its pages.
    let is_control = node.name == "object" && (node.get("classid").is_some() || node.get("type").is_some_and(|kind| kind.contains("oleobject") || kind.contains("sitemap")));
    SILENT.contains(&node.name.as_str()) || is_control
}

/// Whether letters of that colour cannot be read on white.
fn is_pale(ink: u32) -> bool {
    let part = |by: u32| (ink >> by & 255) as f32;
    part(16) * 0.299 + part(8) * 0.587 + part(0) * 0.114 > 170.0
}

/// The first of the fonts that is no kind of font but one, or what stands for its kind.
fn font(list: &str) -> Option<String> {
    let first = list.split(',').next()?.trim().trim_matches(['"', '\'']).to_string();
    Some(match first.to_lowercase().as_str() {
        "" | "inherit" | "initial" => return None,
        "sans-serif" | "system-ui" | "-apple-system" | "blinkmacsystemfont" | "ui-sans-serif" | "helvetica neue" | "helvetica" | "roboto" | "open sans" => usual_font().into(),
        "serif" | "times" => "Times New Roman".into(),
        "monospace" | "ui-monospace" | "courier" | "monaco" | "menlo" => "Consolas".into(),
        _ if first.starts_with("var(") => return None,
        _ => first,
    })
}

impl State {
    fn resize(&mut self, size: f32) {
        (self.size, self.is_usual) = (size, false);
        self.look.size = size.max(SMALLEST).round().min(400.0) as i32;
    }

    fn scale(&mut self, by: f32) {
        let from = if self.is_usual { WHOLE } else { self.size };
        self.resize(from * by);
    }

    /// What an element is by itself, before anybody says anything about it.
    fn become_what(&mut self, node: &Node) {
        let name = node.name.as_str();
        if is_block(name) {
            (self.before, self.after) = (0, 0);
        }
        let apart = 150;
        match name {
            "b" | "strong" | "dt" => self.look.bold = true,
            "th" => (self.look.bold, self.side) = (true, Side::Centre),
            "i" | "em" | "cite" | "var" | "dfn" | "address" => self.look.italic = true,
            "u" | "ins" => self.look.under = true,
            "s" | "strike" | "del" => self.look.through = true,
            "sup" => self.look.raised = 1,
            "sub" => self.look.raised = -1,
            "small" => self.scale(0.84),
            "big" => self.scale(1.2),
            "code" | "tt" | "kbd" | "samp" => self.look.font = "Consolas".into(),
            "pre" | "xmp" => (self.is_kept, self.look.font, self.before, self.after) = (true, "Consolas".into(), apart, apart),
            "center" => self.side = Side::Centre,
            "mark" => self.look.back = Some(0xFFF59D),
            "p" => (self.before, self.after) = (0, apart),
            "blockquote" => (self.left, self.after) = (self.left + INDENT, apart),
            "dd" => self.left += INDENT,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let at = (name.as_bytes()[1] - b'1') as usize;
                self.look.bold = true;
                self.scale([1.7, 1.4, 1.15, 1.0, 0.9, 0.8][at]);
                (self.before, self.after) = ([240, 220, 180, 150, 120, 120][at], 110);
            }
            "ul" | "ol" | "dir" | "menu" => {
                self.left += INDENT;
                self.after = if self.list.is_none() { apart } else { 0 };
                let count = match node.get("type") {
                    Some("a") => Count::Small,
                    Some("A") => Count::Large,
                    Some("i") => Count::SmallRoman,
                    Some("I") => Count::LargeRoman,
                    _ => Count::Digits,
                };
                self.list = Some((name == "ol", count));
            }
            "font" => {
                if let Some(ink) = node.get("color").and_then(colour) {
                    self.look.ink = ink;
                }
                if let Some(font) = node.get("face").and_then(font) {
                    self.look.font = font;
                }
                let size = node.get("size").map(str::trim).unwrap_or_default();
                let step = size.parse::<i32>().ok().map(|step| if size.starts_with(['+', '-']) { 3 + step } else { step });
                if let Some(step) = step {
                    self.resize([15.0, 16.0, 20.0, 24.0, 27.0, 36.0, 48.0][step.clamp(1, 7) as usize - 1]);
                }
            }
            "a" => {
                if let Some(to) = node.get("href").map(str::trim).filter(|to| !to.is_empty() && !to.to_lowercase().starts_with("javascript:")) {
                    (self.look.link, self.look.ink, self.look.under) = (Some(to.replace(['"', '\\'], "")), Some(LINK), true);
                }
            }
            _ => {}
        }
        match node.get("align").map(str::to_lowercase).as_deref() {
            // These say where they stand themselves, not what is in them.
            _ if ["img", "table"].contains(&name) => {}
            Some("center" | "middle") => self.side = Side::Centre,
            Some("right") => self.side = Side::Right,
            Some("left") => self.side = Side::Left,
            Some("justify") => self.side = Side::Both,
            _ => {}
        }
        if let Some(behind) = node.get("bgcolor").and_then(colour) {
            self.behind = behind;
        }
    }

    /// Returns whether it is to be seen at all.
    fn wear(&mut self, name: &str, value: &str) -> bool {
        let low = value.to_lowercase();
        let own = self.size * 10.0;
        match name {
            "color" => self.look.ink = colour(value).unwrap_or(self.look.ink),
            "background-color" => self.behind = colour(value).unwrap_or(self.behind),
            "background" => self.behind = low.split_whitespace().find_map(colour).unwrap_or(self.behind),
            "font-weight" => self.look.bold = low.starts_with("bold") || low.parse::<u32>().is_ok_and(|weight| weight >= 600),
            "font-style" => self.look.italic = low == "italic" || low == "oblique",
            "font-family" => self.look.font = font(value).unwrap_or(std::mem::take(&mut self.look.font)),
            "font-size" => return self.size_from(&low),
            "font" => {
                self.look.bold = low.contains("bold");
                self.look.italic = low.contains("italic");
                // The font follows its size, which may have the height of a row behind it.
                let mut at = 0;
                for word in low.split_whitespace() {
                    at = low[at..].find(word).map_or(at, |from| at + from) + word.len();
                    let size = word.split('/').next().unwrap_or_default();
                    if size.starts_with(|letter: char| letter.is_ascii_digit()) && length(size, own, own).is_some() && size.parse::<f32>().is_err() {
                        self.size_from(size);
                        self.look.font = font(&value[at..]).unwrap_or(std::mem::take(&mut self.look.font));
                        break;
                    }
                }
            }
            "text-decoration" | "text-decoration-line" => {
                self.look.under = low.contains("underline");
                self.look.through = low.contains("line-through");
            }
            "text-align" => {
                self.side = match low.as_str() {
                    "center" => Side::Centre,
                    "right" | "end" => Side::Right,
                    "justify" => Side::Both,
                    "left" | "start" => Side::Left,
                    _ => self.side,
                }
            }
            "vertical-align" => self.look.raised = (low == "super") as i8 - (low == "sub") as i8,
            "white-space" => self.is_kept = low.starts_with("pre"),
            "margin-left" | "padding-left" => self.left += length(&low, own, 0.0).unwrap_or(0.0).clamp(0.0, 1500.0) as i32,
            "margin-top" => self.before = length(&low, own, 0.0).unwrap_or(0.0).clamp(0.0, 480.0) as i32,
            "margin-bottom" => self.after = length(&low, own, 0.0).unwrap_or(0.0).clamp(0.0, 480.0) as i32,
            "margin" => {
                let sides: Vec<i32> = low.split_whitespace().map(|side| length(side, own, 0.0).unwrap_or(0.0).clamp(0.0, 480.0) as i32).collect();
                if let Some(top) = sides.first() {
                    (self.before, self.after) = (*top, *sides.get(2).unwrap_or(top));
                }
                self.left += sides.get(3).or(sides.get(1)).unwrap_or(&0);
            }
            "list-style-type" | "list-style" if low.contains("none") => self.list = self.list.map(|(is_numbered, _)| (is_numbered, Count::Digits)).filter(|_| false),
            "display" => return low != "none",
            "visibility" => return low != "hidden",
            "opacity" | "max-height" => return length(&low, own, own).is_none_or(|much| much > 0.0),
            "mso-hide" => return low != "all",
            _ => {}
        }
        true
    }

    fn size_from(&mut self, low: &str) -> bool {
        const WORDS: [(&str, f32); 7] = [("xx-small", 15.0), ("x-small", 15.0), ("small", 19.5), ("medium", 24.0), ("large", 27.0), ("x-large", 36.0), ("xx-large", 48.0)];
        if let Some((_, size)) = WORDS.iter().find(|(word, _)| *word == low) {
            self.resize(*size);
        } else if low == "smaller" || low == "larger" {
            self.scale(if low == "larger" { 1.2 } else { 0.84 });
        } else {
            let from = if self.is_usual { WHOLE } else { self.size } * 10.0;
            match length(low, from, from) {
                Some(size) if size < 20.0 => return false,
                Some(size) => self.resize(size / 10.0),
                None => {}
            }
        }
        true
    }

    /// The colour that a cell stands on, if it is another than around it. A white one is as the paper is.
    fn ground(&self, around: &State) -> Option<u32> {
        self.behind.filter(|behind| self.behind != around.behind && *behind != 0xFFFFFF)
    }

    fn look(&self) -> Look {
        let mut look = self.look.clone();
        // Pale letters stood on something dark, which paper does not have by itself.
        if look.back.is_none() && look.ink.is_some_and(is_pale) {
            match self.behind.filter(|behind| !is_pale(*behind)) {
                Some(behind) => look.back = Some(behind),
                None => look.ink = Some(QUIET),
            }
        }
        look
    }
}

impl Work<'_> {
    /// Ends the line that is being written.
    fn end(&mut self, state: &State) {
        let mut line = std::mem::take(&mut self.line);
        if !state.is_kept {
            if let Some(Piece::Text(text, _)) = line.pieces.last_mut() {
                text.truncate(text.trim_end_matches(' ').len());
                if text.is_empty() {
                    line.pieces.pop();
                }
            }
        }
        let is_wanted = std::mem::take(&mut self.is_wanted);
        self.is_loose = true;
        if line.pieces.is_empty() && !is_wanted {
            return;
        }
        let mark = std::mem::take(&mut self.mark);
        let first = if mark == Mark::None { 0 } else { -300 };
        line.form = Form { side: state.side, left: state.left, first, mark, ..Form::default() };
        self.blocks.push(Block::Line(line));
    }

    fn inside(&mut self, node: &Node, state: &State) {
        for part in &node.inside {
            match part {
                Part::Text(text) => self.write(text, state),
                Part::Node(node) => self.node(node, state),
            }
        }
    }

    fn write(&mut self, text: &str, state: &State) {
        let look = state.look();
        if state.is_kept {
            // The first line break behind `<pre>` is not one.
            let text = text.replace("\r\n", "\n").replace('\t', "        ");
            let text = if self.line.pieces.is_empty() && !self.is_wanted { text.strip_prefix('\n').unwrap_or(&text) } else { &text };
            self.line.write(text, &look);
            return;
        }
        let mut clean = String::with_capacity(text.len());
        for letter in text.chars() {
            if matches!(letter, ' ' | '\n' | '\r' | '\t' | '\u{C}') {
                if !self.is_loose {
                    clean.push(' ');
                }
                self.is_loose = true;
            } else if !matches!(letter, '\u{200B}'..='\u{200F}' | '\u{FEFF}' | '\u{34F}' | '\u{AD}') {
                clean.push(letter);
                self.is_loose = false;
            }
        }
        self.line.write(&clean, &look);
    }

    fn node(&mut self, node: &Node, around: &State) {
        if is_silent(node) {
            if node.name == "head" {
                return;
            }
            return self.mark_of(node, around);
        }
        let (state, told) = self.enter(node, around);
        if !told.is_hidden || self.reader.shows_hidden {
            self.shown(node, around, &state, &told);
        }
        self.path.pop();
    }

    /// Goes into an element and says what it makes of what is around it. The path has to be left again.
    fn enter(&mut self, node: &Node, around: &State) -> (State, Told) {
        self.path.push(Place { tag: node.name.clone(), id: node.get("id").unwrap_or_default().into(), classes: node.get("class").unwrap_or_default().split_whitespace().map(String::from).collect() });
        let mut state = around.clone();
        state.become_what(node);
        let mut told = Told { width: node.get("width").map(String::from), has_frame: node.get("border").is_some_and(|border| border.trim() != "0"), is_hidden: false };
        let own = css::sets(node.get("style").unwrap_or_default());
        for (name, value) in css::told(&self.rules, &self.path).into_iter().chain(&own) {
            if state.look.link.is_none() || name != "color" {
                told.is_hidden |= !state.wear(name, value);
            }
            told.has_frame |= draws(name, value);
            if name == "width" {
                told.width = Some(value.clone());
            }
        }
        (state, told)
    }

    /// Leaves a mark where a link into the page leads.
    fn mark_of(&mut self, node: &Node, state: &State) {
        let is_it = |name: &str| self.reader.mark.is_some_and(|mark| node.get(name).is_some_and(|own| own.eq_ignore_ascii_case(mark)));
        if is_it("id") || is_it("name") {
            self.line.write(&HERE.to_string(), &state.look());
        }
    }

    fn shown(&mut self, node: &Node, around: &State, state: &State, told: &Told) {
        match node.name.as_str() {
            "br" => {
                self.is_wanted = true;
                self.end(around);
            }
            "hr" => {
                self.end(around);
                let look = Look { under: true, ink: Some(0xC8CCD0), size: 12, ..Look::default() };
                let form = Form { tabs: vec![(Side::Right, self.width - 20)], after: 160, ..Form::default() };
                self.blocks.push(Block::Line(Line { form, pieces: vec![Piece::Text("\t".into(), look)], bare: None }));
            }
            "img" => {
                self.mark_of(node, state);
                self.picture(node, state);
            }
            "table" => {
                self.end(around);
                self.mark_of(node, state);
                self.table(node, around, state, told);
                self.end(state);
            }
            name if is_block(name) => self.block(node, around, state),
            _ => {
                self.mark_of(node, state);
                self.inside(node, state);
            }
        }
    }

    fn block(&mut self, node: &Node, around: &State, state: &State) {
        // What a list item begins with stands beside its dot, whatever it is.
        let is_open = self.mark == Mark::None || !self.line.pieces.is_empty();
        if is_open || node.name == "li" {
            self.end(around);
        }
        match node.name.as_str() {
            "ul" | "ol" | "dir" | "menu" => {
                self.mark = Mark::None;
                let first = node.get("start").and_then(|start| start.trim().parse().ok()).unwrap_or(1);
                self.numbers.push(first);
            }
            "li" => {
                self.mark = match state.list {
                    Some((true, count)) => {
                        let at = self.numbers.last_mut().map_or(1, |next| std::mem::replace(next, *next + 1));
                        Mark::Number(count, node.get("value").and_then(|own| own.trim().parse().ok()).unwrap_or(at), '.')
                    }
                    Some((false, _)) => Mark::Dot,
                    None => Mark::None,
                };
            }
            _ => {}
        }
        let first = self.blocks.len();
        self.mark_of(node, state);
        self.inside(node, state);
        self.end(state);
        match node.name.as_str() {
            "ul" | "ol" | "dir" | "menu" => _ = self.numbers.pop(),
            "li" => self.mark = Mark::None,
            _ => {}
        }
        let count = self.blocks.len();
        if first < count {
            // The larger of two distances counts, as on the web.
            let above = if let Some(Block::Line(line)) = first.checked_sub(1).and_then(|at| self.blocks.get(at)) { line.form.after } else { 0 };
            if let Block::Line(line) = &mut self.blocks[first] {
                line.form.before = line.form.before.max(state.before - above).max(0);
            }
            if let Block::Line(line) = &mut self.blocks[count - 1] {
                line.form.after = line.form.after.max(state.after);
            }
        }
    }

    fn picture(&mut self, node: &Node, state: &State) {
        let side = |name: &str| {
            let style = css::sets(node.get("style").unwrap_or_default());
            let told = style.iter().find(|(known, _)| known == name).map(|(_, value)| value.clone()).or(node.get(name).map(String::from))?;
            length(&told, 240.0, if name == "width" { self.width as f32 } else { 0.0 }).map(|long| long as i32)
        };
        let (w, h) = (side("width"), side("height"));
        // These only tell the sender that the mail was read, or keep things apart.
        if w.is_some_and(|w| w <= 45) || h.is_some_and(|h| h <= 45 && h > 0) {
            return;
        }
        let address = node.get("src").unwrap_or_default();
        let bytes = if address.starts_with("data:") { inline(address) } else { (self.reader.get)(address) };
        let Some(picture) = bytes.and_then(|bytes| picture::ready(bytes, None)) else {
            if !address.is_empty() && !address.starts_with("data:") {
                self.missing.push(address.into());
            }
            let words = tidy(node.get("alt").unwrap_or_default());
            if !words.is_empty() {
                let look = Look { ink: state.look.ink.or(Some(QUIET)), ..state.look() };
                self.line.write(&words, &look);
                self.is_loose = false;
            }
            return;
        };
        let (own_w, own_h) = (picture.w.max(1) as i64, picture.h.max(1) as i64);
        let (w, h) = match (w.filter(|w| *w > 0), h.filter(|h| *h > 0)) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, (own_h * w as i64 / own_w) as i32),
            (None, Some(h)) => ((own_w * h as i64 / own_h) as i32, h),
            _ => (own_w as i32, own_h as i32),
        };
        if w <= 45 || h <= 45 {
            return;
        }
        let sized = kwrite::model::Picture { w, h, ..picture };
        self.line.pieces.push(Piece::Picture(picture::within(sized, (self.width - state.left).max(600))));
        self.is_loose = false;
    }

    /// Writes into lines of their own what is in `node`.
    fn apart(&mut self, node: &Node, state: &State, width: i32) -> Vec<Line> {
        let blocks = std::mem::take(&mut self.blocks);
        let line = std::mem::take(&mut self.line);
        let wide = std::mem::replace(&mut self.width, width);
        let own = State { left: 0, before: 0, after: 0, ..state.clone() };
        (self.is_loose, self.is_wanted) = (true, false);
        self.mark_of(node, &own);
        self.inside(node, &own);
        self.end(&own);
        self.width = wide;
        self.line = line;
        let inside = std::mem::replace(&mut self.blocks, blocks);
        let mut lines: Vec<Line> = inside.into_iter().filter_map(|block| if let Block::Line(line) = block { Some(line) } else { None }).collect();
        if let Some(line) = lines.first_mut() {
            line.form.before = 0;
        }
        if let Some(line) = lines.last_mut() {
            line.form.after = 0;
        }
        lines
    }

    fn table(&mut self, node: &Node, around: &State, state: &State, told: &Told) {
        let rows: Vec<&Node> = node.nodes().flat_map(|part| if part.name == "tr" { vec![part] } else { part.nodes().filter(|row| row.name == "tr").collect() }).collect();
        let cells = |row: &Node| row.nodes().filter(|cell| ["td", "th"].contains(&cell.name.as_str()) && is_filled(cell)).count();
        // Many pages use tables only to put things in their places. On paper these follow each other.
        if holds_table(node) || !rows.iter().any(|row| cells(row) > 1) {
            for part in &node.inside {
                if let Part::Node(part) = part {
                    self.apart_or_through(part, state);
                }
            }
            return;
        }
        for caption in node.nodes().filter(|part| part.name == "caption") {
            self.node(caption, state);
        }
        let room = self.width - state.left;
        let wide = told.width.as_ref().and_then(|width| length(width, 240.0, room as f32)).map_or(0, |width| (width as i32).min(room));
        let mut grid = Grid { is_framed: told.has_frame, ..Grid::default() };
        for (down, row) in rows.iter().enumerate() {
            let (of_row, _) = self.enter(row, state);
            for cell in row.nodes().filter(|cell| ["td", "th"].contains(&cell.name.as_str())) {
                let (own, told) = self.enter(cell, &of_row);
                grid.is_framed |= told.has_frame;
                let lines = self.apart(cell, &own, self.width);
                self.path.pop();
                let span = |name: &str| cell.get(name).and_then(|count| count.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 60);
                let width = told.width.and_then(|width| length(&width, 240.0, self.width as f32)).map(|width| width as i32);
                grid.add(down, Field { lines, across: span("colspan"), down: span("rowspan"), width, back: own.ground(around) });
            }
            self.path.pop();
        }
        let is_middle = around.side == Side::Centre || node.get("align").is_some_and(|align| align.eq_ignore_ascii_case("center"));
        self.blocks.extend(grid.table(state.left, room, wide, is_middle));
        self.space();
    }

    /// Two tables would grow together.
    fn space(&mut self) {
        self.blocks.push(Block::Line(Line { bare: Some((usual_font().into(), 12)), ..Line::default() }));
    }

    /// The parts of a table that is none.
    fn apart_or_through(&mut self, node: &Node, state: &State) {
        match node.name.as_str() {
            "tbody" | "thead" | "tfoot" | "tr" => {
                let (own, _) = self.enter(node, state);
                for part in node.nodes() {
                    self.apart_or_through(part, &own);
                }
                self.path.pop();
            }
            "td" | "th" if is_filled(node) && !holds_table(node) => {
                let (own, told) = self.enter(node, state);
                self.end(state);
                // One that stands on a colour of its own keeps it, from side to side.
                match own.ground(state).filter(|_| !told.is_hidden) {
                    Some(back) => {
                        let width = self.width - state.left;
                        let lines = self.apart(node, &own, width);
                        self.blocks.push(Block::Table(vec![Row { left: state.left, cells: vec![Cell { w: width, lines, back: Some(back), ..Cell::default() }] }]));
                        self.space();
                    }
                    None if !told.is_hidden || self.reader.shows_hidden => self.shown(node, state, &own, &told),
                    None => {}
                }
                self.end(state);
                self.path.pop();
            }
            _ => {
                self.end(state);
                self.node(node, state);
                self.end(state);
            }
        }
    }
}

fn holds_table(node: &Node) -> bool {
    let mut inner = Vec::new();
    node.all(&["table"], &mut inner);
    !inner.is_empty()
}

fn is_filled(cell: &Node) -> bool {
    cell.text().chars().any(|letter| !letter.is_whitespace()) || cell.first("img").is_some()
}

/// Whether that draws a line around something.
fn draws(name: &str, value: &str) -> bool {
    let value = value.to_lowercase();
    let is_none = value.contains("none") || value.contains("hidden") || value.split_whitespace().any(|part| ["0", "0px", "0pt"].contains(&part));
    ["border", "border-bottom", "border-top", "border-style"].contains(&name) && !is_none
}

/// What is written in the address itself.
fn inline(address: &str) -> Option<Vec<u8>> {
    let (about, data) = address.strip_prefix("data:")?.split_once(',')?;
    about.ends_with(";base64").then(|| crate::mime::from_base64(data.as_bytes()))
}

#[derive(Default)]
struct Grid {
    rows: Vec<Vec<Option<Slot>>>,
    fields: Vec<Field>,
    is_framed: bool,
}

struct Field {
    lines: Vec<Line>,
    across: usize,
    down: usize,
    width: Option<i32>,
    back: Option<u32>,
}

#[derive(Clone, Copy)]
struct Slot {
    field: usize,
    is_left: bool,
    is_top: bool,
}

/// How long the longest row and the longest word of something are.
fn extent(lines: &[Line]) -> (i32, i32) {
    let (mut row, mut word) = (0, 0);
    for line in lines {
        let (mut along, mut part) = (line.form.left, 0);
        for piece in &line.pieces {
            match piece {
                Piece::Picture(picture) => (along, word) = (along + picture.w, word.max(picture.w.min(3000))),
                Piece::Text(text, look) => {
                    // About as wide as a letter is.
                    let each = look.size * 10 * if look.font == "Consolas" { 58 } else if look.bold { 57 } else { 53 } / 100;
                    for letter in text.chars() {
                        if letter == '\n' {
                            (row, along, part) = (row.max(along), 0, 0);
                        } else {
                            along += each;
                            part = if letter.is_whitespace() { 0 } else { part + each };
                            word = word.max(part);
                        }
                    }
                }
            }
        }
        row = row.max(along);
    }
    (row, word)
}

impl Grid {
    fn add(&mut self, down: usize, field: Field) {
        let mut at = 0;
        while self.rows.get(down).and_then(|row| row.get(at)).is_some_and(Option::is_some) {
            at += 1;
        }
        for y in down..down + field.down {
            if self.rows.len() <= y {
                self.rows.resize_with(y + 1, Vec::new);
            }
            let row = &mut self.rows[y];
            if row.len() < at + field.across {
                row.resize(at + field.across, None);
            }
            for (x, slot) in row.iter_mut().enumerate().skip(at).take(field.across) {
                slot.get_or_insert(Slot { field: self.fields.len(), is_left: x == at, is_top: y == down });
            }
        }
        self.fields.push(field);
    }

    /// How wide every column is, so that as few rows as possible are broken.
    fn widths(&self, most: i32) -> Vec<i32> {
        let count = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut wishes = vec![(0, 0); count];
        for row in &self.rows {
            for (x, slot) in row.iter().enumerate() {
                let Some(field) = slot.map(|slot| &self.fields[slot.field]).filter(|field| field.across == 1) else { continue };
                let (row, word) = extent(&field.lines);
                let least = (word + CELL).min(most / 2);
                let wish = field.width.unwrap_or(row + CELL).max(least);
                wishes[x] = (wishes[x].0.max(least), wishes[x].1.max(wish));
            }
        }
        let wished: i64 = wishes.iter().map(|(_, wish)| *wish as i64).sum();
        let least: i64 = wishes.iter().map(|(least, _)| *least as i64).sum();
        let most = most as i64;
        let wide = |(own, wish): &(i32, i32)| {
            let (own, wish) = (*own as i64, *wish as i64);
            let wide = if wished <= most {
                wish
            } else if least >= most || wished == least {
                own * most / least.max(1)
            } else {
                own + (wish - own) * (most - least) / (wished - least)
            };
            wide.max(80) as i32
        };
        wishes.iter().map(wide).collect()
    }

    fn table(mut self, left: i32, most: i32, least: i32, is_middle: bool) -> Option<Block> {
        let height = self.rows.iter().rposition(|row| row.iter().flatten().any(|slot| slot.is_top)).map_or(0, |last| last + 1);
        self.rows.truncate(height);
        let mut widths = self.widths(most);
        let whole = widths.iter().sum::<i32>().max(1) as i64;
        if whole < least as i64 {
            widths.iter_mut().for_each(|width| *width = (*width as i64 * least as i64 / whole) as i32);
        }
        let left = if is_middle { left + (most - widths.iter().sum::<i32>()).max(0) / 2 } else { left };
        let mut rows = Vec::with_capacity(height);
        for row in &self.rows {
            let mut cells: Vec<Cell> = Vec::new();
            for (x, wide) in widths.iter().enumerate() {
                match row.get(x).copied().flatten() {
                    Some(slot) if !slot.is_left && !cells.is_empty() => {
                        if let Some(cell) = cells.last_mut() {
                            cell.w += wide;
                        }
                    }
                    Some(slot) => {
                        let field = &mut self.fields[slot.field];
                        let lines = if slot.is_top { std::mem::take(&mut field.lines) } else { Vec::new() };
                        cells.push(Cell { w: *wide, lines, back: field.back, has_frame: self.is_framed, goes_on: !slot.is_top, begins: slot.is_top && field.down > 1 });
                    }
                    None => cells.push(Cell { w: *wide, has_frame: self.is_framed, ..Cell::default() }),
                }
            }
            for cell in &mut cells {
                let room = (cell.w - CELL).max(200);
                for piece in cell.lines.iter_mut().flat_map(|line| &mut line.pieces) {
                    if let Piece::Picture(picture) = piece {
                        *picture = picture::within(picture.clone(), room);
                    }
                }
                if cell.lines.is_empty() {
                    cell.lines.push(Line::default());
                }
            }
            rows.push(Row { left, cells });
        }
        (!rows.is_empty() && !widths.is_empty()).then_some(Block::Table(rows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str) -> Page {
        read(text, &Reader { get: &|_| None, mark: Some("here"), shows_hidden: false })
    }

    /// Every line, with its dot or number, and `|` between cells.
    fn drawn(page: &Page) -> Vec<String> {
        let line = |line: &Line| {
            let mark = match &line.form.mark {
                Mark::None => String::new(),
                Mark::Dot => "* ".into(),
                Mark::Number(count, at, end) => format!("{}{end} ", count.write(*at)),
            };
            mark + &line.pieces.iter().map(|piece| if let Piece::Text(text, _) = piece { text.as_str() } else { "[picture]" }).collect::<String>()
        };
        let blocks = page.document.blocks.iter().flat_map(|block| match block {
            Block::Line(one) => vec![line(one)],
            Block::Table(rows) => rows.iter().map(|row| row.cells.iter().map(|cell| cell.lines.iter().map(line).collect::<Vec<_>>().join("/")).collect::<Vec<_>>().join("|")).collect(),
        });
        blocks.collect()
    }

    fn looks(page: &Page) -> Vec<(String, Look)> {
        let lines = page.document.blocks.iter().filter_map(|block| if let Block::Line(line) = block { Some(line) } else { None });
        lines.flat_map(|line| &line.pieces).filter_map(|piece| if let Piece::Text(text, look) = piece { Some((text.clone(), look.clone())) } else { None }).collect()
    }

    #[test]
    fn spaces_and_lines_are_as_on_the_web() {
        assert_eq!(drawn(&page("<title> A\n b </title><p>  one\n two <b> three</b>  four </p>five<br><br>six<p></p>")), ["one two three four", "five", "", "six"]);
        assert_eq!(drawn(&page("<pre>\na  b\n  c</pre>d")), ["a  b\n  c", "d"]);
    }

    #[test]
    fn lists_have_their_dots_and_numbers() {
        assert_eq!(drawn(&page("<ul><li>a<li><p>b</p><p>c</p><ol start=3 type=a><li>d<li>e</ol></ul>f")), ["* a", "* b", "c", "c. d", "d. e", "f"]);
        assert_eq!(drawn(&page("<ul style='list-style:none'><li>a</ul>")), ["a"]);
    }

    #[test]
    fn letters_look_as_they_are_told() {
        let page = page("<style>.x{color:#123456;font:bold 9pt/12pt 'Courier New',serif} b.y{font-weight:normal}</style><span class=x>a</span><b class=y>b</b><a href='c.htm#d'>c</a><font size=5 color=red>d</font><span style='font-size:200%'>e</span>");
        let looks = looks(&page);
        assert_eq!((looks[0].1.ink, looks[0].1.bold, looks[0].1.size, looks[0].1.font.as_str()), (Some(0x123456), true, 18, "Courier New"));
        assert!(!looks[1].1.bold);
        assert_eq!((looks[2].1.link.as_deref(), looks[2].1.under), (Some("c.htm#d"), true));
        assert_eq!((looks[3].1.size, looks[3].1.ink, looks[4].1.size), (27, Some(0xFF0000), 48));
    }

    #[test]
    fn what_is_hidden_stays_hidden() {
        let text = "<div style='display:none'>a</div><span style='font-size:0'>b</span><div style='max-height:0px'>c</div><script>d</script>e<object type='application/x-oleobject'>f</object>";
        assert_eq!(drawn(&page(text)), ["e"]);
        let help = read(text, &Reader { get: &|_| None, mark: None, shows_hidden: true });
        assert_eq!(drawn(&help), ["a", "b", "c", "e"]);
    }

    #[test]
    fn pale_letters_keep_their_dark_ground() {
        let looks = looks(&page("<div style='background:#003366'><font color=white>a</font></div><font color=#eeeeee>b</font>"));
        assert_eq!((looks[0].1.ink, looks[0].1.back), (Some(0xFFFFFF), Some(0x003366)));
        assert_eq!((looks[1].1.ink, looks[1].1.back), (Some(QUIET), None));
    }

    #[test]
    fn tables_that_hold_something_stay_tables() {
        assert_eq!(drawn(&page("<table border=1><tr><th>a<th>b<tr><td colspan=2>c<tr><td rowspan=2>d<td>e<tr><td>f</table>")), ["a|b", "c", "d|e", "|f"]);
        let page = page("<table border=1><tr><th>a<th>b<tr><td colspan=2>c<tr><td rowspan=2>d<td>e<tr><td>f</table>");
        let Block::Table(rows) = &page.document.blocks[0] else { panic!() };
        assert_eq!(rows[1].cells[0].w, rows[0].cells.iter().map(|cell| cell.w).sum::<i32>());
        assert!(rows[2].cells[0].begins && rows[3].cells[0].goes_on && rows[0].cells[0].has_frame);
    }

    #[test]
    fn tables_that_only_place_things_are_taken_apart() {
        let text = "<table><tr><td><table><tr><td>a</td><td>b</td></tr></table></td><td>c</td></tr></table><table><tr><td> </td><td>d</td></tr></table>";
        assert_eq!(drawn(&page(text)), ["a|b", "", "c", "d"]);
    }

    #[test]
    fn a_table_in_the_middle_leaves_its_words_alone() {
        let page = page("<table align=center><tr><td><table align=center><tr><td>a<td>b</table><p>c</p><table><tr><td bgcolor=#d9601a align=right>d</table></table>");
        let [Block::Table(rows), _, Block::Line(line), Block::Table(own), ..] = &page.document.blocks[..] else { panic!("{}", page.document.blocks.len()) };
        assert!(rows[0].left > 3000 && rows[0].cells[0].lines[0].form.side == Side::Left && line.form.side == Side::Left);
        assert_eq!((own[0].cells[0].back, own[0].cells[0].lines[0].form.side), (Some(0xD9601A), Side::Right));
    }

    #[test]
    fn wide_tables_fit_onto_the_paper() {
        let long = "word ".repeat(200);
        let page = page(&format!("<table><tr><td>a</td><td>{long}</td><td>{long}</td></tr></table>"));
        let Block::Table(rows) = &page.document.blocks[0] else { panic!() };
        let wide: i32 = rows[0].cells.iter().map(|cell| cell.w).sum();
        let sheet = page.document.sheet;
        assert!((8000..=sheet.w - sheet.left - sheet.right + 80).contains(&wide), "{wide}");
        assert!(rows[0].cells[0].w < 700 && (rows[0].cells[1].w - rows[0].cells[2].w).abs() < 3);
    }

    #[test]
    fn links_into_the_page_find_their_place() {
        assert_eq!(drawn(&page("<p>a</p><a name=here></a><h2>b</h2><p>c</p>")).concat(), format!("a{HERE}bc"));
        assert_eq!(drawn(&page("<p>a</p><h2 id=HERE>b</h2>")).concat(), format!("a{HERE}b"));
    }

    #[test]
    fn missing_pictures_are_told() {
        let page = page("<img src='http://a/b.png' alt='A cat'><img src=c.gif width=1 height=1>");
        assert_eq!((drawn(&page), page.missing), (vec!["A cat".to_string()], vec!["http://a/b.png".to_string()]));
    }
}
