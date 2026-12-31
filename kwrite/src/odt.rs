//! LibreOffice's documents. They are read, and saved as another kind.

use crate::model::*;
use crate::pack::Pack;
use roxmltree::Node;
use std::collections::HashMap;

pub fn read(bytes: &[u8]) -> Option<Document> {
    let pack = Pack::open(bytes)?;
    let (page, around) = (pack.text("content.xml")?, pack.text("styles.xml").unwrap_or_default());
    let (page, around) = (roxmltree::Document::parse(&page).ok()?, roxmltree::Document::parse(&around).ok());
    let mut reader = Reader { pack: &pack, fonts: HashMap::new(), styles: HashMap::new(), lists: HashMap::new(), usual: Look { font: "Liberation Serif".into(), size: 24, ..Look::default() }, sheet: Sheet::default(), depth: Vec::new(), counts: HashMap::new(), lost: Vec::new() };
    let roots = around.iter().map(|tree| tree.root_element()).chain([page.root_element()]);
    roots.for_each(|root| reader.learn(root));
    let body = page.root_element().children().find(|node| named(node, "body"))?.children().find(|node| named(node, "text"))?;
    let blocks = reader.blocks(body, &Form::default());
    if around.iter().flat_map(|tree| tree.descendants()).any(|node| (named(&node, "header") || named(&node, "footer")) && node.descendants().any(|node| node.is_text() && !node.text().unwrap_or_default().trim().is_empty())) {
        reader.lost.push("headers and footers");
    }
    Some(Document { blocks, sheet: reader.sheet, lost: reader.lost })
}

fn named(node: &Node, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

fn told<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes().find(|told| told.name() == name).map(|told| told.value())
}

/// A length such as `2.54cm`.
pub fn length(text: &str) -> Option<i32> {
    let text = text.trim();
    let unit = text.find(|letter: char| !letter.is_ascii_digit() && !matches!(letter, '.' | '-' | '+'))?;
    let value: f32 = text[..unit].parse().ok()?;
    let inches = match text[unit..].trim() {
        "cm" => value / 2.54,
        "mm" => value / 25.4,
        "in" => value,
        "pt" => value / 72.0,
        "pc" => value / 6.0,
        "px" => value / 96.0,
        _ => return None,
    };
    Some((inches.clamp(-100.0, 100.0) * INCH as f32).round() as i32)
}

fn colour(text: &str) -> Option<u32> {
    u32::from_str_radix(text.strip_prefix('#')?, 16).ok()
}

/// What a style changes, one word for each.
type Changes = Vec<(String, String)>;

#[derive(Default)]
struct Style {
    of: Option<String>,
    letters: Changes,
    line: Changes,
    /// Of a cell or a column.
    other: Changes,
    list: Option<String>,
}

#[derive(Clone)]
struct Level {
    mark: Mark,
    /// Where its text begins, and how far the mark stands in front of it.
    left: i32,
    first: i32,
}

struct Reader<'a> {
    pack: &'a Pack<'a>,
    fonts: HashMap<String, String>,
    styles: HashMap<String, Style>,
    lists: HashMap<String, Vec<Level>>,
    usual: Look,
    sheet: Sheet,
    /// The lists that are open, each with the name of its style.
    depth: Vec<String>,
    counts: HashMap<(String, usize), i32>,
    lost: Vec<&'static str>,
}

fn changes(node: Node, name: &str) -> Changes {
    let inside = node.children().filter(|part| named(part, name));
    inside.flat_map(|part| part.attributes()).map(|told| (told.name().to_string(), told.value().to_string())).collect()
}

impl Reader<'_> {
    fn learn(&mut self, root: Node) {
        for node in root.descendants().filter(Node::is_element) {
            match node.tag_name().name() {
                "font-face" => {
                    if let Some((name, family)) = told(node, "name").zip(told(node, "font-family")) {
                        self.fonts.insert(name.into(), family.trim_matches(['\'', '"']).into());
                    }
                }
                "default-style" if told(node, "family") == Some("paragraph") => {
                    let mut usual = self.usual.clone();
                    self.look(&changes(node, "text-properties"), &mut usual);
                    self.usual = usual;
                }
                "style" => {
                    let Some(name) = told(node, "name") else { continue };
                    let other = ["table-cell-properties", "table-column-properties", "table-properties"].iter().flat_map(|part| changes(node, part)).collect();
                    let style = Style { of: told(node, "parent-style-name").map(String::from), letters: changes(node, "text-properties"), line: changes(node, "paragraph-properties"), other, list: told(node, "list-style-name").filter(|name| !name.is_empty()).map(String::from) };
                    self.styles.insert(name.into(), style);
                }
                "list-style" => {
                    let levels = node.children().filter(Node::is_element).map(level).collect();
                    self.lists.insert(told(node, "name").unwrap_or_default().into(), levels);
                }
                "page-layout-properties" => {
                    let side = |name: &str, usual: i32| told(node, name).and_then(length).or(told(node, "margin").and_then(length)).unwrap_or(usual);
                    let long = |name: &str, usual: i32| told(node, name).and_then(length).unwrap_or(usual);
                    let now = self.sheet;
                    self.sheet = Sheet { w: long("page-width", now.w), h: long("page-height", now.h), left: side("margin-left", now.left), right: side("margin-right", now.right), top: side("margin-top", now.top), bottom: side("margin-bottom", now.bottom) };
                }
                _ => {}
            }
        }
    }

    /// A style and those it builds on, the lowest first.
    fn chain(&self, name: Option<&str>) -> Vec<&Style> {
        let mut chain = Vec::new();
        let mut next = name;
        while let Some(style) = next.and_then(|name| self.styles.get(name)).filter(|_| chain.len() < 20) {
            chain.push(style);
            next = style.of.as_deref();
        }
        chain.reverse();
        chain
    }

    fn look(&self, changes: &Changes, look: &mut Look) {
        for (name, value) in changes {
            match name.as_str() {
                "font-name" => look.font = self.fonts.get(value).unwrap_or(value).clone(),
                "font-family" => look.font = value.trim_matches(['\'', '"']).into(),
                "font-size" => {
                    let size = match value.strip_suffix('%') {
                        Some(part) => part.parse::<f32>().ok().map(|part| (look.size as f32 * part / 100.0) as i32),
                        None => length(value).map(|long| long / 10),
                    };
                    look.size = size.unwrap_or(look.size).clamp(2, 3276);
                }
                "font-weight" => look.bold = value == "bold" || value.parse::<i32>().is_ok_and(|weight| weight >= 600),
                "font-style" => look.italic = value != "normal",
                "text-underline-style" => look.under = value != "none",
                "text-line-through-style" => look.through = value != "none",
                "color" => look.ink = colour(value),
                "background-color" => look.back = colour(value),
                "text-position" => look.raised = if value.starts_with("super") || value.starts_with(|sign: char| ('1'..='9').contains(&sign)) { 1 } else if value.starts_with("sub") || value.starts_with('-') { -1 } else { 0 },
                "display" => look.hidden = value == "none",
                _ => {}
            }
        }
    }

    fn line(&mut self, node: Node, around: &Form, blocks: &mut Vec<Block>) {
        let style = told(node, "style-name");
        let (mut look, mut form) = (self.usual.clone(), around.clone());
        for style in self.chain(style) {
            self.look(&style.letters, &mut look);
            form_of(&style.line, &mut form, around.mark != Mark::None);
        }
        let mut line = Line { form, ..Line::default() };
        self.pieces(node, &look, &mut line);
        if line.pieces.is_empty() {
            line.bare = Some((look.font, look.size));
        }
        blocks.push(Block::Line(line));
    }

    fn pieces(&mut self, node: Node, look: &Look, line: &mut Line) {
        for part in node.children() {
            if part.is_text() {
                let text = part.text().unwrap_or_default();
                let is_first = line.pieces.is_empty();
                line.write(&folded(text, is_first), look);
                continue;
            }
            match part.tag_name().name() {
                "span" => {
                    let mut look = look.clone();
                    self.chain(told(part, "style-name")).iter().for_each(|style| self.look(&style.letters, &mut look));
                    self.pieces(part, &look, line);
                }
                "a" => {
                    let look = Look { link: told(part, "href").map(String::from), ..look.clone() };
                    self.pieces(part, &look, line);
                }
                "s" => line.write(&" ".repeat(told(part, "c").and_then(|count| count.parse().ok()).unwrap_or(1).min(1000)), look),
                "tab" => line.write("\t", look),
                "line-break" => line.write("\n", look),
                "note" => {
                    if !self.lost.contains(&"footnotes") {
                        self.lost.push("footnotes");
                    }
                }
                "annotation" => {
                    if !self.lost.contains(&"comments") {
                        self.lost.push("comments");
                    }
                }
                "frame" => {
                    let size = told(part, "width").and_then(length).zip(told(part, "height").and_then(length));
                    let image = part.children().filter(|part| named(part, "image")).find_map(|image| crate::picture::ready(self.pack.read(told(image, "href")?.trim_start_matches("./"))?, size));
                    match image {
                        Some(picture) => line.pieces.push(Piece::Picture(picture)),
                        None => self.pieces(part, look, line),
                    }
                }
                // Marks of places and what was deleted say nothing.
                "bookmark" | "bookmark-start" | "bookmark-end" | "tracked-changes" | "annotation-end" => {}
                _ => self.pieces(part, look, line),
            }
        }
    }

    fn blocks(&mut self, node: Node, around: &Form) -> Vec<Block> {
        let mut blocks = Vec::new();
        for node in node.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "p" | "h" => self.line(node, around, &mut blocks),
                "list" => self.list(node, &mut blocks),
                "table" => {
                    let rows = self.table(node);
                    blocks.push(Block::Table(rows));
                }
                "tracked-changes" | "sequence-decls" | "forms" => {}
                _ => blocks.extend(self.blocks(node, around)),
            }
        }
        blocks
    }

    fn list(&mut self, node: Node, blocks: &mut Vec<Block>) {
        let name = told(node, "style-name").map(String::from).or_else(|| self.depth.last().cloned()).or_else(|| {
            // The style of its first line may name the list.
            let line = node.descendants().find(|node| named(node, "p") || named(node, "h"))?;
            self.chain(told(line, "style-name")).iter().rev().find_map(|style| style.list.clone())
        });
        let (name, depth) = (name.unwrap_or_default(), self.depth.len());
        self.depth.push(name.clone());
        let usual = Level { mark: Mark::Dot, left: 720 * (depth as i32 + 1), first: -360 };
        let level = self.lists.get(&name).and_then(|levels| levels.get(depth)).cloned().unwrap_or(usual);
        if told(node, "continue-numbering") != Some("true") {
            self.counts.remove(&(name.clone(), depth));
        }
        for item in node.children().filter(Node::is_element) {
            let mut form = Form { left: level.left, first: level.first, mark: level.mark.clone(), ..Form::default() };
            if let (Mark::Number(_, at, _), true) = (&mut form.mark, named(&item, "list-item")) {
                let count = self.counts.entry((name.clone(), depth)).or_insert(*at - 1);
                *count = told(item, "start-value").and_then(|at| at.parse().ok()).unwrap_or(*count + 1);
                *at = *count;
            }
            for part in item.children().filter(Node::is_element) {
                if named(&part, "list") {
                    self.list(part, blocks);
                } else {
                    self.line(part, &form, blocks);
                    // Only its first line has the mark.
                    (form.mark, form.first) = (Mark::None, 0);
                }
            }
        }
        self.depth.pop();
    }

    fn other(&self, name: Option<&str>, change: &str) -> Option<String> {
        self.chain(name).iter().rev().flat_map(|style| &style.other).find(|(known, _)| known == change).map(|(_, value)| value.clone())
    }

    fn table(&mut self, node: Node) -> Vec<Row> {
        let mut columns = Vec::new();
        for column in node.descendants().filter(|node| named(node, "table-column")) {
            let wide = self.other(told(column, "style-name"), "column-width").and_then(|long| length(&long)).unwrap_or(1700);
            let count = told(column, "number-columns-repeated").and_then(|count| count.parse().ok()).unwrap_or(1usize);
            columns.extend(std::iter::repeat_n(wide, count.min(64)));
        }
        let left = self.other(told(node, "style-name"), "margin-left").and_then(|long| length(&long)).unwrap_or(0);
        let mut rows = Vec::new();
        for row in node.descendants().filter(|node| named(node, "table-row")) {
            let (mut cells, mut column) = (Vec::new(), 0);
            for cell in row.children().filter(|node| named(node, "table-cell")) {
                let span = told(cell, "number-columns-spanned").and_then(|count| count.parse().ok()).unwrap_or(1usize).clamp(1, 64);
                let style = told(cell, "style-name");
                let mut lines = Vec::new();
                for block in self.blocks(cell, &Form::default()) {
                    match block {
                        Block::Line(line) => lines.push(line),
                        Block::Table(rows) => rows.into_iter().flat_map(|row| row.cells).for_each(|cell| lines.extend(cell.lines)),
                    }
                }
                let has_frame = ["border", "border-top", "border-bottom", "border-left"].iter().any(|side| self.other(style, side).is_some_and(|border| border != "none"));
                cells.push(Cell { w: columns.iter().skip(column).take(span).sum::<i32>().max(200), lines, back: self.other(style, "background-color").and_then(|text| colour(&text)), has_frame, ..Cell::default() });
                column += span;
            }
            if !cells.is_empty() {
                rows.push(Row { left, cells });
            }
        }
        rows
    }
}

/// Breaks and several spaces in the file count as one space.
fn folded(text: &str, is_first: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        let is_space = matches!(letter, ' ' | '\t' | '\r' | '\n');
        if !is_space {
            out.push(letter);
        } else if !out.ends_with(' ') && !(out.is_empty() && is_first) {
            out.push(' ');
        }
    }
    out
}

fn form_of(changes: &Changes, form: &mut Form, is_in_list: bool) {
    for (name, value) in changes {
        let long = length(value);
        match name.as_str() {
            "text-align" => {
                form.side = match value.as_str() {
                    "center" => Side::Centre,
                    "end" | "right" => Side::Right,
                    "justify" => Side::Both,
                    _ => Side::Left,
                }
            }
            // In a list its level says where the text begins.
            "margin-left" if !is_in_list => form.left = long.unwrap_or(form.left),
            "text-indent" if !is_in_list => form.first = long.unwrap_or(form.first),
            "margin-right" => form.right = long.unwrap_or(form.right),
            "margin-top" => form.before = long.unwrap_or(form.before),
            "margin-bottom" => form.after = long.unwrap_or(form.after),
            "line-height" => form.gap = value.strip_suffix('%').and_then(|part| part.parse::<f32>().ok()).map(|part| Gap::Times((part * 2.4) as i32)).or(long.map(Gap::Exactly)),
            "line-height-at-least" => form.gap = long.map(Gap::AtLeast),
            "break-before" => form.new_page = value == "page",
            _ => {}
        }
    }
}

fn level(node: Node) -> Level {
    let depth = told(node, "level").and_then(|at| at.parse::<i32>().ok()).unwrap_or(1);
    let place = node.descendants().find(|node| named(node, "list-level-label-alignment")).or(node.children().find(|node| named(node, "list-level-properties")));
    let long = |name: &str| place.and_then(|place| told(place, name)).and_then(length);
    let left = long("margin-left").or(long("space-before").map(|space| space + long("min-label-width").unwrap_or(360))).unwrap_or(depth * 720);
    let first = long("text-indent").or(long("min-label-width").map(|wide| -wide)).unwrap_or(-360);
    let mark = if named(&node, "list-level-style-number") {
        let count = match told(node, "num-format") {
            Some("a") => Count::Small,
            Some("A") => Count::Large,
            Some("i") => Count::SmallRoman,
            Some("I") => Count::LargeRoman,
            Some("") | None => return Level { mark: Mark::None, left, first },
            _ => Count::Digits,
        };
        let after = told(node, "num-suffix").and_then(|after| after.chars().next()).unwrap_or('.');
        Mark::Number(count, told(node, "start-value").and_then(|at| at.parse().ok()).unwrap_or(1), after)
    } else {
        Mark::Dot
    };
    Level { mark, left, first }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::pack;

    #[test]
    fn lengths_are_read() {
        assert_eq!(["2.54cm", "1in", "72pt", "25.4mm", "96px", "-0.5in"].map(length), [Some(1440), Some(1440), Some(1440), Some(1440), Some(1440), Some(-720)]);
        assert_eq!([length("12"), length("cm"), length("")], [None; 3]);
    }

    #[test]
    fn a_document_is_read() {
        let page = r##"<o:document-content xmlns:o="o" xmlns:s="s" xmlns:f="f" xmlns:t="t" xmlns:b="b" xmlns:x="x">
            <o:automatic-styles>
              <s:style s:name="P1" s:family="paragraph" s:parent-style-name="Head"><s:paragraph-properties f:text-align="center"/></s:style>
              <s:style s:name="T1" s:family="text"><s:text-properties f:font-weight="bold" f:color="#c00000"/></s:style>
              <s:style s:name="C" s:family="table-column"><s:table-column-properties s:column-width="2in"/></s:style>
              <s:style s:name="Z" s:family="table-cell"><s:table-cell-properties f:border="0.5pt solid #000000" f:background-color="#ffeedd"/></s:style>
              <t:list-style s:name="L1"><t:list-level-style-number t:level="1" s:num-format="1" s:num-suffix=")"/><t:list-level-style-bullet t:level="2"/></t:list-style>
            </o:automatic-styles>
            <o:body><o:text>
              <t:h t:style-name="P1">Big   <t:span t:style-name="T1">red</t:span></t:h>
              <t:list t:style-name="L1"><t:list-item><t:p>one</t:p><t:list><t:list-item><t:p>inner</t:p></t:list-item></t:list></t:list-item><t:list-item><t:p>two</t:p><t:p>more</t:p></t:list-item></t:list>
              <b:table><b:table-column b:style-name="C" b:number-columns-repeated="2"/><b:table-row><b:table-cell b:style-name="Z" b:number-columns-spanned="2"><t:p>wide</t:p></b:table-cell><b:covered-table-cell/></b:table-row></b:table>
              <t:p>a<t:s t:c="3"/>b<t:tab/><t:a x:href="https://example.com/">c</t:a><t:line-break/>d</t:p>
            </o:text></o:body></o:document-content>"##;
        let around = r##"<o:document-styles xmlns:o="o" xmlns:s="s" xmlns:f="f" xmlns:v="v"><o:font-face-decls><s:font-face s:name="Big1" v:font-family="'Big Font'"/></o:font-face-decls><o:styles><s:default-style s:family="paragraph"><s:text-properties f:font-size="10pt"/></s:default-style><s:style s:name="Head" s:family="paragraph"><s:paragraph-properties f:margin-top="12pt" f:line-height="150%"/><s:text-properties s:font-name="Big1" f:font-size="200%"/></s:style></o:styles><s:page-layout><s:page-layout-properties f:page-width="8.5in" f:page-height="11in" f:margin="1in" f:margin-left="0.5in"/></s:page-layout></o:document-styles>"##;
        let document = read(&pack(&[("content.xml".into(), page.as_bytes().to_vec()), ("styles.xml".into(), around.as_bytes().to_vec())])).unwrap();
        let Block::Line(head) = &document.blocks[0] else { panic!() };
        let big = Look { font: "Big Font".into(), size: 40, ..Look::default() };
        assert_eq!(head.pieces, [Piece::Text("Big ".into(), big.clone()), Piece::Text("red".into(), Look { bold: true, ink: Some(0xC00000), ..big })]);
        assert_eq!((head.form.side, head.form.before, head.form.gap), (Side::Centre, 240, Some(Gap::Times(360))));
        let lines: Vec<_> = document.blocks.iter().filter_map(|block| if let Block::Line(line) = block { Some((line.text(), line.form.mark.clone())) } else { None }).collect();
        let number = |at| Mark::Number(Count::Digits, at, ')');
        assert_eq!(lines[1..5], [("one".into(), number(1)), ("inner".into(), Mark::Dot), ("two".into(), number(2)), ("more".into(), Mark::None)]);
        assert_eq!(lines[5].0, "a   b\tc\nd");
        let Some(Block::Table(rows)) = document.blocks.iter().find(|block| matches!(block, Block::Table(_))) else { panic!() };
        assert_eq!((rows[0].cells.len(), rows[0].cells[0].w, rows[0].cells[0].back, rows[0].cells[0].has_frame), (1, 5760, Some(0xFFEEDD), true));
        assert_eq!((document.sheet.w, document.sheet.left, document.sheet.right), (12240, 720, 1440));
    }
}
