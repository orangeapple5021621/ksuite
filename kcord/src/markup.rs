//! The signs people write into their messages: **bold**, `code`, links, names and emoji.

use crate::model::Id;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Look {
    pub bold: bool,
    pub slanted: bool,
    pub under: bool,
    pub struck: bool,
    pub code: bool,
    /// Covered until somebody clicks on it.
    pub covered: bool,
}

/// Where a click leads.
#[derive(Clone, PartialEq, Debug)]
pub enum Goal {
    Address(String),
    Person(Id),
    Channel(Id),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Bit {
    Text(String, Look, Option<Goal>),
    /// The letter of an emoji, or the number of a server's own and its name.
    Emoji(String, Id),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Size {
    Small,
    Usual,
    /// The three sizes of headings, the largest is 1.
    Heading(u8),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Block {
    Line { bits: Vec<Bit>, size: Size, quoted: bool, point: Option<String>, depth: u8 },
    Code(String),
}

/// Names for the numbers in a text.
pub trait Names {
    fn person(&self, id: Id) -> String;
    fn channel(&self, id: Id) -> String;
}

pub fn read(text: &str, names: &dyn Names) -> Vec<Block> {
    let (mut blocks, mut rest) = (Vec::new(), text);
    // Everything up to the end is a quote.
    let mut all_quoted = false;
    while !rest.is_empty() {
        if let Some((code, after)) = fenced(rest) {
            blocks.push(Block::Code(code));
            rest = after.strip_prefix('\n').unwrap_or(after);
            continue;
        }
        // A fence in the middle of a line ends the line.
        let end = rest.find('\n').unwrap_or(rest.len());
        let fence = rest[..end].find("```").filter(|at| *at > 0 && fenced(&rest[*at..]).is_some());
        let line = &rest[..fence.unwrap_or(end)];
        rest = if fence.is_some() { &rest[line.len()..] } else { rest.get(end + 1..).unwrap_or_default() };
        let mut line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(after) = line.strip_prefix(">>> ") {
            (all_quoted, line) = (true, after);
        }
        let quoted = all_quoted || line.starts_with("> ") || line == ">";
        if quoted && !all_quoted {
            line = line.get(2..).unwrap_or_default();
        }
        let heading = [("# ", 1), ("## ", 2), ("### ", 3)].into_iter().find_map(|(sign, size)| Some((line.strip_prefix(sign)?, Size::Heading(size))));
        let (line, size) = heading.or_else(|| Some((line.strip_prefix("-# ")?, Size::Small))).unwrap_or((line, Size::Usual));
        let (line, point, depth) = point(line);
        let mut bits = Vec::new();
        read_line(line, Look { bold: matches!(size, Size::Heading(_)), ..Default::default() }, names, &mut bits);
        blocks.push(Block::Line { bits, size, quoted, point, depth });
    }
    blocks
}

/// The text of a message in one line, for places with little room.
pub fn plain(text: &str, names: &dyn Names) -> String {
    let mut all = String::new();
    for block in read(text, names) {
        if !all.is_empty() {
            all.push(' ');
        }
        match block {
            Block::Code(code) => all += &code.replace('\n', " "),
            Block::Line { bits, .. } => bits.iter().for_each(|bit| match bit {
                Bit::Text(text, look, _) => all += if look.covered { "\u{2588}\u{2588}\u{2588}" } else { text },
                Bit::Emoji(name, Id::NONE) => all += name,
                Bit::Emoji(name, _) => all += &format!(":{name}:"),
            }),
        }
    }
    all
}

/// True for a message of nothing but a few emoji, which are shown large.
pub fn is_only_emoji(blocks: &[Block]) -> bool {
    let [Block::Line { bits, size: Size::Usual, quoted: false, point: None, .. }] = blocks else { return false };
    let is_space = |bit: &Bit| matches!(bit, Bit::Text(text, _, None) if text.trim().is_empty());
    let count = bits.iter().filter(|bit| matches!(bit, Bit::Emoji(..))).count();
    (1..=12).contains(&count) && bits.iter().all(|bit| matches!(bit, Bit::Emoji(..)) || is_space(bit))
}

fn fenced(text: &str) -> Option<(String, &str)> {
    let inside = text.strip_prefix("```")?;
    let end = inside.find("```").filter(|end| *end > 0)?;
    let code = &inside[..end];
    // The first line may only say which language it is.
    let code = match code.split_once('\n') {
        Some((language, code)) if !code.trim().is_empty() && language.chars().all(|c| c.is_ascii_alphanumeric() || "+-#_.".contains(c)) => code,
        _ => code,
    };
    Some((code.trim_matches('\n').replace('\t', "    ").replace('\r', ""), &inside[end + 3..]))
}

fn point(line: &str) -> (&str, Option<String>, u8) {
    let inner = line.trim_start_matches(' ');
    let depth = ((line.len() - inner.len()) / 2).min(4) as u8;
    if let Some(text) = inner.strip_prefix("- ").or_else(|| inner.strip_prefix("* ")) {
        return (text, Some("\u{2022}".into()), depth);
    }
    let digits = inner.bytes().take_while(u8::is_ascii_digit).count();
    match inner[digits..].strip_prefix(". ") {
        Some(text) if (1..=3).contains(&digits) => (text, Some(inner[..=digits].into()), depth),
        _ => (line, None, 0),
    }
}

fn push(bits: &mut Vec<Bit>, text: &str, look: Look, goal: Option<Goal>) {
    if text.is_empty() {
        return;
    }
    match bits.last_mut() {
        Some(Bit::Text(last, known, None)) if *known == look && goal.is_none() => last.push_str(text),
        _ => bits.push(Bit::Text(text.into(), look, goal)),
    }
}

/// The signs that open and close, the longer ones first.
const PAIRS: [(&str, fn(&mut Look)); 7] = [
    ("**", |look| look.bold = true),
    ("__", |look| look.under = true),
    ("~~", |look| look.struck = true),
    ("||", |look| look.covered = true),
    ("*", |look| look.slanted = true),
    ("_", |look| look.slanted = true),
    ("`", |look| look.code = true),
];

fn read_line(text: &str, look: Look, names: &dyn Names, bits: &mut Vec<Bit>) {
    let (mut at, mut done) = (0, 0);
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let mut next = at + c.len_utf8();
        let mut found: Vec<Bit> = Vec::new();
        match c {
            '\\' if rest[1..].starts_with(|c: char| c.is_ascii_punctuation()) => {
                push(&mut found, &rest[1..2], look, None);
                next = at + 2;
            }
            '*' | '_' | '~' | '|' | '`' => {
                if let Some((inside, long, look)) = pair(text, at, look) {
                    if look.code {
                        push(&mut found, inside.trim_matches('`'), look, None);
                    } else {
                        read_line(inside, look, names, &mut found);
                    }
                    next = at + long;
                }
            }
            '<' => {
                if let Some((bit, long)) = sign(rest, look, names) {
                    found.push(bit);
                    next = at + long;
                }
            }
            '[' => {
                if let Some((label, address, long)) = named_link(rest) {
                    let mut label_bits = Vec::new();
                    read_line(label, look, names, &mut label_bits);
                    found.extend(label_bits.into_iter().map(|bit| match bit {
                        Bit::Text(text, look, None) => Bit::Text(text, look, Some(Goal::Address(address.into()))),
                        other => other,
                    }));
                    next = at + long;
                }
            }
            'h' if rest.starts_with("https://") || rest.starts_with("http://") => {
                let address = address(rest);
                if address.len() > "https://".len() {
                    found.push(Bit::Text(address.into(), look, Some(Goal::Address(address.into()))));
                    next = at + address.len();
                }
            }
            '@' if rest.starts_with("@everyone") || rest.starts_with("@here") => {
                let long = if rest.starts_with("@here") { 5 } else { 9 };
                found.push(Bit::Text(rest[..long].into(), look, Some(Goal::Person(Id::NONE))));
                next = at + long;
            }
            _ => {
                if let Some(long) = emoji(rest) {
                    found.push(Bit::Emoji(rest[..long].into(), Id::NONE));
                    next = at + long;
                }
            }
        }
        if !found.is_empty() {
            push(bits, &text[done..at], look, None);
            for bit in found {
                match bit {
                    Bit::Text(text, look, None) => push(bits, &text, look, None),
                    bit => bits.push(bit),
                }
            }
            done = next;
        }
        at = next;
    }
    push(bits, &text[done..], look, None);
}

/// What stands between two equal signs, and how long all of it is.
fn pair(text: &str, at: usize, look: Look) -> Option<(&str, usize, Look)> {
    let rest = &text[at..];
    let (sign, change) = PAIRS.iter().find(|(sign, _)| rest.starts_with(sign))?;
    // `some_long_name` is a name.
    let before = text[..at].chars().next_back();
    if *sign == "_" && before.is_some_and(char::is_alphanumeric) {
        return None;
    }
    let sign = if *sign == "`" { &rest[..rest.bytes().take_while(|b| *b == b'`').count()] } else { sign };
    let inside = &rest[sign.len()..];
    let mut from = 0;
    let end = loop {
        let end = from + inside.get(from..)?.find(sign)?;
        let after = &inside[end + sign.len()..];
        // In `*a **b***` the longer sign is closed first.
        let is_longer = sign.len() == 1 && sign != "`" && after.starts_with(sign);
        let is_name = sign == "_" && after.starts_with(char::is_alphanumeric);
        if end > 0 && !is_longer && !is_name && !(sign.len() == 2 && after.starts_with(&sign[..1]) && sign != "||") {
            break end;
        }
        from = end + if is_longer { 2 } else { 1 };
        while !inside.is_char_boundary(from.min(inside.len())) {
            from += 1;
        }
    };
    if *sign != *"`" && inside.starts_with(' ') && sign.len() == 1 {
        return None;
    }
    let mut look = look;
    change(&mut look);
    Some((&inside[..end], sign.len() * 2 + end, look))
}

/// `<@5>`, `<#7>`, `<:name:9>`, `<t:1700000000>` or `<https://…>`.
fn sign(text: &str, look: Look, names: &dyn Names) -> Option<(Bit, usize)> {
    let end = text.find('>')?;
    let (inside, long) = (&text[1..end], end + 1);
    let number = |text: &str| text.parse().ok().map(Id);
    if let Some(who) = inside.strip_prefix("@&") {
        number(who)?;
        return Some((Bit::Text("@role".into(), look, Some(Goal::Person(Id::NONE))), long));
    }
    if let Some(who) = inside.strip_prefix('@') {
        let id = number(who.trim_start_matches('!'))?;
        return Some((Bit::Text(format!("@{}", names.person(id)), look, Some(Goal::Person(id))), long));
    }
    if let Some(channel) = inside.strip_prefix('#') {
        let id = number(channel)?;
        return Some((Bit::Text(format!("#{}", names.channel(id)), look, Some(Goal::Channel(id))), long));
    }
    if inside.starts_with("https://") || inside.starts_with("http://") {
        return (!inside.contains(' ')).then(|| (Bit::Text(inside.into(), look, Some(Goal::Address(inside.into()))), long));
    }
    if let Some(time) = inside.strip_prefix("t:") {
        let mut parts = time.split(':');
        let seconds: u64 = parts.next()?.parse().ok()?;
        return Some((Bit::Text(crate::time::told(seconds * 1000, parts.next().unwrap_or("f")), look, Some(Goal::Person(Id::NONE))), long));
    }
    let (name, id) = inside.strip_prefix("a:").or_else(|| inside.strip_prefix(':'))?.split_once(':')?;
    Some((Bit::Emoji(name.into(), number(id)?), long))
}

fn named_link(text: &str) -> Option<(&str, &str, usize)> {
    let close = text.find("](")?;
    let (label, rest) = (&text[1..close], &text[close + 2..]);
    let end = rest.find(')')?;
    let address = rest[..end].split(' ').next()?.trim_matches(['<', '>']);
    let is_good = !label.is_empty() && !label.contains('[') && (address.starts_with("https://") || address.starts_with("http://"));
    is_good.then_some((label, address, close + 3 + end))
}

/// An address up to where it ends, without the full stop of the sentence it stands in.
fn address(text: &str) -> &str {
    let end = text.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '|')).unwrap_or(text.len());
    let address = text[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', '~']);
    let is_open = address.matches(')').count() > address.matches('(').count();
    if is_open { address.trim_end_matches(')') } else { address }
}

fn is_drawn(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2300..=0x23FF | 0x2190..=0x21FF | 0x25A0..=0x25FF | 0x2900..=0x297F | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0x203C | 0x2049)
}

/// Letters that are drawn in colour without being told to.
fn is_colourful(c: char) -> bool {
    matches!(c as u32, 0x1F300..=0x1FAFF | 0x1F1E6..=0x1F1FF | 0x1F004 | 0x1F0CF | 0x1F18E | 0x1F191..=0x1F19A | 0x231A | 0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD | 0x25FE | 0x2614 | 0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA | 0x26AB | 0x26BD | 0x26BE | 0x26C4 | 0x26C5 | 0x26CE | 0x26D4 | 0x26EA | 0x26F2 | 0x26F3 | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A | 0x270B | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B | 0x2B1C | 0x2B50 | 0x2B55)
}

/// How long the emoji is with which `text` starts, if it does. Several signs may make one drawing.
fn emoji(text: &str) -> Option<usize> {
    const COLOURED: char = '\u{FE0F}';
    const KEYCAP: char = '\u{20E3}';
    const JOINED: char = '\u{200D}';
    let mut signs = text.char_indices().peekable();
    let (_, first) = signs.next()?;
    let is_flag = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let end = |signs: &mut std::iter::Peekable<std::str::CharIndices>| signs.peek().map_or(text.len(), |(at, _)| *at);
    if first.is_ascii_digit() || first == '#' || first == '*' {
        signs.next_if(|(_, c)| *c == COLOURED);
        signs.next_if(|(_, c)| *c == KEYCAP)?;
        return Some(end(&mut signs));
    }
    if is_flag(first) {
        signs.next_if(|(_, c)| is_flag(*c))?;
        return Some(end(&mut signs));
    }
    if !is_drawn(first) && !matches!(first, '\u{A9}' | '\u{AE}' | '\u{2122}' | '\u{2139}') {
        return None;
    }
    let mut colourful = is_colourful(first);
    loop {
        colourful |= signs.next_if(|(_, c)| *c == COLOURED).is_some();
        colourful |= signs.next_if(|(_, c)| ('\u{1F3FB}'..='\u{1F3FF}').contains(c)).is_some();
        while signs.next_if(|(_, c)| ('\u{E0020}'..='\u{E007F}').contains(c)).is_some() {}
        if signs.next_if(|(_, c)| *c == JOINED).is_none() || signs.next().is_none() {
            break;
        }
    }
    colourful.then(|| end(&mut signs))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Some;

    impl Names for Some {
        fn person(&self, id: Id) -> String {
            format!("p{id}")
        }
        fn channel(&self, id: Id) -> String {
            format!("c{id}")
        }
    }

    /// Every part with letters for its look.
    fn said(text: &str) -> String {
        let mut all = String::new();
        for block in read(text, &Some) {
            match block {
                Block::Code(code) => all += &format!("[{code}]"),
                Block::Line { bits, size, quoted, point, depth } => {
                    all += if quoted { "|" } else { "" };
                    all += &match size {
                        Size::Heading(size) => format!("H{size} "),
                        Size::Small => "small ".into(),
                        Size::Usual => String::new(),
                    };
                    all += &point.map(|point| format!("{}{point} ", " ".repeat(depth as usize))).unwrap_or_default();
                    for bit in bits {
                        all += &match bit {
                            Bit::Emoji(name, id) => format!("{{{name},{id}}}"),
                            Bit::Text(text, look, goal) => {
                                let signs = [(look.bold, 'b'), (look.slanted, 'i'), (look.under, 'u'), (look.struck, 's'), (look.code, 'c'), (look.covered, 'x')];
                                let signs: String = signs.iter().filter(|(on, _)| *on).map(|(_, sign)| *sign).chain(goal.is_some().then_some('>')).collect();
                                if signs.is_empty() { text } else { format!("({signs}:{text})") }
                            }
                        };
                    }
                    all += "/";
                }
            }
        }
        all
    }

    #[test]
    fn looks_are_found() {
        assert_eq!(said("a **b** *c* __d__ ~~e~~ `f*g*` ||h||"), "a (b:b) (i:c) (u:d) (s:e) (c:f*g*) (x:h)/");
        assert_eq!(said("***both*** and **bold *slanted* end**"), "(bi:both) and (b:bold )(bi:slanted)(b: end)/");
        assert_eq!(said("some_long_name 2 * 3 * 4 \\*no\\* **open"), "some_long_name 2 * 3 * 4 *no* **open/");
        assert_eq!(said("_yes_ no_"), "(i:yes) no_/");
        assert_eq!(said("``a`b``"), "(c:a`b)/");
        assert_eq!(said("*\u{e4}\u{f6}* \u{fc}**"), "(i:\u{e4}\u{f6}) \u{fc}**/");
    }

    #[test]
    fn lines_have_their_kinds() {
        assert_eq!(said("# Big\n## Less\n-# tiny\n- one\n  - two\n12. three\n> said\nnot"), "H1 (b:Big)/H2 (b:Less)/small tiny/\u{2022} one/ \u{2022} two/12. three/|said/not/");
        assert_eq!(said(">>> a\nb"), "|a/|b/");
        assert_eq!(said("x ```rs\nfn a() {}\n``` y"), "x /[fn a() {}] y/");
        assert_eq!(said("```\nopen"), "```/open/");
        assert_eq!(said("```one```"), "[one]");
        assert_eq!(said("a\n\nb"), "a//b/");
    }

    #[test]
    fn signs_get_names() {
        assert_eq!(said("hi <@5> in <#7>, <@!6> <@&1> @everyone"), "hi (>:@p5) in (>:#c7), (>:@p6) (>:@role) (>:@everyone)/");
        assert_eq!(said("<:cat:9><a:dog:8> \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}! \u{2764}\u{FE0F} \u{1F44D}\u{1F3FD} 1\u{FE0F}\u{20E3} 1 \u{1F1E9}\u{1F1EA}"), "{cat,9}{dog,8} {\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467},0}! {\u{2764}\u{FE0F},0} {\u{1F44D}\u{1F3FD},0} {1\u{FE0F}\u{20E3},0} 1 {\u{1F1E9}\u{1F1EA},0}/");
        assert_eq!(said("a < b > c <> <@x>"), "a < b > c <> <@x>/");
    }

    #[test]
    fn addresses_end_where_they_should() {
        assert_eq!(said("see https://a.b/c_d_e?f=1. (https://x.y/z) <https://q.r>"), "see (>:https://a.b/c_d_e?f=1). ((>:https://x.y/z)) (>:https://q.r)/");
        assert_eq!(said("[**here**](https://a.b) [no](javascript:x)"), "(b>:here) [no](javascript:x)/");
        assert_eq!(said("https://en.wiki/A_(b)"), "(>:https://en.wiki/A_(b))/");
    }

    #[test]
    fn a_few_emoji_alone_are_large() {
        assert!(is_only_emoji(&read("\u{1F600} \u{1F600}", &Some)) && is_only_emoji(&read("<:cat:9>", &Some)));
        assert!(!is_only_emoji(&read("\u{1F600} ok", &Some)) && !is_only_emoji(&read("ok", &Some)));
        assert_eq!(plain("**a** ||b||\n<:cat:9>", &Some), "a \u{2588}\u{2588}\u{2588} :cat:");
    }

    /// Whatever people write, reading it must end and never break.
    #[test]
    fn anything_can_be_read() {
        let parts = ["*", "**", "_", "__", "`", "```", "||", "~~", "<", ">", "@", "#", "[", "](", ")", "\n", " ", "a", "\u{e4}", "\u{1F600}", "\u{200D}", "\u{FE0F}", "\\", "1", "-", "<@1>", "https://a"];
        let mut seed = 7u32;
        for _ in 0..20_000 {
            let mut text = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                text += parts[(seed >> 16) as usize % parts.len()];
            }
            read(&text, &Some);
        }
    }

    /// Anybody can send this. The window has a stack of one megabyte.
    #[test]
    fn nobody_can_break_it_on_purpose() {
        let reading = std::thread::Builder::new().stack_size(1 << 20).spawn(|| {
            for (open, close) in [("*_", "_*"), ("**__", "__**"), ("||~~", "~~||"), ("[", "](https://a.b)"), ("*[_", "_](https://a.b)*"), ("*", ""), ("<", ""), ("`", ""), ("> ", ""), ("**_~~||", "||~~_**")] {
                for deep in [10, 500, 2000] {
                    plain(&format!("{}x{}", open.repeat(deep), close.repeat(deep)), &Some);
                }
            }
            for time in ["0", "1", "253402300800", "9999999999999", "18446744073709551615", "99999999999999999999999"] {
                for way in ["", ":t", ":T", ":d", ":D", ":f", ":F", ":R", ":?"] {
                    plain(&format!("<t:{time}{way}>"), &Some);
                }
            }
        });
        let start = std::time::Instant::now();
        reading.unwrap().join().unwrap();
        assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
    }
}
