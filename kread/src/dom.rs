//! Web pages as a tree. People and programs write them carelessly, so nothing in them is wrong, only odd.

#[derive(Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub told: Vec<(String, String)>,
    pub inside: Vec<Part>,
}

#[derive(Debug, PartialEq)]
pub enum Part {
    Text(String),
    Node(Node),
}

/// Deeper ones are taken as if they stood beside each other.
const DEEPEST: usize = 200;
const ALONE: [&str; 16] = ["area", "base", "basefont", "br", "col", "embed", "frame", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
/// What stands in them is no page.
const RAW: [&str; 6] = ["script", "style", "textarea", "title", "xmp", "noembed"];
/// These end a paragraph that was left open.
const BLOCKS: [&str; 27] = ["address", "article", "aside", "blockquote", "center", "dir", "div", "dl", "fieldset", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "main", "menu", "ol", "p", "pre", "section", "table", "ul"];

impl Node {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.told.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str())
    }

    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.inside.iter().filter_map(|part| if let Part::Node(node) = part { Some(node) } else { None })
    }

    /// Every one in it with one of these names, at any depth, as they come.
    pub fn all<'a>(&'a self, names: &[&str], found: &mut Vec<&'a Node>) {
        for node in self.nodes() {
            if names.contains(&node.name.as_str()) {
                found.push(node);
            }
            node.all(names, found);
        }
    }

    pub fn first(&self, name: &str) -> Option<&Node> {
        self.nodes().find_map(|node| if node.name == name { Some(node) } else { node.first(name) })
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        self.gather(&mut text);
        text
    }

    fn gather(&self, text: &mut String) {
        for part in &self.inside {
            match part {
                Part::Text(piece) => text.push_str(piece),
                Part::Node(node) => node.gather(text),
            }
        }
    }
}

struct Builder {
    /// What is open, from the page itself to the innermost.
    open: Vec<Node>,
}

impl Builder {
    fn text(&mut self, text: String) {
        if !text.is_empty() {
            self.top().inside.push(Part::Text(text));
        }
    }

    fn top(&mut self) -> &mut Node {
        self.open.last_mut().expect("the page itself is never closed")
    }

    /// Closes everything from the innermost up to `at`, and that as well.
    fn close(&mut self, at: usize) {
        while self.open.len() > at.max(1) {
            if let Some(node) = self.open.pop() {
                self.top().inside.push(Part::Node(node));
            }
        }
    }

    /// The innermost open one of `names`, if none of `walls` is between.
    fn find(&self, names: &[&str], walls: &[&str]) -> Option<usize> {
        let at = self.open.iter().rposition(|node| names.contains(&node.name.as_str()) || walls.contains(&node.name.as_str()))?;
        names.contains(&self.open[at].name.as_str()).then_some(at)
    }

    /// Ends what cannot go on when `name` begins.
    fn make_room(&mut self, name: &str) {
        const CELLS: [&str; 3] = ["td", "th", "table"];
        let ends: Option<(&[&str], &[&str])> = match name {
            "li" => Some((&["li"], &["ul", "ol", "menu", "dir", "table"])),
            "dt" | "dd" => Some((&["dt", "dd"], &["dl", "table"])),
            "td" | "th" => Some((&["td", "th"], &["tr", "table"])),
            "tr" => Some((&["tr"], &["table"])),
            "thead" | "tbody" | "tfoot" => Some((&["thead", "tbody", "tfoot"], &["table"])),
            "option" => Some((&["option"], &["select"])),
            _ if BLOCKS.contains(&name) => Some((&["p"], &CELLS)),
            _ => None,
        };
        if let Some(at) = ends.and_then(|(names, walls)| self.find(names, walls)) {
            self.close(at);
        }
    }

    fn begin(&mut self, node: Node) {
        self.make_room(&node.name);
        if self.open.len() < DEEPEST {
            self.open.push(node);
        }
    }

    fn end(&mut self, name: &str) {
        let walls: &[&str] = if ["table", "tr", "td", "th", "tbody", "thead", "tfoot"].contains(&name) { &[] } else { &["td", "th", "table"] };
        if let Some(at) = self.find(&[name], walls) {
            self.close(at);
        }
    }
}

pub fn parse(text: &str) -> Node {
    let mut builder = Builder { open: vec![Node::default()] };
    let mut left = text;
    while let Some(at) = left.find('<') {
        builder.text(letters(&left[..at]));
        left = &left[at..];
        if let Some(rest) = left.strip_prefix("<!--") {
            left = rest.split_once("-->").map_or("", |(_, after)| after);
        } else if left.starts_with("<!") || left.starts_with("<?") {
            left = left.split_once('>').map_or("", |(_, after)| after);
        } else if let Some(rest) = left.strip_prefix("</") {
            let (name, after) = rest.split_once('>').unwrap_or((rest, ""));
            builder.end(name.trim().to_lowercase().split_whitespace().next().unwrap_or_default());
            left = after;
        } else if left[1..].starts_with(|letter: char| letter.is_ascii_alphabetic()) {
            let (node, is_whole, after) = tag(&left[1..]);
            left = after;
            if ALONE.contains(&node.name.as_str()) || is_whole {
                builder.make_room(&node.name);
                builder.top().inside.push(Part::Node(node));
            } else if RAW.contains(&node.name.as_str()) {
                let end = format!("</{}", node.name);
                let until = find_plain(left, &end).unwrap_or(left.len());
                let inside = if node.name == "title" || node.name == "textarea" { letters(&left[..until]) } else { left[..until].to_string() };
                builder.top().inside.push(Part::Node(Node { inside: vec![Part::Text(inside)], ..node }));
                left = left[until..].split_once('>').map_or("", |(_, after)| after);
            } else {
                builder.begin(node);
            }
        } else {
            builder.text("<".into());
            left = &left[1..];
        }
    }
    builder.text(letters(left));
    builder.close(1);
    builder.open.pop().unwrap_or_default()
}

/// Where `what`, in small letters, begins, however it is written.
fn find_plain(text: &str, what: &str) -> Option<usize> {
    text.as_bytes().windows(what.len()).position(|part| part.eq_ignore_ascii_case(what.as_bytes()))
}

/// Reads what stands between `<` and `>`. Says whether it ends with `/>`, which only means something in what is no HTML,
/// such as `<o:p/>`.
fn tag(text: &str) -> (Node, bool, &str) {
    let long = text.find(|letter: char| letter.is_whitespace() || letter == '>' || letter == '/').unwrap_or(text.len());
    let mut node = Node { name: text[..long].to_lowercase(), ..Node::default() };
    let mut left = &text[long..];
    loop {
        left = left.trim_start();
        if let Some(rest) = left.strip_prefix('>') {
            return (node, false, rest);
        }
        if let Some(rest) = left.strip_prefix("/>") {
            let is_whole = node.name.contains(':');
            return (node, is_whole, rest);
        }
        if left.is_empty() {
            return (node, false, left);
        }
        let end = left.find(|letter: char| letter.is_whitespace() || "=>".contains(letter)).unwrap_or(left.len()).max(1);
        let end = (end..=left.len()).find(|end| left.is_char_boundary(*end)).unwrap_or(left.len());
        let name = left[..end].trim_end_matches('/').to_lowercase();
        // The slash of an end is not part of a name.
        left = if left[..end].ends_with('/') && left[end..].starts_with('>') { &left[end - 1..] } else { &left[end..] };
        let behind = left.trim_start();
        let mut value = String::new();
        if let Some(rest) = behind.strip_prefix('=') {
            let rest = rest.trim_start();
            let (told, after) = match rest.chars().next() {
                Some(mark @ ('"' | '\'')) => rest[1..].split_once(mark).unwrap_or((&rest[1..], "")),
                _ => rest.split_at(rest.find(|letter: char| letter.is_whitespace() || letter == '>').unwrap_or(rest.len())),
            };
            (value, left) = (letters(told), after);
        }
        if !name.is_empty() && node.told.iter().all(|(known, _)| *known != name) {
            node.told.push((name, value));
        }
    }
}

/// Text with its `&amp;` and the like turned into what they stand for.
pub fn letters(text: &str) -> String {
    const LONGEST: usize = 12;
    let mut out = String::with_capacity(text.len());
    let mut left = text;
    while let Some(at) = left.find('&') {
        out.push_str(&left[..at]);
        left = &left[at + 1..];
        let long = left.bytes().take(LONGEST).take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'#').count();
        match letter(&left[..long]) {
            Some(letter) => {
                out.push(letter);
                left = left[long..].strip_prefix(';').unwrap_or(&left[long..]);
            }
            None => out.push('&'),
        }
    }
    out.push_str(left);
    out
}

fn letter(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let hex = number.strip_prefix(['x', 'X']);
        let code = hex.map_or_else(|| number.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())?;
        // Those from Windows' own alphabet are written as if they were the web's.
        const WINDOWS: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8D}Ž\u{8F}\u{90}‘’“”•–—˜™š›œ\u{9D}žŸ";
        return if (128..160).contains(&code) { WINDOWS.chars().nth(code as usize - 128) } else { char::from_u32(code).filter(|letter| *letter != '\0') };
    }
    const LATIN: [&str; 96] = [
        "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf", "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro", "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12",
        "frac34", "iquest", "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave", "Eacute", "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute", "Ocirc", "Otilde", "Ouml", "times",
        "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute", "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil", "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde",
        "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc", "uuml", "yacute", "thorn", "yuml",
    ];
    const OTHERS: [(&str, char); 58] = [
        ("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\''), ("AMP", '&'), ("LT", '<'), ("GT", '>'), ("QUOT", '"'),
        ("euro", '€'), ("trade", '™'), ("hellip", '…'), ("ndash", '–'), ("mdash", '—'), ("lsquo", '‘'), ("rsquo", '’'), ("sbquo", '‚'), ("ldquo", '“'), ("rdquo", '”'), ("bdquo", '„'),
        ("lsaquo", '‹'), ("rsaquo", '›'), ("bull", '•'), ("dagger", '†'), ("Dagger", '‡'), ("permil", '‰'), ("prime", '′'), ("Prime", '″'), ("larr", '←'), ("uarr", '↑'), ("rarr", '→'), ("darr", '↓'), ("harr", '↔'),
        ("minus", '−'), ("infin", '∞'), ("asymp", '≈'), ("ne", '≠'), ("le", '≤'), ("ge", '≥'), ("sum", '∑'), ("radic", '√'), ("part", '∂'), ("Omega", 'Ω'), ("alpha", 'α'), ("beta", 'β'), ("pi", 'π'), ("mu", 'μ'), ("lambda", 'λ'),
        ("OElig", 'Œ'), ("oelig", 'œ'), ("Scaron", 'Š'), ("scaron", 'š'), ("ensp", ' '), ("emsp", ' '), ("thinsp", ' '), ("zwnj", '\u{200C}'), ("zwj", '\u{200D}'), ("check", '✓'),
    ];
    let latin = LATIN.iter().position(|known| *known == name).and_then(|at| char::from_u32(160 + at as u32));
    latin.or_else(|| OTHERS.iter().find(|(known, _)| *known == name).map(|(_, letter)| *letter))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tree in short: `p(a,b(c))`.
    fn drawn(node: &Node) -> String {
        let parts = node.inside.iter().map(|part| match part {
            Part::Text(text) => text.trim().to_string(),
            Part::Node(node) if node.inside.is_empty() => node.name.clone(),
            Part::Node(node) => format!("{}({})", node.name, drawn(node)),
        });
        parts.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(",")
    }

    #[test]
    fn what_was_left_open_is_closed() {
        assert_eq!(drawn(&parse("<p>a<p>b<div>c</div>")), "p(a),p(b),div(c)");
        assert_eq!(drawn(&parse("<ul><li>a<ul><li>b</ul><li>c</ul>d")), "ul(li(a,ul(li(b))),li(c)),d");
        assert_eq!(drawn(&parse("<table><tr><td>a<td>b<tr><td>c</div>d</table>e")), "table(tr(td(a),td(b)),tr(td(c,d))),e");
        assert_eq!(drawn(&parse("<table><tr><td><table><tr><td>x</table>y<td>z")), "table(tr(td(table(tr(td(x))),y),td(z)))");
        assert_eq!(drawn(&parse("<b>a<i>b</b>c")), "b(a,i(b)),c");
        assert_eq!(drawn(&parse("a</p>b<br/>c<o:p/>d")), "a,b,br,c,o:p,d");
    }

    #[test]
    fn what_is_told_is_read_however_it_is_written() {
        let page = parse("<A HREF='x.htm?a=1&amp;b=2' name=here target = _new checked title=\"a > b\">t</a><img src=a.png/><input disabled>");
        let nodes: Vec<&Node> = page.nodes().collect();
        assert_eq!([nodes[0].get("href"), nodes[0].get("name"), nodes[0].get("target"), nodes[0].get("checked"), nodes[0].get("title")], [Some("x.htm?a=1&b=2"), Some("here"), Some("_new"), Some(""), Some("a > b")]);
        assert_eq!((nodes[1].get("src"), nodes[2].get("disabled")), (Some("a.png/"), Some("")));
    }

    #[test]
    fn programs_and_comments_are_no_text() {
        assert_eq!(drawn(&parse("a<!-- <p>no --><script>if (a<b) '</p>'</SCRIPT>b<!DOCTYPE x><style>p > a {}</style>")), "a,script(if (a<b) '</p>'),b,style(p > a {})");
        assert_eq!(drawn(&parse("1 < 2 & 3 <")), "1,<,2 & 3,<");
    }

    #[test]
    fn letters_with_names_are_read() {
        assert_eq!(letters("a&amp;b &uuml;&Uuml;&nbsp;&#252;&#xFC;&#150;&copy &bogus; &"), "a&b üÜ\u{A0}üü–© &bogus; &");
        assert_eq!(letters("&yuml;&nbsp"), "ÿ\u{A0}");
    }

    #[test]
    fn nothing_brings_it_down() {
        for text in ["<", "<a", "<a b", "<a b=", "<a b='", "</", "<!--", "<script>", "<a =>", "<é>", "<a é=ü>", "&#99999999;", "&#0;"] {
            parse(text);
        }
        let deep = parse(&"<div>".repeat(5000));
        assert!(drawn(&deep).len() < 5000 * 5);
    }
}
