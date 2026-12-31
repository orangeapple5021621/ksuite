//! As much of style sheets as shows on paper: letters, colours, sides and what is not to be seen.

/// One of `tag.class#id`.
#[derive(Debug, Default, PartialEq)]
struct Compound {
    tag: String,
    id: String,
    classes: Vec<String>,
}

#[derive(Debug)]
pub struct Rule {
    /// The innermost last, each with whether it has to stand right around the next.
    chain: Vec<(Compound, bool)>,
    weight: u32,
    pub sets: Vec<(String, String)>,
}

/// What a selector is held against.
#[derive(Clone, Debug, Default)]
pub struct Place {
    pub tag: String,
    pub id: String,
    pub classes: Vec<String>,
}

impl Compound {
    fn parse(text: &str) -> Option<Self> {
        let mut compound = Self::default();
        let (mut kind, mut word) = ('t', String::new());
        for letter in text.chars().chain(['.']) {
            match letter {
                '.' | '#' => {
                    let word = std::mem::take(&mut word);
                    match kind {
                        _ if word.is_empty() => {}
                        't' if word == "*" => {}
                        't' => compound.tag = word.to_lowercase(),
                        '#' => compound.id = word,
                        _ => compound.classes.push(word),
                    }
                    kind = letter;
                }
                // What depends on the mouse or on what else is told is left alone, but links that nobody touches are links.
                ':' if text.ends_with(":link") => return Self::parse(text.trim_end_matches(":link")),
                ':' | '[' | '+' | '~' | '(' => return None,
                _ => word.push(letter),
            }
        }
        Some(compound)
    }

    fn fits(&self, place: &Place) -> bool {
        (self.tag.is_empty() || self.tag == place.tag) && (self.id.is_empty() || self.id == place.id) && self.classes.iter().all(|class| place.classes.contains(class))
    }

    fn weight(&self) -> u32 {
        !self.id.is_empty() as u32 * 10_000 + self.classes.len() as u32 * 100 + !self.tag.is_empty() as u32
    }
}

impl Rule {
    fn new(selector: &str, sets: &[(String, String)]) -> Option<Self> {
        let mut chain: Vec<(Compound, bool)> = Vec::new();
        for word in selector.replace('>', " > ").split_whitespace() {
            if word == ">" {
                chain.last_mut()?.1 = true;
            } else {
                chain.push((Compound::parse(word)?, false));
            }
        }
        if chain.is_empty() {
            return None;
        }
        let weight = chain.iter().map(|(compound, _)| compound.weight()).sum();
        Some(Self { chain, weight, sets: sets.to_vec() })
    }

    /// `path` leads from the page down to what is looked at.
    fn fits(&self, path: &[Place]) -> bool {
        let (Some(((last, _), around)), Some((own, outer))) = (self.chain.split_last(), path.split_last()) else { return false };
        if !last.fits(own) {
            return false;
        }
        let mut left = outer;
        for (compound, is_near) in around.iter().rev() {
            let found = if *is_near { left.last().filter(|place| compound.fits(place)).map(|_| left.len() - 1) } else { left.iter().rposition(|place| compound.fits(place)) };
            let Some(at) = found else { return false };
            left = &left[..at];
        }
        true
    }
}

/// Everything that is said about what `path` leads to, the most important last.
pub fn told<'a>(rules: &'a [Rule], path: &[Place]) -> Vec<&'a (String, String)> {
    let mut fitting: Vec<&Rule> = rules.iter().filter(|rule| rule.fits(path)).collect();
    fitting.sort_by_key(|rule| rule.weight);
    fitting.into_iter().flat_map(|rule| &rule.sets).collect()
}

/// `a: b; c: d` in single pieces. What has to win stands behind the rest.
pub fn sets(text: &str) -> Vec<(String, String)> {
    let mut parts: Vec<String> = vec![String::new()];
    let (mut depth, mut quote) = (0i32, None);
    for letter in text.chars() {
        match (letter, quote) {
            (';', None) if depth <= 0 => {
                parts.push(String::new());
                continue;
            }
            ('(', None) => depth += 1,
            (')', None) => depth -= 1,
            ('"' | '\'', None) => quote = Some(letter),
            (_, Some(open)) if letter == open => quote = None,
            _ => {}
        }
        parts.last_mut().expect("there is one from the start").push(letter);
    }
    let mut wins = Vec::new();
    let mut usual = Vec::new();
    for part in &parts {
        let Some((name, value)) = part.split_once(':') else { continue };
        let value = value.trim();
        let has_to = value.to_lowercase().ends_with("!important");
        let value = if has_to { value[..value.len() - 10].trim_end() } else { value };
        if has_to { &mut wins } else { &mut usual }.push((name.trim().to_lowercase(), value.to_string()));
    }
    usual.extend(wins);
    usual
}

/// Adds the rules of a style sheet.
pub fn parse(text: &str, rules: &mut Vec<Rule>) {
    let mut clean = String::with_capacity(text.len());
    let mut left = text;
    while let Some((before, after)) = left.split_once("/*") {
        clean.push_str(before);
        left = after.split_once("*/").map_or("", |(_, after)| after);
    }
    clean.push_str(left);
    let clean = clean.replace("<!--", " ").replace("-->", " ");
    part(&clean, rules);
}

fn part(text: &str, rules: &mut Vec<Rule>) {
    let mut left = text.trim_start();
    while !left.is_empty() {
        if left.starts_with('@') && left.find(';').is_some_and(|end| left.find('{').is_none_or(|open| end < open)) {
            left = left.split_once(';').map_or("", |(_, after)| after).trim_start();
            continue;
        }
        let Some((head, rest)) = left.split_once('{') else { return };
        let mut depth = 1;
        let end = rest.char_indices().find(|(_, letter)| {
            depth += match letter {
                '{' => 1,
                '}' => -1,
                _ => 0,
            };
            depth == 0
        });
        let end = end.map_or(rest.len(), |(at, _)| at);
        let inside = &rest[..end];
        left = rest[end..].trim_start_matches('}').trim_start();
        let head = head.trim();
        match head.strip_prefix('@') {
            // What is for small screens or for printers is not for this one.
            Some(what) => {
                let what = what.to_lowercase();
                if ["media screen", "media all", "media only screen"].contains(&what.trim()) {
                    part(inside, rules);
                }
            }
            None => {
                let sets = sets(inside);
                rules.extend(head.split(',').filter_map(|selector| Rule::new(selector, &sets)));
            }
        }
    }
}

/// `None` is no colour at all, as in `transparent`.
pub fn colour(text: &str) -> Option<Option<u32>> {
    const NAMES: [(&str, u32); 50] = [
        ("black", 0), ("white", 0xFFFFFF), ("red", 0xFF0000), ("green", 0x008000), ("blue", 0x0000FF), ("yellow", 0xFFFF00), ("gray", 0x808080), ("grey", 0x808080), ("silver", 0xC0C0C0), ("maroon", 0x800000),
        ("navy", 0x000080), ("purple", 0x800080), ("fuchsia", 0xFF00FF), ("magenta", 0xFF00FF), ("lime", 0x00FF00), ("olive", 0x808000), ("teal", 0x008080), ("aqua", 0x00FFFF), ("cyan", 0x00FFFF), ("orange", 0xFFA500),
        ("brown", 0xA52A2A), ("pink", 0xFFC0CB), ("gold", 0xFFD700), ("darkblue", 0x00008B), ("darkgreen", 0x006400), ("darkred", 0x8B0000), ("darkgray", 0xA9A9A9), ("darkgrey", 0xA9A9A9), ("lightgray", 0xD3D3D3), ("lightgrey", 0xD3D3D3),
        ("lightblue", 0xADD8E6), ("lightyellow", 0xFFFFE0), ("lightgreen", 0x90EE90), ("steelblue", 0x4682B4), ("royalblue", 0x4169E1), ("dodgerblue", 0x1E90FF), ("whitesmoke", 0xF5F5F5), ("dimgray", 0x696969), ("dimgrey", 0x696969), ("tomato", 0xFF6347),
        ("crimson", 0xDC143C), ("indigo", 0x4B0082), ("violet", 0xEE82EE), ("beige", 0xF5F5DC), ("ivory", 0xFFFFF0), ("lavender", 0xE6E6FA), ("slategray", 0x708090), ("firebrick", 0xB22222), ("darkorange", 0xFF8C00), ("windowtext", 0),
    ];
    let text = text.trim().to_lowercase();
    if text == "transparent" || text == "none" {
        return Some(None);
    }
    if let Some((_, colour)) = NAMES.iter().find(|(name, _)| *name == text) {
        return Some(Some(*colour));
    }
    if let Some(inside) = text.strip_prefix("rgba(").or(text.strip_prefix("rgb(")) {
        let parts: Vec<f32> = inside.trim_end_matches(')').split([',', ' ', '/']).filter(|part| !part.is_empty()).map(|part| part.strip_suffix('%').map_or_else(|| part.parse(), |part| part.parse().map(|share: f32| share * 2.55))).collect::<Result<_, _>>().ok()?;
        let [r, g, b, clear @ ..] = parts.as_slice() else { return None };
        if clear.first().is_some_and(|clear| *clear < 0.05) {
            return Some(None);
        }
        return Some(Some([r, g, b].iter().fold(0, |all, part| all << 8 | part.round().clamp(0.0, 255.0) as u32)));
    }
    let digits = text.strip_prefix('#').unwrap_or(&text);
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        3 | 4 if text.starts_with('#') => {
            let short = u32::from_str_radix(&digits[..3], 16).ok()?;
            Some(Some((short >> 8 & 15) * 0x110000 + (short >> 4 & 15) * 0x1100 + (short & 15) * 0x11))
        }
        6 | 8 => u32::from_str_radix(&digits[..6], 16).ok().map(Some),
        _ => None,
    }
}

/// A length in twentieths of a point. `own` is how large the letters are, and `whole` what a share is taken of.
pub fn length(text: &str, own: f32, whole: f32) -> Option<f32> {
    let text = text.trim().to_lowercase();
    let end = text.find(|letter: char| !(letter.is_ascii_digit() || ".-+".contains(letter))).unwrap_or(text.len());
    let number: f32 = text[..end].parse().ok()?;
    let by = match text[end..].trim() {
        "px" | "" => 15.0,
        "pt" => 20.0,
        "pc" => 240.0,
        "in" => 1440.0,
        "cm" => 1440.0 / 2.54,
        "mm" => 144.0 / 2.54,
        "em" => own,
        "ex" => own / 2.0,
        "rem" => 240.0,
        "%" => whole / 100.0,
        _ => return None,
    };
    Some(number * by).filter(|long| long.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(tag: &str, id: &str, class: &str) -> Place {
        Place { tag: tag.into(), id: id.into(), classes: class.split_whitespace().map(String::from).collect() }
    }

    fn said(sheet: &str, path: &[Place]) -> String {
        let mut rules = Vec::new();
        parse(sheet, &mut rules);
        told(&rules, path).iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn rules_find_what_they_are_about() {
        let path = [place("body", "", ""), place("div", "main", "a b"), place("p", "", "x")];
        assert_eq!(said("p { color: red } .x {color:blue} #main p{c:1} div p {d:2}", &path), "color=red d=2 color=blue c=1");
        assert_eq!(said("div > p {a:1} body > p {b:1} .a.b p, h1 {c:1} .a.z p {d:1} * {e:1}", &path), "e=1 a=1 c=1");
        assert_eq!(said("p:hover {a:1} p[x] {b:1} p:link {c:1}", &path), "c=1");
    }

    #[test]
    fn what_is_for_other_screens_is_left_out() {
        let path = [place("p", "", "")];
        assert_eq!(said("@import url(x.css); /* p {a:1} */ @media print { p {b:1} } @media screen { p {c:1} } @font-face {d:1} p{e:1}", &path), "c=1 e=1");
        assert_eq!(said("<!-- p {a:1} --> p {b:url(data:x;y)!important;c:'a;b'} p {", &path), "a=1 c='a;b' b=url(data:x;y)");
    }

    #[test]
    fn colours_and_lengths_are_understood() {
        assert_eq!(["#fff", "#1a2B3c", "red", "rgb(1, 2,3)", "rgba(0,0,0,0)", "336699", "bogus", "transparent"].map(colour), [Some(Some(0xFFFFFF)), Some(Some(0x1A2B3C)), Some(Some(0xFF0000)), Some(Some(0x010203)), Some(None), Some(Some(0x336699)), None, Some(None)]);
        assert_eq!(["12px", "9pt", "2em", "50%", "3", "x", "1in"].map(|text| length(text, 200.0, 1000.0)), [Some(180.0), Some(180.0), Some(400.0), Some(500.0), Some(45.0), None, Some(1440.0)]);
    }
}
