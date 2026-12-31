//! Word's files.

use crate::model::*;
use crate::pack::{pack, Pack};
use roxmltree::Node;
use std::collections::HashMap;

/// Reads a document. `None` if it is none.
pub fn read(bytes: &[u8]) -> Option<Document> {
    let pack = Pack::open(bytes)?;
    let main = target(&pack, "_rels/.rels", "/officeDocument").unwrap_or("word/document.xml".into());
    let (folder, name) = main.rsplit_once('/').unwrap_or(("", &main));
    let links = links(&pack, &format!("{folder}/_rels/{name}.rels"), folder);
    let part = |kind: &str| links.values().find(|link| link.kind.ends_with(kind)).and_then(|link| pack.text(&link.to)).unwrap_or_default();
    let (theme, styles, numbers) = (part("/theme"), part("/styles"), part("/numbering"));
    let text = pack.text(&main)?;
    let page = tree(&text)?;
    let body = page.root_element().one("body")?;
    let mut reader = Reader {
        styles: Styles::read(&styles, &theme),
        lists: Lists::read(&numbers),
        links: &links,
        pack: &pack,
        document: Document::default(),
        fields: Vec::new(),
        counts: HashMap::new(),
        before: None,
        inner: Vec::new(),
    };
    if let Some(sheet) = body.children().filter(|node| node.is("sectPr")).last() {
        reader.sheet(sheet);
    }
    reader.document.blocks = reader.blocks(body);
    let lost = [("/header", "headers"), ("/footer", "footers"), ("/footnotes", "footnotes"), ("/endnotes", "endnotes"), ("/comments", "comments")];
    let has_text = |kind: &str| links.values().filter(|link| link.kind.ends_with(kind)).filter_map(|link| pack.text(&link.to)).any(|text| text.contains("<w:t>") || text.contains("<w:t "));
    reader.document.lost.extend(lost.iter().filter(|(kind, _)| has_text(kind)).map(|(_, name)| *name));
    Some(reader.document)
}

/// Where a link leads, and what it is for.
struct Link {
    kind: String,
    to: String,
}

fn tree(text: &str) -> Option<roxmltree::Document<'_>> {
    let how = roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() };
    roxmltree::Document::parse_with_options(text, how).ok()
}

fn links(pack: &Pack, file: &str, folder: &str) -> HashMap<String, Link> {
    let text = pack.text(file).unwrap_or_default();
    let Some(tree) = tree(&text) else { return HashMap::new() };
    let all = tree.root_element().children().filter(|node| node.is("Relationship"));
    all.filter_map(|node| {
        let to = node.told("Target")?;
        let is_inside = node.told("TargetMode") != Some("External");
        let to = match to.strip_prefix('/') {
            _ if !is_inside => to.to_string(),
            Some(whole) => whole.to_string(),
            None if folder.is_empty() => to.to_string(),
            None => inside(folder, to),
        };
        Some((node.told("Id")?.to_string(), Link { kind: node.told("Type")?.to_string(), to }))
    })
    .collect()
}

/// `../media/a.png` seen from a folder.
fn inside(folder: &str, to: &str) -> String {
    let mut path: Vec<&str> = folder.split('/').collect();
    for step in to.split('/') {
        match step {
            ".." => _ = path.pop(),
            "." => {}
            _ => path.push(step),
        }
    }
    path.join("/")
}

fn target(pack: &Pack, file: &str, kind: &str) -> Option<String> {
    links(pack, file, "").into_values().find(|link| link.kind.ends_with(kind)).map(|link| link.to)
}

/// Asks a tag for what is in it, whatever the letters in front of its name.
trait Ask<'a, 'i> {
    fn is(&self, name: &str) -> bool;
    fn one(&self, name: &str) -> Option<Node<'a, 'i>>;
    fn told(&self, name: &str) -> Option<&'a str>;
    /// What the tag `name` in it says.
    fn value(&self, name: &str) -> Option<&'a str>;
    fn number(&self, name: &str) -> Option<i32>;
    /// Whether a switch is on, off or not there.
    fn switch(&self, name: &str) -> Option<bool>;
}

impl<'a, 'i> Ask<'a, 'i> for Node<'a, 'i> {
    fn is(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }

    fn one(&self, name: &str) -> Option<Node<'a, 'i>> {
        self.children().find(|node| node.is(name))
    }

    fn told(&self, name: &str) -> Option<&'a str> {
        self.attributes().find(|told| told.name() == name).map(|told| told.value())
    }

    fn value(&self, name: &str) -> Option<&'a str> {
        self.one(name)?.told("val")
    }

    fn number(&self, name: &str) -> Option<i32> {
        whole(self.told(name)?)
    }

    fn switch(&self, name: &str) -> Option<bool> {
        Some(!matches!(self.one(name)?.told("val"), Some("0" | "false" | "off" | "none")))
    }
}

/// A length, which may also be written as `12.5pt`.
fn whole(text: &str) -> Option<i32> {
    match text.strip_suffix("pt") {
        Some(points) => points.parse::<f32>().ok().map(|points| (points * 20.0) as i32),
        None => text.parse::<f32>().ok().map(|value| value.clamp(-1e6, 1e6) as i32),
    }
}

fn colour(text: &str) -> Option<u32> {
    u32::from_str_radix(text.trim_start_matches('#'), 16).ok().filter(|_| text.trim_start_matches('#').len() == 6)
}

/// The colours of Word's marker pen.
const PENS: [(&str, u32); 15] = [
    ("yellow", 0xFFFF00),
    ("green", 0x00FF00),
    ("cyan", 0x00FFFF),
    ("magenta", 0xFF00FF),
    ("blue", 0x0000FF),
    ("red", 0xFF0000),
    ("darkBlue", 0x00008B),
    ("darkCyan", 0x008B8B),
    ("darkGreen", 0x006400),
    ("darkMagenta", 0x800080),
    ("darkRed", 0x8B0000),
    ("darkYellow", 0x808000),
    ("darkGray", 0xA9A9A9),
    ("lightGray", 0xD3D3D3),
    ("black", 0x000000),
];

/// How a line is set, and what else Word knows of it.
#[derive(Clone, Default, Debug)]
struct Set {
    form: Form,
    /// Its list, and how deep in it.
    list: Option<(String, usize)>,
    /// No space between lines of the same style.
    is_close: bool,
}

/// Which of the fonts of a theme that is.
struct Theme {
    large: String,
    small: String,
}

impl Theme {
    fn read(text: &str) -> Self {
        let tree = tree(text);
        let font = |which: &str| {
            let found = tree.as_ref()?.descendants().find(|node| node.is(which))?;
            found.one("latin")?.told("typeface").filter(|name| !name.is_empty()).map(String::from)
        };
        Self { large: font("majorFont").unwrap_or("Calibri Light".into()), small: font("minorFont").unwrap_or("Calibri".into()) }
    }

    /// Changes how letters look by what a tag `rPr` says.
    fn look(&self, told: Node, look: &mut Look) {
        if let Some(fonts) = told.one("rFonts") {
            let named = ["ascii", "hAnsi", "cs"].iter().find_map(|name| fonts.told(name));
            let themed = ["asciiTheme", "hAnsiTheme"].iter().find_map(|name| fonts.told(name));
            match (themed, named) {
                (Some(theme), _) => look.font = if theme.starts_with("major") { self.large.clone() } else { self.small.clone() },
                (None, Some(name)) => look.font = name.into(),
                _ => {}
            }
        }
        for (name, part) in [("b", &mut look.bold), ("i", &mut look.italic), ("vanish", &mut look.hidden)] {
            if let Some(is_on) = told.switch(name) {
                *part = is_on;
            }
        }
        look.through = told.switch("strike").or(told.switch("dstrike")).unwrap_or(look.through);
        if let Some(under) = told.one("u").and_then(|under| under.told("val")) {
            look.under = under != "none";
        }
        if let Some(size) = told.value("sz").and_then(whole) {
            look.size = size.clamp(2, 3276);
        }
        if let Some(ink) = told.value("color") {
            look.ink = colour(ink);
        }
        if let Some(back) = told.one("shd").and_then(|shade| shade.told("fill")) {
            look.back = colour(back);
        }
        if let Some(pen) = told.value("highlight") {
            look.back = PENS.iter().find(|(name, _)| *name == pen).map(|(_, colour)| *colour);
        }
        if let Some(raised) = told.value("vertAlign") {
            look.raised = match raised {
                "superscript" => 1,
                "subscript" => -1,
                _ => 0,
            };
        }
    }
}

/// Changes how a line is set by what a tag `pPr` says.
fn set(told: Node, set: &mut Set) {
    let form = &mut set.form;
    if let Some(side) = told.value("jc") {
        form.side = match side {
            "center" => Side::Centre,
            "right" | "end" => Side::Right,
            "both" | "distribute" => Side::Both,
            _ => Side::Left,
        };
    }
    if let Some(ind) = told.one("ind") {
        let first = |names: &[&str]| names.iter().find_map(|name| ind.number(name));
        form.left = first(&["left", "start"]).unwrap_or(form.left);
        form.right = first(&["right", "end"]).unwrap_or(form.right);
        if let Some(by) = ind.number("hanging").map(|by| -by).or(ind.number("firstLine")) {
            form.first = by;
        }
    }
    if let Some(space) = told.one("spacing") {
        let is_auto = |name: &str| matches!(space.told(name), Some("1" | "true" | "on"));
        form.before = if is_auto("beforeAutospacing") { 280 } else { space.number("before").unwrap_or(form.before) };
        form.after = if is_auto("afterAutospacing") { 280 } else { space.number("after").unwrap_or(form.after) };
        if let Some(line) = space.number("line").filter(|line| *line > 0) {
            form.gap = Some(match space.told("lineRule") {
                Some("exact") => Gap::Exactly(line),
                Some("atLeast") => Gap::AtLeast(line),
                _ => Gap::Times(line),
            });
        }
    }
    if let Some(tabs) = told.one("tabs") {
        for tab in tabs.children().filter(|node| node.is("tab")) {
            let Some(at) = tab.number("pos") else { continue };
            form.tabs.retain(|(_, known)| *known != at);
            match tab.told("val") {
                Some("clear") => {}
                Some("center") => form.tabs.push((Side::Centre, at)),
                Some("right" | "end" | "decimal") => form.tabs.push((Side::Right, at)),
                _ => form.tabs.push((Side::Left, at)),
            }
        }
        form.tabs.sort_by_key(|(_, at)| *at);
    }
    form.new_page = told.switch("pageBreakBefore").unwrap_or(form.new_page);
    set.is_close = told.switch("contextualSpacing").unwrap_or(set.is_close);
    if let Some(list) = told.one("numPr") {
        let (before, depth) = set.list.clone().unwrap_or_default();
        let id = list.value("numId").map_or(before, String::from);
        let depth = list.value("ilvl").and_then(whole).map_or(depth, |depth| depth.clamp(0, 8) as usize);
        set.list = (!id.is_empty() && id != "0").then_some((id, depth));
    }
}

#[derive(Default, Clone)]
struct Style {
    of: Option<String>,
    is_usual: bool,
    /// The tags `pPr` and `rPr`, and those of its table, as text.
    parts: [Option<String>; 4],
}

struct Styles {
    theme: Theme,
    usual: (Set, Look),
    all: HashMap<String, Style>,
    normal: Option<String>,
}

/// Lets a part of another tree be read again later.
fn kept(node: Option<Node>) -> Option<String> {
    let node = node?;
    let text = &node.document().input_text()[node.range()];
    // The names in front of the tags are told once, at the top of the file.
    let names: String = node.namespaces().filter_map(|space| Some(format!(" xmlns:{}=\"{}\"", space.name()?, space.uri()))).filter(|name| !name.contains("xmlns:xml=")).collect();
    Some(format!("<kept{names}>{text}</kept>"))
}

fn again<T>(kept: &Option<String>, read: impl FnOnce(Node) -> T) -> Option<T> {
    let tree = tree(kept.as_ref()?)?;
    let node = tree.root_element().first_element_child()?;
    Some(read(node))
}

impl Styles {
    fn read(text: &str, theme: &str) -> Self {
        let theme = Theme::read(theme);
        let mut usual = (Set::default(), Look { font: "Times New Roman".into(), size: 20, ..Look::default() });
        let mut all = HashMap::new();
        if let Some(tree) = tree(text) {
            let root = tree.root_element();
            if let Some(told) = root.one("docDefaults") {
                if let Some(told) = told.one("pPrDefault").and_then(|told| told.one("pPr")) {
                    set(told, &mut usual.0);
                }
                if let Some(told) = told.one("rPrDefault").and_then(|told| told.one("rPr")) {
                    theme.look(told, &mut usual.1);
                }
            }
            for node in root.children().filter(|node| node.is("style")) {
                let Some(id) = node.told("styleId") else { continue };
                let is_usual = matches!(node.told("default"), Some("1" | "true" | "on")) && node.told("type") == Some("paragraph");
                let first = node.children().find(|part| part.is("tblStylePr") && part.told("type") == Some("firstRow"));
                let parts = [kept(node.one("pPr")), kept(node.one("rPr")), kept(node.one("tblPr")), kept(first)];
                all.insert(id.to_string(), Style { of: node.value("basedOn").map(String::from), is_usual, parts });
            }
        }
        let normal = all.iter().find(|(_, style)| style.is_usual).map(|(id, _)| id.clone());
        Self { theme, usual, all, normal }
    }

    /// A style and those it builds on, the lowest first.
    fn chain(&self, id: Option<&str>) -> Vec<&Style> {
        let mut chain = Vec::new();
        let mut next = id;
        while let Some(style) = next.and_then(|id| self.all.get(id)).filter(|_| chain.len() < 20) {
            chain.push(style);
            next = style.of.as_deref();
        }
        chain.reverse();
        chain
    }

    fn line(&self, id: Option<&str>) -> (Set, Look) {
        let (mut how, mut look) = self.usual.clone();
        for style in self.chain(id.or(self.normal.as_deref())) {
            again(&style.parts[0], |told| set(told, &mut how));
            again(&style.parts[1], |told| self.theme.look(told, &mut look));
        }
        (how, look)
    }

    fn letters(&self, id: Option<&str>, look: &mut Look) {
        for style in self.chain(id) {
            again(&style.parts[1], |told| self.theme.look(told, look));
        }
    }
}

/// One level of a list.
#[derive(Clone, Default)]
struct Level {
    kind: String,
    /// Such as `%1.%2.`
    text: String,
    start: i32,
    set: Option<String>,
}

#[derive(Default)]
struct Lists {
    /// Which outline a list follows, and where it begins anew.
    lists: HashMap<String, (String, HashMap<usize, i32>)>,
    outlines: HashMap<String, Vec<Level>>,
}

impl Lists {
    fn read(text: &str) -> Self {
        let mut lists = Self::default();
        let Some(tree) = tree(text) else { return lists };
        for node in tree.root_element().children() {
            if node.is("abstractNum") {
                let mut levels = vec![Level::default(); 9];
                for level in node.children().filter(|node| node.is("lvl")) {
                    let Some(at) = level.number("ilvl").filter(|at| (0..9).contains(at)) else { continue };
                    levels[at as usize] = Level {
                        kind: level.value("numFmt").unwrap_or("decimal").into(),
                        text: level.value("lvlText").unwrap_or_default().into(),
                        start: level.value("start").and_then(whole).unwrap_or(1),
                        set: kept(level.one("pPr")),
                    };
                }
                lists.outlines.insert(node.told("abstractNumId").unwrap_or_default().into(), levels);
            } else if node.is("num") {
                let anew = node.children().filter(|node| node.is("lvlOverride")).filter_map(|over| Some((over.number("ilvl")? as usize, over.value("startOverride").and_then(whole)?)));
                lists.lists.insert(node.told("numId").unwrap_or_default().into(), (node.value("abstractNumId").unwrap_or_default().into(), anew.collect()));
            }
        }
        lists
    }

    fn level(&self, id: &str, depth: usize) -> Option<&Level> {
        self.outlines.get(&self.lists.get(id)?.0)?.get(depth)
    }
}

fn count_of(kind: &str) -> Count {
    match kind {
        "lowerLetter" => Count::Small,
        "upperLetter" => Count::Large,
        "lowerRoman" => Count::SmallRoman,
        "upperRoman" => Count::LargeRoman,
        _ => Count::Digits,
    }
}

/// A field, such as a link: what it is told to do, and whether its words have begun.
type Field = (String, bool);

struct Reader<'a> {
    styles: Styles,
    lists: Lists,
    links: &'a HashMap<String, Link>,
    pack: &'a Pack<'a>,
    document: Document,
    fields: Vec<Field>,
    /// How far each outline has counted, on each level.
    counts: HashMap<String, [i32; 9]>,
    /// The style of the line before, and whether it wants to be close to its like.
    before: Option<(String, bool)>,
    /// Lines from boxes inside the line that is being read.
    inner: Vec<Block>,
}

impl Reader<'_> {
    fn sheet(&mut self, told: Node) {
        if told.one("cols").and_then(|columns| columns.number("num")).is_some_and(|count| count > 1) {
            self.lose("columns");
        }
        let sheet = &mut self.document.sheet;
        if let Some(size) = told.one("pgSz") {
            (sheet.w, sheet.h) = (size.number("w").unwrap_or(sheet.w), size.number("h").unwrap_or(sheet.h));
        }
        if let Some(edge) = told.one("pgMar") {
            for (name, part) in [("left", &mut sheet.left), ("right", &mut sheet.right), ("top", &mut sheet.top), ("bottom", &mut sheet.bottom)] {
                *part = edge.number(name).map_or(*part, i32::abs);
            }
        }
    }

    fn blocks(&mut self, node: Node) -> Vec<Block> {
        let mut blocks = Vec::new();
        for node in node.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "p" => {
                    let line = self.line(node, &mut blocks);
                    blocks.push(Block::Line(line));
                    blocks.append(&mut self.inner);
                }
                "tbl" => {
                    self.before = None;
                    let table = self.table(node);
                    blocks.push(Block::Table(table));
                }
                "sdt" => {
                    if let Some(inside) = node.one("sdtContent") {
                        blocks.extend(self.blocks(inside));
                    }
                }
                "ins" | "moveTo" | "customXml" | "smartTag" => blocks.extend(self.blocks(node)),
                "AlternateContent" => blocks.extend(chosen(node).map(|node| self.blocks(node)).unwrap_or_default()),
                _ => {}
            }
        }
        blocks
    }

    fn line(&mut self, node: Node, blocks: &mut [Block]) -> Line {
        let told = node.one("pPr");
        let style = told.and_then(|told| told.value("pStyle")).unwrap_or_default().to_string();
        let (mut how, look) = self.styles.line((!style.is_empty()).then_some(&style));
        // A list sets its lines, and what the line itself says stands above that.
        let mut own = how.clone();
        if let Some(told) = told {
            set(told, &mut own);
        }
        if let Some((id, depth)) = &own.list {
            if let Some(level) = self.lists.level(id, *depth) {
                again(&level.set, |told| set(told, &mut how));
            }
            if let Some(told) = told {
                set(told, &mut how);
            }
        } else {
            how = own;
        }
        let mut line = Line::default();
        if let Some((id, depth)) = how.list.clone() {
            self.mark(&id, depth, &mut how.form, &mut line, &look);
        }
        let is_same = self.before.take().is_some_and(|(before, is_close)| before == style && is_close && how.is_close);
        if let Some(Block::Line(before)) = blocks.last_mut().filter(|_| is_same) {
            before.form.after = 0;
            how.form.before = 0;
        }
        self.before = Some((style, how.is_close));
        line.form = how.form;
        self.runs(node, &look, &mut line);
        if line.pieces.is_empty() {
            let mut look = look;
            if let Some(told) = told.and_then(|told| told.one("rPr")) {
                self.styles.theme.look(told, &mut look);
            }
            line.bare = Some((look.font, look.size));
        }
        line
    }

    /// Counts on, and writes the mark in front of the line.
    fn mark(&mut self, id: &str, depth: usize, form: &mut Form, line: &mut Line, look: &Look) {
        let Some((outline, anew)) = self.lists.lists.get(id) else { return };
        let Some(levels) = self.lists.outlines.get(outline) else { return };
        let level = &levels[depth];
        if level.kind == "bullet" {
            return form.mark = Mark::Dot;
        }
        if level.kind == "none" {
            return;
        }
        // A list that begins anew counts for itself.
        let key = if anew.is_empty() { outline.clone() } else { format!("{outline} {id}") };
        let counts = self.counts.entry(key).or_insert([i32::MIN; 9]);
        let start = |at: usize| anew.get(&at).copied().unwrap_or(levels[at].start);
        for at in 0..depth {
            if counts[at] == i32::MIN {
                counts[at] = start(at);
            }
        }
        counts[depth] = if counts[depth] == i32::MIN { start(depth) } else { counts[depth].saturating_add(1) };
        counts[depth + 1..].fill(i32::MIN);
        let (count, now) = (count_of(&level.kind), counts[depth]);
        let own = format!("%{}", depth + 1);
        let after = level.text.strip_prefix(&own).and_then(|after| Some((after.chars().next()?, after.chars().count())));
        if let Some((after, 1)) = after {
            return form.mark = Mark::Number(count, now, after);
        }
        // Such as `1.2.` or `Chapter 3`, which rich text cannot count by itself.
        let mut text = level.text.clone();
        for at in 0..=depth {
            text = text.replace(&format!("%{}", at + 1), &count_of(&levels[at].kind).write(counts[at]));
        }
        if !text.is_empty() {
            line.write(&(text + "\t"), look);
            if form.first < 0 && !form.tabs.iter().any(|(_, at)| *at == form.left) {
                form.tabs.insert(0, (Side::Left, form.left));
            }
        }
    }

    fn runs(&mut self, node: Node, look: &Look, line: &mut Line) {
        for node in node.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "r" => self.run(node, look, line),
                "hyperlink" => {
                    let to = node.told("id").and_then(|id| self.links.get(id)).map(|link| link.to.clone());
                    let look = Look { link: to.or(look.link.clone()), ..look.clone() };
                    self.runs(node, &look, line);
                }
                "ins" | "moveTo" => {
                    self.lose("tracked changes");
                    self.runs(node, look, line);
                }
                "oMathPara" | "oMath" => {
                    self.lose("formulas");
                    self.runs(node, look, line);
                }
                "smartTag" | "fldSimple" | "customXml" | "dir" | "bdo" => self.runs(node, look, line),
                "sdt" => {
                    if let Some(inside) = node.one("sdtContent") {
                        self.runs(inside, look, line);
                    }
                }
                "del" | "moveFrom" => self.lose("tracked changes"),
                "pPr" => {}
                // Formulas: their letters in a row.
                _ if node.tag_name().namespace().is_some_and(|name| name.ends_with("/math")) => {
                    if node.is("t") {
                        line.write(node.text().unwrap_or_default(), look);
                    }
                    self.runs(node, look, line);
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, node: Node, look: &Look, line: &mut Line) {
        let mut look = look.clone();
        if let Some(told) = node.one("rPr") {
            self.styles.letters(told.value("rStyle"), &mut look);
            self.styles.theme.look(told, &mut look);
        }
        if look.link.is_none() {
            look.link = self.fields.iter().rev().filter(|(_, has_begun)| *has_begun).find_map(|(told, _)| told.trim().strip_prefix("HYPERLINK")?.split('"').nth(1).map(String::from));
        }
        self.parts(node, &look, line);
    }

    fn parts(&mut self, node: Node, look: &Look, line: &mut Line) {
        for part in node.children().filter(Node::is_element) {
            match part.tag_name().name() {
                "t" => {
                    if self.fields.iter().all(|(_, has_begun)| *has_begun) {
                        line.write(part.text().unwrap_or_default(), look);
                    }
                }
                "tab" | "ptab" => line.write("\t", look),
                "cr" => line.write("\n", look),
                "br" => line.write(if part.told("type") == Some("page") { "\u{C}" } else { "\n" }, look),
                "noBreakHyphen" => line.write("\u{2011}", look),
                "softHyphen" => line.write("\u{AD}", look),
                "sym" => {
                    let letter = part.told("char").and_then(|code| u32::from_str_radix(code, 16).ok()).and_then(char::from_u32);
                    let look = Look { font: part.told("font").unwrap_or(&look.font).into(), ..look.clone() };
                    line.write(&letter.map(String::from).unwrap_or_default(), &look);
                }
                "fldChar" => match part.told("fldCharType") {
                    Some("begin") => self.fields.push(Default::default()),
                    Some("separate") => {
                        if let Some(field) = self.fields.last_mut() {
                            field.1 = true;
                        }
                    }
                    Some("end") => _ = self.fields.pop(),
                    _ => {}
                },
                "instrText" => {
                    if let Some(field) = self.fields.last_mut() {
                        field.0.push_str(part.text().unwrap_or_default());
                    }
                }
                "drawing" | "pict" | "object" => self.drawing(part, line),
                "AlternateContent" => {
                    if let Some(part) = chosen(part) {
                        self.parts(part, look, line);
                    }
                }
                _ => {}
            }
        }
    }

    /// Remembers that the file has something that would not be saved again.
    fn lose(&mut self, what: &'static str) {
        if !self.document.lost.contains(&what) {
            self.document.lost.push(what);
        }
    }

    /// Pictures, and boxes with text, which come after the line.
    fn drawing(&mut self, node: Node, line: &mut Line) {
        let is_picture = |node: &Node| node.is("blip") || node.is("imagedata");
        if !node.descendants().any(|node| is_picture(&node)) || node.descendants().any(|node| node.is("OLEObject")) {
            self.lose("drawings");
        }
        const PER_TWIP: i64 = 635;
        let size = node.descendants().find(|node| node.is("extent"));
        let side = |name: &str| size.and_then(|size| size.told(name)).and_then(|long| long.parse::<i64>().ok()).map(|long| (long / PER_TWIP) as i32);
        let drawn = side("cx").zip(side("cy")).or_else(|| {
            let shape = node.descendants().find_map(|node| node.told("style").filter(|style| style.contains("width:")))?;
            let side = |name: &str| shape.split(';').find_map(|part| part.trim().strip_prefix(name)?.strip_prefix(':').and_then(crate::odt::length));
            side("width").zip(side("height"))
        });
        for node in node.descendants() {
            let id = if node.is("blip") { node.told("embed") } else if node.is("imagedata") { node.told("id") } else { None };
            let bytes = id.and_then(|id| self.links.get(id)).and_then(|link| self.pack.read(&link.to));
            if let Some(picture) = bytes.and_then(|bytes| crate::picture::ready(bytes, drawn)) {
                line.pieces.push(Piece::Picture(picture));
            }
            if node.is("txbxContent") && !node.ancestors().skip(1).any(|above| above.is("txbxContent")) {
                let before = std::mem::take(&mut self.inner);
                let blocks = self.blocks(node);
                self.inner = before;
                self.inner.extend(blocks);
            }
        }
    }

    fn table(&mut self, node: Node) -> Vec<Row> {
        let grid: Vec<i32> = node.one("tblGrid").map(|grid| grid.children().filter(|node| node.is("gridCol")).map(|column| column.number("w").unwrap_or(1500)).collect()).unwrap_or_default();
        let told = node.one("tblPr");
        let style = told.and_then(|told| told.value("tblStyle")).unwrap_or_default().to_string();
        let mut has_frame = told.and_then(frame);
        let (mut first_look, mut first_back) = (Look::default(), None);
        let usual = first_look.clone();
        for style in self.styles.chain(Some(&style)) {
            has_frame = has_frame.or(again(&style.parts[2], frame).flatten());
            again(&style.parts[3], |told| {
                first_back = told.one("tcPr").and_then(|told| told.one("shd")).and_then(|shade| colour(shade.told("fill")?)).or(first_back);
                if let Some(told) = told.one("rPr") {
                    self.styles.theme.look(told, &mut first_look);
                }
            });
        }
        let is_first_other = told.and_then(|told| told.one("tblLook")).is_none_or(|look| look.told("firstRow") != Some("0"));
        let left = told.and_then(|told| told.one("tblInd")).and_then(|ind| ind.number("w")).unwrap_or(0);
        let mut rows: Vec<Row> = Vec::new();
        for (at, row) in all(node, "tr").into_iter().enumerate() {
            let mut cells = Vec::new();
            let skipped = row.one("trPr").and_then(|told| told.value("gridBefore")).and_then(whole).unwrap_or(0).max(0) as usize;
            let mut column = skipped;
            for cell in all(row, "tc") {
                let told = cell.one("tcPr");
                let span = told.and_then(|told| told.value("gridSpan")).and_then(whole).unwrap_or(1).clamp(1, 63) as usize;
                let wide = told.and_then(|told| told.one("tcW")).filter(|wide| wide.told("type") == Some("dxa")).and_then(|wide| wide.number("w")).filter(|wide| *wide > 0);
                let held: i32 = grid.iter().skip(column).take(span).sum();
                column += span;
                let mut lines = Vec::new();
                self.before = None;
                self.blocks(cell).into_iter().for_each(|block| flatten(block, &mut lines));
                let mut back = told.and_then(|told| told.one("shd")).and_then(|shade| shade.told("fill")).and_then(colour);
                if at == 0 && is_first_other {
                    back = back.or(first_back);
                    for piece in lines.iter_mut().flat_map(|line| &mut line.pieces) {
                        if let Piece::Text(_, look) = piece {
                            look.bold |= first_look.bold && !usual.bold;
                            look.ink = look.ink.or(first_look.ink);
                        }
                    }
                }
                let joined = told.and_then(|told| told.one("vMerge"));
                let begins = joined.is_some_and(|joined| joined.told("val") == Some("restart"));
                let has_frame = told.and_then(|told| told.one("tcBorders")).and_then(edges).or(has_frame).unwrap_or(false);
                cells.push(Cell { w: if held > 0 { held } else { wide.unwrap_or(1500) }, lines, back, has_frame, begins, goes_on: joined.is_some() && !begins });
            }
            if !cells.is_empty() {
                rows.push(Row { left: left + grid.iter().take(skipped).sum::<i32>(), cells });
            }
        }
        self.before = None;
        rows
    }
}

/// Rows or cells, also those that lie in something else.
fn all<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Vec<Node<'a, 'i>> {
    let mut found = Vec::new();
    for node in node.children().filter(Node::is_element) {
        if node.is(name) {
            found.push(node);
        } else if ["sdt", "sdtContent", "ins", "customXml"].iter().any(|around| node.is(around)) {
            found.extend(all(node, name));
        }
    }
    found
}

/// A table in a cell is shown line by line.
fn flatten(block: Block, lines: &mut Vec<Line>) {
    match block {
        Block::Line(line) => lines.push(line),
        Block::Table(rows) => rows.into_iter().flat_map(|row| row.cells).for_each(|cell| lines.extend(cell.lines)),
    }
}

fn frame(told: Node) -> Option<bool> {
    told.one("tblBorders").and_then(edges)
}

fn edges(told: Node) -> Option<bool> {
    let mut sides = told.children().filter(Node::is_element).peekable();
    sides.peek()?;
    Some(sides.any(|side| !matches!(side.told("val"), None | Some("nil" | "none"))))
}

/// The newer way of saying something, or the older one if the newer has nothing to show here.
fn chosen<'a, 'i>(node: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    let shows = |node: &Node| node.descendants().any(|node| ["t", "blip", "imagedata"].iter().any(|name| node.is(name)));
    node.one("Choice").filter(shows).or(node.one("Fallback"))
}

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn safe(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ if letter < ' ' || ('\u{FFFE}'..='\u{FFFF}').contains(&letter) => {}
            _ => out.push(letter),
        }
    }
    out
}

/// A list that is being counted: what its marks look like and where its lines begin, and its number.
type Counted = (Mark, i32, usize);

#[derive(Default)]
struct Writer {
    out: String,
    /// What the document refers to: kind, and where it is.
    links: Vec<(&'static str, String)>,
    pictures: Vec<(String, Vec<u8>)>,
    /// Each list with its mark, its first number and its form.
    lists: Vec<(Mark, i32, i32)>,
    counting: Vec<Counted>,
}

pub fn write(document: &Document) -> Vec<u8> {
    let mut writer = Writer::default();
    for (at, block) in document.blocks.iter().enumerate() {
        match block {
            Block::Line(line) => writer.line(line),
            Block::Table(rows) => {
                writer.table(rows);
                // Word wants a line after every table.
                if !matches!(document.blocks.get(at + 1), Some(Block::Line(_))) {
                    writer.out.push_str("<w:p/>");
                }
            }
        }
    }
    let Sheet { w, h, left, right, top, bottom } = document.sheet;
    let lies = if w > h { r#" w:orient="landscape""# } else { "" };
    let page = format!(
        r#"{HEAD}<w:document xmlns:w="{W}" xmlns:r="{OFFICE}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>{}<w:sectPr><w:pgSz w:w="{w}" w:h="{h}"{lies}/><w:pgMar w:top="{top}" w:right="{right}" w:bottom="{bottom}" w:left="{left}" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:body></w:document>"#,
        writer.out
    );
    let mut links = format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdStyles" Type="{OFFICE}/styles" Target="styles.xml"/><Relationship Id="rIdNumbers" Type="{OFFICE}/numbering" Target="numbering.xml"/>"#);
    for (at, (kind, to)) in writer.links.iter().enumerate() {
        let outside = if *kind == "hyperlink" { r#" TargetMode="External""# } else { "" };
        links += &format!(r#"<Relationship Id="rId{}" Type="{OFFICE}/{kind}" Target="{}"{outside}/>"#, at + 1, safe(to));
    }
    links += "</Relationships>";
    let types = [("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml"), ("png", "image/png"), ("jpeg", "image/jpeg"), ("emf", "image/x-emf"), ("wmf", "image/x-wmf")];
    let types: String = types.iter().map(|(ending, kind)| format!(r#"<Default Extension="{ending}" ContentType="{kind}"/>"#)).collect();
    let parts = ["document.main", "styles", "numbering"].map(|part| format!(r#"<Override PartName="/word/{}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{part}+xml"/>"#, part.trim_end_matches(".main"))).concat();
    let mut files = vec![
        ("[Content_Types].xml".to_string(), format!(r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">{types}{parts}</Types>"#)),
        ("_rels/.rels".into(), format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{OFFICE}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml".into(), page),
        ("word/_rels/document.xml.rels".into(), links),
        ("word/styles.xml".into(), format!(r#"{HEAD}<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault/></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>"#)),
        ("word/numbering.xml".into(), numbering(&writer.lists)),
    ];
    let mut files: Vec<(String, Vec<u8>)> = files.drain(..).map(|(name, text)| (name, text.into_bytes())).collect();
    files.extend(writer.pictures.into_iter().map(|(name, bytes)| (format!("word/{name}"), bytes)));
    pack(&files)
}

fn numbering(lists: &[(Mark, i32, i32)]) -> String {
    let (mut outlines, mut all) = (String::new(), String::new());
    for (at, (mark, left, first)) in lists.iter().enumerate() {
        let (start, kind, text, font) = match mark {
            Mark::Number(count, start, after) => {
                let kind = match count {
                    Count::Digits => "decimal",
                    Count::Small => "lowerLetter",
                    Count::Large => "upperLetter",
                    Count::SmallRoman => "lowerRoman",
                    Count::LargeRoman => "upperRoman",
                };
                (*start, kind, format!("%1{}", safe(&after.to_string())), "")
            }
            _ => (1, "bullet", "\u{F0B7}".into(), r#"<w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol" w:hint="default"/></w:rPr>"#),
        };
        let first = if *first < 0 { format!(r#"w:hanging="{}""#, -first) } else { format!(r#"w:firstLine="{first}""#) };
        outlines += &format!(r#"<w:abstractNum w:abstractNumId="{at}"><w:multiLevelType w:val="singleLevel"/><w:lvl w:ilvl="0"><w:start w:val="{start}"/><w:numFmt w:val="{kind}"/><w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{left}" {first}/></w:pPr>{font}</w:lvl></w:abstractNum>"#);
        all += &format!(r#"<w:num w:numId="{}"><w:abstractNumId w:val="{at}"/></w:num>"#, at + 1);
    }
    format!(r#"{HEAD}<w:numbering xmlns:w="{W}">{outlines}{all}</w:numbering>"#)
}

impl Writer {
    /// The number of the list that a line belongs to.
    fn list(&mut self, form: &Form) -> Option<usize> {
        let is_like = |one: &Mark, other: &Mark| match (one, other) {
            (Mark::Number(a, _, b), Mark::Number(c, _, d)) => (a, b) == (c, d),
            _ => one == other,
        };
        if form.mark == Mark::None {
            self.counting.clear();
            return None;
        }
        // Lists further in are over once one further out goes on.
        self.counting.retain(|(_, left, _)| *left <= form.left);
        if let Some((_, _, id)) = self.counting.iter().find(|(mark, left, _)| *left == form.left && is_like(mark, &form.mark)) {
            return Some(*id);
        }
        self.counting.retain(|(_, left, _)| *left < form.left);
        self.lists.push((form.mark.clone(), form.left, form.first));
        self.counting.push((form.mark.clone(), form.left, self.lists.len()));
        Some(self.lists.len())
    }

    fn line(&mut self, line: &Line) {
        let form = &line.form;
        let mut told = String::new();
        if form.new_page {
            told += "<w:pageBreakBefore/>";
        }
        if let Some(id) = self.list(form) {
            told += &format!(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{id}"/></w:numPr>"#);
        }
        if !form.tabs.is_empty() {
            let name = |side: &Side| match side {
                Side::Centre => "center",
                Side::Right => "right",
                _ => "left",
            };
            told += "<w:tabs>";
            form.tabs.iter().for_each(|(side, at)| told += &format!(r#"<w:tab w:val="{}" w:pos="{at}"/>"#, name(side)));
            told += "</w:tabs>";
        }
        let gap = match form.gap {
            None => String::new(),
            Some(Gap::Times(by)) => format!(r#" w:line="{by}" w:lineRule="auto""#),
            Some(Gap::Exactly(high)) => format!(r#" w:line="{high}" w:lineRule="exact""#),
            Some(Gap::AtLeast(high)) => format!(r#" w:line="{high}" w:lineRule="atLeast""#),
        };
        if form.before != 0 || form.after != 0 || !gap.is_empty() {
            told += &format!(r#"<w:spacing w:before="{}" w:after="{}"{gap}/>"#, form.before.max(0), form.after.max(0));
        }
        if form.left != 0 || form.right != 0 || form.first != 0 {
            let first = if form.first < 0 { format!(r#"w:hanging="{}""#, -form.first) } else { format!(r#"w:firstLine="{}""#, form.first) };
            told += &format!(r#"<w:ind w:left="{}" w:right="{}" {first}/>"#, form.left, form.right);
        }
        told += match form.side {
            Side::Left => "",
            Side::Centre => r#"<w:jc w:val="center"/>"#,
            Side::Right => r#"<w:jc w:val="right"/>"#,
            Side::Both => r#"<w:jc w:val="both"/>"#,
        };
        if let Some((font, size)) = &line.bare {
            told += &format!(r#"<w:rPr><w:rFonts w:ascii="{0}" w:hAnsi="{0}" w:cs="{0}"/><w:sz w:val="{size}"/></w:rPr>"#, safe(font));
        }
        self.out += "<w:p>";
        if !told.is_empty() {
            self.out += &format!("<w:pPr>{told}</w:pPr>");
        }
        for piece in &line.pieces {
            match piece {
                Piece::Text(text, look) => self.text(text, look),
                Piece::Picture(picture) => self.picture(picture),
            }
        }
        self.out += "</w:p>";
    }

    fn text(&mut self, text: &str, look: &Look) {
        let mut told = format!(r#"<w:rFonts w:ascii="{0}" w:hAnsi="{0}" w:cs="{0}"/>"#, safe(&look.font));
        for (is_on, tag) in [(look.bold, "<w:b/>"), (look.italic, "<w:i/>"), (look.through, "<w:strike/>"), (look.hidden, "<w:vanish/>")] {
            told += if is_on { tag } else { "" };
        }
        if let Some(ink) = look.ink {
            told += &format!(r#"<w:color w:val="{ink:06X}"/>"#);
        }
        told += &format!(r#"<w:sz w:val="{0}"/><w:szCs w:val="{0}"/>"#, look.size);
        if look.under {
            told += r#"<w:u w:val="single"/>"#;
        }
        if let Some(back) = look.back {
            told += &format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{back:06X}"/>"#);
        }
        if look.raised != 0 {
            told += &format!(r#"<w:vertAlign w:val="{}"/>"#, if look.raised > 0 { "superscript" } else { "subscript" });
        }
        let mut inside = String::new();
        for (at, piece) in text.split_inclusive(['\t', '\n', '\u{C}']).enumerate() {
            let words = piece.trim_end_matches(['\t', '\n', '\u{C}']);
            if !words.is_empty() || (at == 0 && text.is_empty()) {
                inside += &format!(r#"<w:t xml:space="preserve">{}</w:t>"#, safe(words));
            }
            inside += match piece.chars().next_back() {
                Some('\t') => "<w:tab/>",
                Some('\n') => "<w:br/>",
                Some('\u{C}') => r#"<w:br w:type="page"/>"#,
                _ => "",
            };
        }
        let run = format!("<w:r><w:rPr>{told}</w:rPr>{inside}</w:r>");
        match &look.link {
            Some(link) => {
                let at = self.link("hyperlink", link.clone());
                self.out += &format!(r#"<w:hyperlink r:id="rId{at}">{run}</w:hyperlink>"#);
            }
            None => self.out += &run,
        }
    }

    fn link(&mut self, kind: &'static str, to: String) -> usize {
        if let Some(at) = self.links.iter().position(|known| *known == (kind, to.clone())) {
            return at + 1;
        }
        self.links.push((kind, to));
        self.links.len()
    }

    fn picture(&mut self, picture: &Picture) {
        let ending = match picture.kind {
            Kind::Png => "png",
            Kind::Jpeg => "jpeg",
            Kind::Emf => "emf",
            Kind::Wmf => "wmf",
        };
        let at = self.pictures.len() + 1;
        let name = format!("media/image{at}.{ending}");
        let link = self.link("image", name.clone());
        self.pictures.push((name, picture.bytes.clone()));
        let (w, h) = (picture.w.max(1) as i64 * 635, picture.h.max(1) as i64 * 635);
        self.out += &format!(
            r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{w}" cy="{h}"/><wp:docPr id="{at}" name="Picture {at}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{at}" name="Picture {at}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId{link}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
        );
    }

    fn table(&mut self, rows: &[Row]) {
        self.counting.clear();
        let from = rows.iter().map(|row| row.left).min().unwrap_or(0);
        // Every place where a cell ends in one of the rows.
        let mut edges: Vec<i32> = rows.iter().flat_map(|row| row.cells.iter().scan(row.left, |edge, cell| Some(std::mem::replace(edge, *edge + cell.w) + cell.w))).chain(rows.iter().map(|row| row.left)).collect();
        edges.sort_unstable();
        edges.dedup();
        let has_frame = rows.iter().flat_map(|row| &row.cells).any(|cell| cell.has_frame);
        self.out += &format!(r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblInd w:w="{from}" w:type="dxa"/>"#);
        if has_frame {
            self.out += "<w:tblBorders>";
            ["top", "left", "bottom", "right", "insideH", "insideV"].iter().for_each(|side| self.out += &format!(r#"<w:{side} w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#));
            self.out += "</w:tblBorders>";
        }
        self.out += r#"<w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid>"#;
        edges.windows(2).for_each(|pair| self.out += &format!(r#"<w:gridCol w:w="{}"/>"#, pair[1] - pair[0]));
        self.out += "</w:tblGrid>";
        for row in rows {
            self.out += "<w:tr>";
            let skipped = edges.iter().filter(|edge| **edge < row.left).count();
            if skipped > 0 {
                self.out += &format!(r#"<w:trPr><w:gridBefore w:val="{skipped}"/></w:trPr>"#);
            }
            let mut edge = row.left;
            for cell in &row.cells {
                let span = edges.iter().filter(|known| **known > edge && **known <= edge + cell.w).count().max(1);
                edge += cell.w;
                self.out += &format!(r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/>"#, cell.w);
                if span > 1 {
                    self.out += &format!(r#"<w:gridSpan w:val="{span}"/>"#);
                }
                if cell.begins || cell.goes_on {
                    self.out += if cell.begins { r#"<w:vMerge w:val="restart"/>"# } else { "<w:vMerge/>" };
                }
                if let Some(back) = cell.back {
                    self.out += &format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{back:06X}"/>"#);
                }
                self.out += "</w:tcPr>";
                cell.lines.iter().for_each(|line| self.line(line));
                self.out += if cell.lines.is_empty() { "<w:p/></w:tc>" } else { "</w:tc>" };
            }
            self.out += "</w:tr>";
        }
        self.out += "</w:tbl>";
        self.counting.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_survives_the_way_to_word_and_back() {
        let document = crate::rtf::tests::everything();
        let back = read(&write(&document)).unwrap();
        for (one, other) in document.blocks.iter().zip(&back.blocks) {
            assert_eq!(one, other);
        }
        assert_eq!(document, back);
    }

    /// A file as Word writes it, from these parts.
    fn word(body: &str, styles: &str, numbers: &str) -> Vec<u8> {
        let links = format!(r#"<Relationships><Relationship Id="s" Type="{OFFICE}/styles" Target="styles.xml"/><Relationship Id="n" Type="{OFFICE}/numbering" Target="/word/numbering.xml"/><Relationship Id="c" Type="{OFFICE}/comments" Target="comments.xml"/><Relationship Id="web" Type="{OFFICE}/hyperlink" Target="https://example.com/" TargetMode="External"/></Relationships>"#);
        let main = format!(r#"<Relationships><Relationship Id="r" Type="{OFFICE}/officeDocument" Target="word/document.xml"/></Relationships>"#);
        let around = |name: &str, text: &str| format!(r#"{HEAD}<w:{name} xmlns:w="{W}" xmlns:r="{OFFICE}" xmlns:mc="mc">{text}</w:{name}>"#).into_bytes();
        pack(&[
            ("_rels/.rels".into(), main.into_bytes()),
            ("word/document.xml".into(), around("document", &format!("<w:body>{body}</w:body>"))),
            ("word/_rels/document.xml.rels".into(), links.into_bytes()),
            ("word/styles.xml".into(), around("styles", styles)),
            ("word/numbering.xml".into(), around("numbering", numbers)),
            ("word/comments.xml".into(), around("comments", "<w:p><w:r><w:t>why?</w:t></w:r></w:p>")),
        ])
    }

    fn lines(document: &Document) -> Vec<&Line> {
        document.blocks.iter().filter_map(|block| if let Block::Line(line) = block { Some(line) } else { None }).collect()
    }

    #[test]
    fn styles_build_on_each_other() {
        let styles = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Arial"/><w:sz w:val="24"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
            <w:style w:type="paragraph" w:default="1" w:styleId="Normal"/>
            <w:style w:type="paragraph" w:styleId="Heading1"><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="240" w:after="0"/></w:pPr><w:rPr><w:b/><w:color w:val="2F5496"/><w:sz w:val="32"/></w:rPr></w:style>
            <w:style w:type="paragraph" w:styleId="Heading2"><w:basedOn w:val="Heading1"/><w:rPr><w:b w:val="0"/></w:rPr></w:style>
            <w:style w:type="character" w:styleId="Strong"><w:rPr><w:i/></w:rPr></w:style>"#;
        let body = r#"<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Head</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Strong"/><w:highlight w:val="yellow"/></w:rPr><w:t xml:space="preserve"> line</w:t></w:r></w:p>
            <w:p><w:r><w:t>Plain</w:t></w:r><w:del><w:r><w:delText>gone</w:delText><w:t>gone</w:t></w:r></w:del><w:ins><w:r><w:t>new</w:t></w:r></w:ins></w:p><w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:left="720" w:right="720" w:top="1440" w:bottom="1440"/></w:sectPr>"#;
        let document = read(&word(body, styles, "")).unwrap();
        let all = lines(&document);
        let head = Look { font: "Arial".into(), size: 32, ink: Some(0x2F5496), ..Look::default() };
        assert_eq!(all[0].pieces, [Piece::Text("Head".into(), head.clone()), Piece::Text(" line".into(), Look { italic: true, back: Some(0xFFFF00), ..head })]);
        assert_eq!((all[0].form.before, all[0].form.after, all[0].form.gap), (240, 0, Some(Gap::Times(259))));
        assert_eq!((all[1].text().as_str(), all[1].form.after), ("Plainnew", 160));
        assert_eq!((document.sheet.w, document.sheet.left), (12240, 720));
        assert_eq!(document.lost, ["tracked changes", "comments"]);
    }

    #[test]
    fn lists_count_as_word_does() {
        let level = |at: usize, kind: &str, text: &str| format!(r#"<w:lvl w:ilvl="{at}"><w:start w:val="1"/><w:numFmt w:val="{kind}"/><w:lvlText w:val="{text}"/><w:pPr><w:ind w:left="{}" w:hanging="360"/></w:pPr></w:lvl>"#, 720 * (at + 1));
        let numbers = format!(r#"<w:abstractNum w:abstractNumId="0">{}{}</w:abstractNum><w:abstractNum w:abstractNumId="1">{}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num><w:num w:numId="3"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride></w:num>"#, level(0, "decimal", "%1."), level(1, "lowerLetter", "%1.%2)"), level(0, "bullet", "-"));
        let item = |list: u8, depth: u8| format!(r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{depth}"/><w:numId w:val="{list}"/></w:numPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#);
        let body = [item(1, 0), item(1, 1), item(1, 1), item(1, 0), "<w:p/>".into(), item(1, 0), item(2, 0), item(3, 0)].concat();
        let document = read(&word(&body, "", &numbers)).unwrap();
        let all = lines(&document);
        let number = |at: i32| Mark::Number(Count::Digits, at, '.');
        let marks: Vec<_> = all.iter().map(|line| line.form.mark.clone()).collect();
        assert_eq!(marks, [number(1), Mark::None, Mark::None, number(2), Mark::None, number(3), Mark::Dot, number(5)]);
        assert_eq!([all[1].text(), all[2].text()], ["1.a)\tx", "1.b)\tx"]);
        assert_eq!((all[1].form.left, all[1].form.first), (1440, -360));
    }

    #[test]
    fn tables_links_and_fields_are_read() {
        let cell = |told: &str, text: &str| format!(r#"<w:tc><w:tcPr>{told}</w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#);
        let body = format!(
            r#"<w:tbl><w:tblPr><w:tblBorders><w:top w:val="single"/></w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="2000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr>{}{}{}</w:tr></w:tbl>
            <w:p><w:hyperlink r:id="web"><w:r><w:t>here</w:t></w:r></w:hyperlink><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> HYPERLINK "https://b.example/" </w:instrText></w:r><w:r><w:t>not this</w:t></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>there</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t>end</w:t></w:r></w:p>"#,
            cell(r#"<w:gridSpan w:val="2"/><w:shd w:fill="AABBCC"/>"#, "wide"),
            cell(r#"<w:vMerge w:val="restart"/>"#, "down"),
            cell("", "1"),
            cell("", "2"),
            cell("<w:vMerge/>", "")
        );
        let document = read(&word(&body, "", "")).unwrap();
        let Block::Table(rows) = &document.blocks[0] else { panic!("no table") };
        assert_eq!(rows[0].cells.iter().map(|cell| (cell.w, cell.back, cell.begins, cell.has_frame)).collect::<Vec<_>>(), [(3000, Some(0xAABBCC), false, true), (3000, None, true, true)]);
        assert_eq!(rows[1].cells.iter().map(|cell| (cell.w, cell.goes_on)).collect::<Vec<_>>(), [(1000, false), (2000, false), (3000, true)]);
        let links: Vec<_> = lines(&document)[0].pieces.iter().map(|piece| if let Piece::Text(text, look) = piece { (text.as_str(), look.link.as_deref()) } else { ("", None) }).collect();
        assert_eq!(links, [("here", Some("https://example.com/")), ("there", Some("https://b.example/")), ("end", None)]);
    }

    #[test]
    fn other_files_are_refused() {
        assert!(read(b"").is_none() && read(b"PK\x03\x04 and so on").is_none());
        assert!(read(&pack(&[("a.txt".into(), b"a".to_vec())])).is_none());
        assert!(read(&word("<w:p>", "", "")).is_none(), "broken inside");
    }
}
