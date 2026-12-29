//! Reads JSON the way people write it: with remarks and with commas at the end.

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Nothing,
    Yes(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

impl Json {
    pub fn read(text: &str) -> Option<Self> {
        Reader(text.trim_start_matches('\u{FEFF}').as_bytes()).value(0)
    }

    pub fn get(&self, name: &str) -> Option<&Json> {
        match self {
            Self::Map(pairs) => pairs.iter().find(|(key, _)| key == name).map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name) {
            Some(Self::Text(text)) => Some(text),
            _ => None,
        }
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        match self.get(name) {
            Some(Self::Number(number)) => Some(*number),
            _ => None,
        }
    }

    pub fn yes(&self, name: &str) -> bool {
        self.get(name) == Some(&Self::Yes(true))
    }

    pub fn list(&self, name: &str) -> &[Json] {
        match self.get(name) {
            Some(Self::List(list)) => list,
            _ => &[],
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    const DEEPEST: usize = 64;

    fn next(&mut self) -> Option<u8> {
        loop {
            self.0 = self.0.trim_ascii_start();
            match self.0 {
                [b'/', b'/', ..] => self.0 = self.0.iter().position(|b| *b == b'\n').map_or(&[], |end| &self.0[end..]),
                [b'/', b'*', ..] => self.0 = self.0.windows(2).position(|two| two == b"*/").map_or(&[], |end| &self.0[end + 2..]),
                rest => return rest.first().copied(),
            }
        }
    }

    fn take(&mut self, wanted: u8) -> bool {
        let is_it = self.next() == Some(wanted);
        if is_it {
            self.0 = &self.0[1..];
        }
        is_it
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > Self::DEEPEST {
            return None;
        }
        match self.next()? {
            b'{' => {
                self.take(b'{');
                let mut pairs = Vec::new();
                while !self.take(b'}') {
                    let Json::Text(name) = self.string()? else { return None };
                    if !self.take(b':') {
                        return None;
                    }
                    pairs.push((name, self.value(depth + 1)?));
                    if !self.take(b',') && self.next() != Some(b'}') {
                        return None;
                    }
                }
                Some(Json::Map(pairs))
            }
            b'[' => {
                self.take(b'[');
                let mut list = Vec::new();
                while !self.take(b']') {
                    list.push(self.value(depth + 1)?);
                    if !self.take(b',') && self.next() != Some(b']') {
                        return None;
                    }
                }
                Some(Json::List(list))
            }
            b'"' => self.string(),
            _ => {
                let end = self.0.iter().position(|b| !(b.is_ascii_alphanumeric() || b"+-.".contains(b))).unwrap_or(self.0.len());
                let (word, rest) = self.0.split_at(end);
                self.0 = rest;
                Some(match word {
                    b"true" => Json::Yes(true),
                    b"false" => Json::Yes(false),
                    b"null" => Json::Nothing,
                    _ => Json::Number(std::str::from_utf8(word).ok()?.parse().ok()?),
                })
            }
        }
    }

    fn string(&mut self) -> Option<Json> {
        if !self.take(b'"') {
            return None;
        }
        let mut out = Vec::new();
        loop {
            let (first, rest) = self.0.split_first()?;
            self.0 = rest;
            match first {
                b'"' => return Some(Json::Text(String::from_utf8_lossy(&out).into_owned())),
                b'\\' => {
                    let (kind, rest) = self.0.split_first()?;
                    self.0 = rest;
                    let c = match kind {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{C}',
                        b'u' => self.letter()?,
                        other => *other as char,
                    };
                    out.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                other => out.push(*other),
            }
        }
    }

    fn unit(&mut self) -> Option<u16> {
        let unit = u16::from_str_radix(std::str::from_utf8(self.0.get(..4)?).ok()?, 16).ok()?;
        self.0 = &self.0[4..];
        Some(unit)
    }

    /// Letters beyond the first 65536 come in two halves.
    fn letter(&mut self) -> Option<char> {
        let first = self.unit()?;
        let mut units = vec![first];
        if (0xD800..0xDC00).contains(&first) && self.0.starts_with(b"\\u") {
            self.0 = &self.0[2..];
            units.push(self.unit()?);
        }
        Some(char::decode_utf16(units).next()?.unwrap_or('\u{FFFD}'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_write() {
        let json = Json::read("\u{FEFF}// top\n{ \"a\": [1, -2.5e1, true, null,], /* x */ \"b\": {\"c\": \"q\\\"\\u00e9\\uD83D\\uDE42\\\\\"}, }").unwrap();
        assert_eq!(json.list("a"), [Json::Number(1.0), Json::Number(-25.0), Json::Yes(true), Json::Nothing]);
        assert_eq!(json.get("b").unwrap().text("c"), Some("q\"é🙂\\"));
        for broken in ["{", "{\"a\" 1}", "[1 2]", "\"open", "", "/* x", &"[".repeat(5000)] {
            assert_eq!(Json::read(broken), None, "{}", &broken[..broken.len().min(9)]);
        }
    }
}
