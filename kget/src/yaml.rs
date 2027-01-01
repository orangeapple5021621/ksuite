//! Reads the text form in which the catalogue describes programs. Everything stays text: "1.10" is a version, not
//! the number 1.1.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Text(String),
    List(Vec<Node>),
    Map(Vec<(String, Node)>),
}

static NOTHING: Node = Node::Text(String::new());

impl Node {
    pub fn get(&self, key: &str) -> &Node {
        match self {
            Node::Map(all) => all.iter().find(|(name, _)| name == key).map_or(&NOTHING, |(_, value)| value),
            _ => &NOTHING,
        }
    }

    pub fn has(&self, key: &str) -> bool {
        matches!(self, Node::Map(all) if all.iter().any(|(name, _)| name == key))
    }

    /// What stands there, or nothing.
    pub fn text(&self, key: &str) -> String {
        match self.get(key) {
            Node::Text(text) => text.trim().to_string(),
            _ => String::new(),
        }
    }

    pub fn list(&self, key: &str) -> &[Node] {
        match self.get(key) {
            Node::List(all) => all,
            _ => &[],
        }
    }

    pub fn words(&self, key: &str) -> Vec<String> {
        self.list(key).iter().filter_map(|one| if let Node::Text(text) = one { Some(text.clone()) } else { None }).collect()
    }
}

/// Deeper than anything in the catalogue; what goes further is not meant well.
const DEEPEST: usize = 24;

struct Reader {
    lines: Vec<String>,
    at: usize,
    depth: usize,
    /// Parts that are written once and used in several places.
    named: HashMap<String, Node>,
}

pub fn read(text: &str) -> Option<Node> {
    let lines = text.trim_start_matches('\u{FEFF}').lines().map(|line| line.trim_end().to_string());
    let lines = lines.filter(|line| !line.starts_with("---") && !line.starts_with('%')).take_while(|line| line != "...").collect();
    let mut reader = Reader { lines, at: 0, depth: 0, named: HashMap::new() };
    let node = reader.node(0)?;
    reader.skip();
    (reader.at >= reader.lines.len()).then_some(node)
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_item(line: &str) -> bool {
    line == "-" || line.starts_with("- ")
}

/// Takes `name: value` apart. The value may be on the next lines.
fn pair(line: &str) -> Option<(String, &str)> {
    if let Some(quote) = line.chars().next().filter(|c| "\"'".contains(*c)) {
        let end = line[1..].find(quote)? + 1;
        let value = line[end + 1..].strip_prefix(':')?;
        return (value.is_empty() || value.starts_with(' ')).then(|| (line[1..end].into(), value.trim_start()));
    }
    let at = line.find(": ").or_else(|| line.ends_with(':').then(|| line.len() - 1))?;
    Some((line[..at].trim_end().into(), line[at + 1..].trim_start()))
}

impl Reader {
    /// To the next line that says something.
    fn skip(&mut self) {
        while self.lines.get(self.at).is_some_and(|line| line.is_empty() || line.trim_start().starts_with('#')) {
            self.at += 1;
        }
    }

    /// Whatever begins at the next line, if that is far enough to the right.
    fn node(&mut self, least: usize) -> Option<Node> {
        self.skip();
        let Some(line) = self.lines.get(self.at).filter(|line| indent(line) >= least) else { return Some(NOTHING.clone()) };
        self.depth += 1;
        if self.depth > DEEPEST {
            return None;
        }
        let (own, words) = (indent(line), line.trim_start().to_string());
        let node = if is_item(&words) {
            self.items(own)
        } else if !words.starts_with(['[', '{']) && pair(&words).is_some() {
            self.pairs(own)
        } else {
            self.value(&words, own.checked_sub(1))
        };
        self.depth -= 1;
        node
    }

    fn items(&mut self, own: usize) -> Option<Node> {
        let mut all = Vec::new();
        loop {
            self.skip();
            let Some(line) = self.lines.get(self.at).filter(|line| indent(line) == own && is_item(&line[own..])) else { return Some(Node::List(all)) };
            let rest = line[own + 1..].trim_start().to_string();
            if rest.is_empty() {
                self.at += 1;
                all.push(self.node(own + 1)?);
            } else if !rest.starts_with(['[', '{', '|', '>', '&', '*']) && (is_item(&rest) || pair(&rest).is_some()) {
                // What stands after the dash goes on below at the same distance from the edge.
                let place = line.len() - rest.len();
                self.lines[self.at] = format!("{}{rest}", " ".repeat(place));
                all.push(self.node(own + 1)?);
            } else {
                all.push(self.value(&rest, Some(own))?);
            }
        }
    }

    fn pairs(&mut self, own: usize) -> Option<Node> {
        let mut all = Vec::new();
        loop {
            self.skip();
            let Some(line) = self.lines.get(self.at).filter(|line| indent(line) == own && !is_item(&line[own..])) else { return Some(Node::Map(all)) };
            let line = line[own..].to_string();
            let (name, value) = pair(&line)?;
            all.push((name, self.value(value, Some(own))?));
        }
    }

    /// The value that begins with these words in the present line and belongs to something at `parent`.
    fn value(&mut self, words: &str, parent: Option<usize>) -> Option<Node> {
        if let Some(rest) = words.strip_prefix('&') {
            let (name, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            let node = self.value(rest.trim_start(), parent)?;
            self.named.insert(name.into(), node.clone());
            return Some(node);
        }
        if let Some(name) = words.strip_prefix('*') {
            self.at += 1;
            return self.named.get(name.trim()).cloned();
        }
        match words.chars().next() {
            None | Some('#') => {
                self.at += 1;
                self.below(parent)
            }
            Some('|' | '>') => Some(Node::Text(self.block(words, parent))),
            Some(quote @ ('"' | '\'')) => self.quoted(words, quote).map(Node::Text),
            Some('[' | '{') => self.flow(words),
            _ => Some(Node::Text(self.plain(words, parent))),
        }
    }

    /// The value of a name that has none beside it. Lists may begin right below their name.
    fn below(&mut self, parent: Option<usize>) -> Option<Node> {
        self.skip();
        let own = parent.map_or(0, |parent| parent + 1);
        match (self.lines.get(self.at), parent) {
            (Some(line), Some(parent)) if indent(line) == parent && is_item(&line[parent..]) => self.items(parent),
            _ => self.node(own),
        }
    }

    fn goes_on(&self, parent: Option<usize>) -> Option<String> {
        let line = self.lines.get(self.at)?;
        (line.is_empty() || parent.is_none_or(|parent| indent(line) > parent)).then(|| line.trim_start().to_string())
    }

    fn plain(&mut self, words: &str, parent: Option<usize>) -> String {
        let without_note = |line: &str| line.find(" #").map_or(line, |at| &line[..at]).trim_end().to_string();
        let mut parts = vec![without_note(words)];
        self.at += 1;
        while let Some(line) = self.goes_on(parent).filter(|line| !line.starts_with('#')) {
            parts.push(without_note(&line));
            self.at += 1;
        }
        fold(&parts).trim_end().to_string()
    }

    fn quoted(&mut self, words: &str, quote: char) -> Option<String> {
        let (mut all, mut line) = (String::new(), words[1..].to_string());
        // So much was written with a backslash and is no mere space at the end of a line.
        let mut kept = 0;
        loop {
            let mut letters = line.chars();
            let mut joins = false;
            while let Some(c) = letters.next() {
                match c {
                    '\'' if quote == '\'' && letters.as_str().starts_with('\'') => {
                        letters.next();
                        all.push('\'');
                    }
                    c if c == quote => {
                        self.at += 1;
                        return Some(all);
                    }
                    '\\' if quote == '"' => match letters.next() {
                        None => joins = true,
                        Some(c) => {
                            all.push(escaped(c, &mut letters)?);
                            kept = all.len();
                        }
                    },
                    c => all.push(c),
                }
            }
            let mut empty = 0;
            self.at += 1;
            while self.lines.get(self.at)?.is_empty() {
                (self.at, empty) = (self.at + 1, empty + 1);
            }
            if !joins {
                all.truncate(all.trim_end().len().max(kept));
                all.push_str(&if empty > 0 { "\n".repeat(empty) } else { " ".into() });
            }
            line = self.lines[self.at].trim_start().to_string();
        }
    }

    /// Lines that are kept as they are (`|`) or run into each other (`>`).
    fn block(&mut self, words: &str, parent: Option<usize>) -> String {
        self.at += 1;
        let given = words.chars().find_map(|c| c.to_digit(10)).map(|wide| wide as usize + parent.unwrap_or(0));
        let first = self.lines[self.at..].iter().find(|line| !line.is_empty());
        let own = given.or(first.map(|line| indent(line))).unwrap_or(0).max(parent.map_or(0, |parent| parent + 1));
        let mut parts = Vec::new();
        while let Some(line) = self.lines.get(self.at).filter(|line| line.is_empty() || indent(line) >= own) {
            parts.push(line.get(own..).unwrap_or_default().to_string());
            self.at += 1;
        }
        let text = if words.starts_with('>') { fold(&parts) } else { parts.join("\n") };
        text.trim_end().to_string()
    }

    /// `[a, b]` and `{a: b}`, which only stand where something is short or empty.
    fn flow(&mut self, words: &str) -> Option<Node> {
        let mut all = words.to_string();
        self.at += 1;
        while depth(&all) > 0 {
            all.push(' ');
            all.push_str(self.lines.get(self.at)?.trim_start());
            self.at += 1;
        }
        let (node, _) = flow(all.trim_start(), 0)?;
        Some(node)
    }
}

/// Lines become spaces, and empty lines become lines.
fn fold(parts: &[String]) -> String {
    let mut all = String::new();
    for part in parts {
        match part.as_str() {
            "" => all.push('\n'),
            part => {
                if !all.is_empty() && !all.ends_with('\n') {
                    all.push(' ');
                }
                all.push_str(part);
            }
        }
    }
    all
}

fn escaped(c: char, letters: &mut std::str::Chars) -> Option<char> {
    let mut code = |digits: usize| {
        let number = u32::from_str_radix(letters.as_str().get(..digits)?, 16).ok()?;
        letters.nth(digits - 1);
        Some(number)
    };
    Some(match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '0' => '\0',
        'a' => '\u{7}',
        'b' => '\u{8}',
        'e' => '\u{1B}',
        'f' => '\u{C}',
        'v' => '\u{B}',
        'N' => '\u{85}',
        '_' => '\u{A0}',
        'L' => '\u{2028}',
        'P' => '\u{2029}',
        'x' => char::from_u32(code(2)?)?,
        'U' => char::from_u32(code(8)?)?,
        'u' => match code(4)? {
            // Two halves of one letter, as other languages count.
            high @ 0xD800..=0xDBFF => {
                letters.as_str().strip_prefix("\\u")?;
                letters.nth(1);
                let low = u32::from_str_radix(letters.as_str().get(..4)?, 16).ok()?;
                letters.nth(3);
                char::from_u32(0x10000 + ((high - 0xD800) << 10) + low.checked_sub(0xDC00)?)?
            }
            number => char::from_u32(number)?,
        },
        c => c,
    })
}

/// How many brackets are still open.
fn depth(text: &str) -> i32 {
    let (mut open, mut quote) = (0, None);
    for c in text.chars() {
        match (quote, c) {
            (Some(own), c) if own == c => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '[' | '{') => open += 1,
            (None, ']' | '}') => open -= 1,
            _ => {}
        }
    }
    open
}

/// One value, and what comes after it.
fn flow(text: &str, deep: usize) -> Option<(Node, &str)> {
    let text = text.trim_start();
    let first = text.chars().next()?;
    if deep > DEEPEST {
        return None;
    }
    if first == '[' || first == '{' {
        let (mut rest, mut list, mut map) = (text[1..].trim_start(), Vec::new(), Vec::new());
        let end = if first == '[' { ']' } else { '}' };
        loop {
            if let Some(rest) = rest.strip_prefix(end) {
                return Some((if first == '[' { Node::List(list) } else { Node::Map(map) }, rest));
            }
            let (node, after) = flow(rest, deep + 1)?;
            rest = after.trim_start();
            if first == '{' {
                let Node::Text(name) = node else { return None };
                let (value, after) = flow(rest.strip_prefix(':')?, deep + 1)?;
                map.push((name, value));
                rest = after.trim_start();
            } else {
                list.push(node);
            }
            rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
        }
    }
    if first == '"' || first == '\'' {
        let end = text[1..].find(first)? + 1;
        return Some((Node::Text(text[1..end].into()), &text[end + 1..]));
    }
    let end = text.find([',', ']', '}']).unwrap_or(text.len());
    let end = text[..end].find(": ").unwrap_or(end);
    (end > 0).then(|| (Node::Text(text[..end].trim_end().into()), &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_is_read() {
        let text = "Author: OpenJS Foundation\nCommands:\n- corepack\n- node\nDescription: \"Node.js\\xAE is a free, open-source\n  runtime \\\n  environment.\\n\n  Next\"\nInstallers:\n- Architecture: x64\n  InstallerSwitches:\n    Custom: DIR=\"<PATH>\" # not needed\n  ProductCode: '{FB''4}'\n- Architecture: arm64\n  NestedInstallerFiles:\n  - PortableCommandAlias: node\n    RelativeFilePath: node/node.exe\n  Scope: machine\nVersion: '1.10'\n";
        let node = read(text).unwrap();
        assert_eq!(node.words("Commands"), ["corepack", "node"]);
        assert_eq!(node.text("Description"), "Node.js\u{AE} is a free, open-source runtime environment.\n Next");
        let all = node.list("Installers");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].get("InstallerSwitches").text("Custom"), "DIR=\"<PATH>\"");
        assert_eq!(all[0].text("ProductCode"), "{FB'4}");
        assert_eq!(all[1].list("NestedInstallerFiles")[0].text("RelativeFilePath"), "node/node.exe");
        assert_eq!((all[1].text("Scope"), node.text("Version")), ("machine".into(), "1.10".into()));
        assert!(!node.has("Scope") && node.text("Scope").is_empty() && node.list("Scope").is_empty());
    }

    #[test]
    fn spoilt_texts_bring_nothing_down() {
        let whole = "# made by hand\n---\nAuthor: Jo\u{EB}l\nCommands:\n- corepack\n- node\nDescription: \"Node.js\\xAE is a\n  runtime \\\n  environment.\\n\n  Next\"\nInstallers:\n- Architecture: x64\n  InstallerSwitches:\n    Custom: DIR=\"<PATH>\" # not needed\n  ProductCode: '{FB''4}'\n- Nested:\n  - File: node/node.exe\nA: |-\n  one\n\n    two\nB: >\n  one\n  two\nC: [one, 'two, too', {a: b}]\nD: {}\nE: &first\n- 1\nF: *first\n";
        assert!(read(whole).is_some());
        for round in 0..20_000 {
            let text = String::from_utf8_lossy(&kit::spoil::spoilt(whole.as_bytes(), round)).into_owned();
            let start = std::time::Instant::now();
            let read = std::panic::catch_unwind(|| _ = read(&text));
            assert!(read.is_ok() && start.elapsed().as_secs() < 2, "round {round}: {text}");
        }
    }

    #[test]
    fn long_texts_are_put_together() {
        let node = read("# made by hand\n---\nA: |-\n  one\n\n    two\n  three\nB: >\n  one\n  two\n\n  three\nC: one\n  two: no\n\n  three\nD:\nE: 'a\n\n  b'\n").unwrap();
        assert_eq!(node.text("A"), "one\n\n  two\nthree");
        assert_eq!(node.text("B"), "one two\nthree");
        assert_eq!(node.text("C"), "one two: no\nthree");
        assert_eq!((node.text("D"), node.text("E")), (String::new(), "a\nb".into()));
    }

    #[test]
    fn lists_may_stand_further_right_or_in_one_line() {
        let node = read("A:\n  - x: 1\n    y: 2\n  -\n    x: 3\nB: [one, 'two, too', {a: b}]\nC: []\nD: {}\nE: &first\n- 1\n- 2\nF: *first\n").unwrap();
        assert_eq!(node.list("A")[1].text("x"), "3");
        assert_eq!(node.words("B"), ["one", "two, too"]);
        assert_eq!(node.list("B")[2].text("a"), "b");
        assert_eq!((node.list("C").len(), node.get("D")), (0, &Node::Map(Vec::new())));
        assert_eq!(node.words("F"), ["1", "2"]);
    }

    #[test]
    fn letters_may_be_written_as_numbers() {
        assert_eq!(read(r#"A: "\u706B\uD83D\uDE00\U0001F600\t\"""#).unwrap().text("A"), "\u{706B}\u{1F600}\u{1F600}\t\"");
        assert!(read(r#"A: "\u70"#).is_none());
        assert!(read(&"- ".repeat(500)).is_none());
        assert!(read("A: \"never ends").is_none());
    }
}
