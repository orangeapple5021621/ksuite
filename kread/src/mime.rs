//! How mails, contacts and calendars pack text and files into plain letters.

use crate::charset;

const WESTERN: u32 = 1252;

pub fn from_base64(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut count) = (0u32, 0);
    for byte in text {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        held = held << 6 | six as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((held >> count) as u8);
        }
    }
    out
}

/// `=C3=BC` for letters that mails could not carry. At the end of a line, `=` says that it goes on.
pub fn from_quoted(text: &[u8], has_scores: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let hex = text.get(at + 1..at + 3).and_then(|two| std::str::from_utf8(two).ok()).and_then(|two| u8::from_str_radix(two, 16).ok());
        match (text[at], hex) {
            (b'=', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (b'=', None) => {
                let mut end = at + 1;
                while text.get(end).is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\r')) {
                    end += 1;
                }
                let is_break = text.get(end).is_none_or(|byte| *byte == b'\n');
                if !is_break {
                    out.push(b'=');
                }
                at = if is_break { end + 1 } else { at + 1 };
            }
            (b'_', _) if has_scores => {
                out.push(b' ');
                at += 1;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    out
}

/// A line of a head, in which other alphabets are written as `=?UTF-8?B?...?=`.
pub fn words(text: &[u8]) -> String {
    let plain = charset::decode(text, None, WESTERN);
    let mut out = String::new();
    let mut left = plain.as_str();
    let mut was_word = false;
    while let Some(at) = left.find("=?") {
        let before = &left[..at];
        // What only keeps two of them apart is not part of the text.
        if !was_word || !before.trim().is_empty() {
            out.push_str(before);
        }
        let parts: Vec<&str> = left[at + 2..].splitn(4, '?').collect();
        let [name, how, body, rest] = parts[..] else {
            out.push_str(&left[at..]);
            return out;
        };
        let Some(rest) = rest.strip_prefix('=') else {
            out.push_str("=?");
            left = &left[at + 2..];
            was_word = false;
            continue;
        };
        let bytes = if how.eq_ignore_ascii_case("b") { from_base64(body.as_bytes()) } else { from_quoted(body.as_bytes(), true) };
        out.push_str(&charset::decode(&bytes, Some(name.split('*').next().unwrap_or(name)), WESTERN));
        (left, was_word) = (rest, true);
    }
    out.push_str(left);
    out
}

/// One part of a mail, or all of it.
#[derive(Debug, Default)]
pub struct Entity {
    head: Vec<(String, Vec<u8>)>,
    /// In small letters, such as `text/html`.
    pub kind: String,
    told: Vec<(String, String)>,
    pub bytes: Vec<u8>,
    pub parts: Vec<Entity>,
}

/// `text/html; charset="utf-8"; name*=UTF-8''a%20b.txt` as what it is and what is told about it.
fn told(text: &str) -> (String, Vec<(String, String)>) {
    let mut pieces: Vec<String> = vec![String::new()];
    let mut is_quoted = false;
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '"' => is_quoted = !is_quoted,
            '\\' if is_quoted => pieces.last_mut().expect("there is one from the start").extend(letters.next()),
            ';' if !is_quoted => pieces.push(String::new()),
            _ => pieces.last_mut().expect("there is one from the start").push(letter),
        }
    }
    let kind = pieces[0].trim().to_lowercase();
    let mut told: Vec<(String, String)> = Vec::new();
    for piece in &pieces[1..] {
        let Some((name, value)) = piece.split_once('=') else { continue };
        let (name, value) = (name.trim().to_lowercase(), value.trim());
        // Long ones are cut into `name*0`, `name*1`, and other alphabets are written with `%`.
        let (short, how) = name.split_once('*').unwrap_or((&name, ""));
        let value = if name.ends_with('*') {
            let mut parts = value.splitn(3, '\'');
            let (alphabet, rest) = match (parts.next(), parts.next(), parts.next()) {
                (Some(alphabet), Some(_), Some(rest)) => (Some(alphabet), rest),
                _ => (None, value),
            };
            charset::decode(&from_quoted(rest.replace('%', "=").as_bytes(), false), alphabet.or(Some("utf-8")), WESTERN)
        } else {
            words(value.as_bytes())
        };
        match told.iter_mut().find(|(known, _)| known == short) {
            Some((_, before)) if how.starts_with(|letter: char| letter.is_ascii_digit()) => before.push_str(&value),
            Some((_, before)) if !how.is_empty() => *before = value,
            Some(_) => {}
            None => told.push((short.into(), value)),
        }
    }
    (kind, told)
}

/// The lines of a head, with those that go on put together, and where the rest begins.
fn head(bytes: &[u8]) -> (Vec<(String, Vec<u8>)>, usize) {
    let mut lines: Vec<(String, Vec<u8>)> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let end = bytes[at..].iter().position(|byte| *byte == b'\n').map_or(bytes.len(), |end| at + end + 1);
        let line = bytes[at..end].trim_ascii_end();
        at = end;
        if line.is_empty() {
            break;
        }
        if line.starts_with(b" ") || line.starts_with(b"\t") {
            if let Some((_, before)) = lines.last_mut() {
                before.push(b' ');
                before.extend_from_slice(line.trim_ascii());
            }
        } else if let Some(colon) = line.iter().position(|byte| *byte == b':') {
            lines.push((String::from_utf8_lossy(&line[..colon]).trim().to_lowercase(), line[colon + 1..].trim_ascii().to_vec()));
        }
    }
    (lines, at)
}

impl Entity {
    pub fn read(bytes: &[u8]) -> Self {
        Self::within(bytes, 0)
    }

    fn within(bytes: &[u8], depth: usize) -> Self {
        const DEEPEST: usize = 20;
        let (head, start) = head(bytes);
        let mut entity = Self { head, ..Self::default() };
        let (kind, about) = told(&entity.raw("content-type").map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default());
        (entity.kind, entity.told) = (if kind.contains('/') { kind } else { "text/plain".into() }, about);
        let body = &bytes[start..];
        if let Some(border) = entity.told("boundary").filter(|_| entity.kind.starts_with("multipart/") && depth < DEEPEST) {
            entity.parts = split(body, border).into_iter().map(|part| Self::within(part, depth + 1)).collect();
            return entity;
        }
        let how = entity.head("content-transfer-encoding").unwrap_or_default().to_lowercase();
        entity.bytes = match how.trim() {
            "base64" => from_base64(body),
            "quoted-printable" => from_quoted(body, false),
            _ => body.to_vec(),
        };
        entity
    }

    fn raw(&self, name: &str) -> Option<&[u8]> {
        self.head.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_slice())
    }

    pub fn head(&self, name: &str) -> Option<String> {
        self.raw(name).map(words)
    }

    pub fn told(&self, name: &str) -> Option<&str> {
        self.told.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str())
    }

    pub fn text(&self) -> String {
        if self.kind == "text/html" { charset::decode_page(&self.bytes, self.told("charset"), WESTERN) } else { charset::decode(&self.bytes, self.told("charset"), WESTERN) }
    }

    /// What the file is called that this part is.
    pub fn name(&self) -> Option<String> {
        let place = self.raw("content-disposition").map(|raw| told(&String::from_utf8_lossy(raw)).1).unwrap_or_default();
        place.into_iter().find(|(name, _)| name == "filename").map(|(_, name)| name).or(self.told("name").map(String::from)).filter(|name| !name.trim().is_empty())
    }

    pub fn is_attached(&self) -> bool {
        self.head("content-disposition").is_some_and(|how| how.to_lowercase().starts_with("attachment"))
    }
}

/// What lies between the lines that keep the parts of a mail apart.
fn split<'a>(body: &'a [u8], border: &str) -> Vec<&'a [u8]> {
    let mark = format!("--{border}");
    let mut parts = Vec::new();
    let (mut at, mut begun) = (0, None);
    while at < body.len() {
        let end = body[at..].iter().position(|byte| *byte == b'\n').map_or(body.len(), |end| at + end + 1);
        let line = body[at..end].trim_ascii_end();
        if let Some(rest) = line.strip_prefix(mark.as_bytes()).filter(|rest| rest.is_empty() || *rest == b"--") {
            if let Some(start) = begun.take() {
                parts.push(without_break(&body[start..at]));
            }
            if !rest.is_empty() {
                return parts;
            }
            begun = Some(end);
        }
        at = end;
    }
    parts.extend(begun.map(|start| &body[start..]));
    parts
}

/// The line break in front of a border belongs to that.
fn without_break(part: &[u8]) -> &[u8] {
    let part = part.strip_suffix(b"\n").unwrap_or(part);
    part.strip_suffix(b"\r").unwrap_or(part)
}

/// The lines of contacts and calendars: `NAME;TYPE=a,b:value`, with those that go on put together.
#[derive(Debug, Default, PartialEq)]
pub struct Entry {
    pub name: String,
    pub told: Vec<(String, String)>,
    pub value: String,
}

impl Entry {
    pub fn told(&self, name: &str) -> impl Iterator<Item = &str> {
        let name = name.to_string();
        self.told.iter().filter(move |(known, _)| *known == name).flat_map(|(_, value)| value.split(','))
    }

    /// The value as people wrote it.
    pub fn text(&self) -> String {
        plain(&self.value)
    }

    /// The fields of a value that `;` keeps apart.
    pub fn fields(&self) -> Vec<String> {
        let mut fields = vec![String::new()];
        let mut letters = self.value.chars();
        while let Some(letter) = letters.next() {
            match letter {
                '\\' => fields.last_mut().expect("there is one from the start").extend(['\\'].into_iter().chain(letters.next())),
                ';' => fields.push(String::new()),
                _ => fields.last_mut().expect("there is one from the start").push(letter),
            }
        }
        fields.iter().map(|field| plain(field)).collect()
    }
}

fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => match letters.next() {
                Some('n' | 'N') => out.push('\n'),
                other => out.extend(other),
            },
            _ => out.push(letter),
        }
    }
    out
}

pub fn entries(bytes: &[u8]) -> Vec<Entry> {
    let text = charset::decode(bytes, None, WESTERN);
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let goes_on = lines.last().is_some_and(|before| before.ends_with('=') && before.to_uppercase().contains("QUOTED-PRINTABLE"));
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(before)) => before.push_str(rest),
            (_, Some(before)) if goes_on => {
                before.pop();
                before.push_str(line);
            }
            _ => lines.push(line.into()),
        }
    }
    lines.iter().filter_map(|line| entry(line)).collect()
}

fn entry(line: &str) -> Option<Entry> {
    let mut is_quoted = false;
    let colon = line.char_indices().find(|(_, letter)| {
        is_quoted ^= *letter == '"';
        *letter == ':' && !is_quoted
    })?;
    let (head, value) = (&line[..colon.0], &line[colon.0 + 1..]);
    let mut parts = head.split(';');
    // Apple puts what belongs together into groups: `item1.EMAIL`.
    let name = parts.next()?.rsplit('.').next()?.trim().to_uppercase();
    let told: Vec<(String, String)> = parts.map(|part| part.split_once('=').map_or_else(|| ("TYPE".into(), part.to_uppercase()), |(name, value)| (name.to_uppercase(), value.trim_matches('"').to_string()))).collect();
    let mut entry = Entry { name, told, value: value.into() };
    let is_quoted = entry.told("ENCODING").chain(entry.told("TYPE")).any(|how| how.eq_ignore_ascii_case("QUOTED-PRINTABLE"));
    if is_quoted {
        let alphabet = entry.told("CHARSET").next().map(String::from);
        entry.value = charset::decode(&from_quoted(value.as_bytes(), false), alphabet.as_deref(), WESTERN).replace("\r\n", "\n");
    }
    Some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_come_back_from_what_mails_can_carry() {
        assert_eq!(from_base64(b"R3LD\r\nvMOfZQ=="), "Grüße".as_bytes());
        assert_eq!(from_quoted(b"a=C3=BCb=\r\nc = d=", false), "aübc = d".as_bytes());
        assert_eq!(words(b"=?UTF-8?Q?Gr=C3=BC=C3=9Fe_an?= =?iso-8859-1?B?ZGll?= Welt"), "Grüße andie Welt");
        assert_eq!(words(b"a =? b"), "a =? b");
        assert_eq!(words(b"=?x?q?a"), "=?x?q?a");
    }

    #[test]
    fn mails_have_parts() {
        let mail = Entity::read(b"Subject: =?utf-8?q?H=C3=B6r?=\r\n zu\r\nContent-Type: multipart/mixed;\r\n boundary=\"a b\"\r\n\r\nold\r\n--a b\r\nContent-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n=FCb\r\n--a b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename*0*=UTF-8''a%20b; filename*1=\"c.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nAAEC\r\n--a b--\r\nend");
        assert_eq!(mail.head("subject").as_deref(), Some("Hör zu"));
        assert_eq!((mail.kind.as_str(), mail.parts.len()), ("multipart/mixed", 2));
        assert_eq!(mail.parts[0].text(), "üb");
        assert_eq!((mail.parts[1].name().as_deref(), mail.parts[1].is_attached(), &mail.parts[1].bytes[..]), (Some("a bc.pdf"), true, &[0u8, 1, 2][..]));
        assert_eq!(Entity::read(b"\n\nonly text").text(), "\nonly text");
    }

    #[test]
    fn contacts_and_calendars_have_entries() {
        let entries = entries("item1.TEL;TYPE=home,voice;PREF:12:3\r\nNOTE:a\\nb\\, c\r\n d\r\nN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:M=C3=BCl=\r\nler;An\\;a\r\nX;Y=\"a:b\":c\r\nnonsense".as_bytes());
        assert_eq!((entries[0].name.as_str(), entries[0].value.as_str(), entries[0].told("TYPE").collect::<Vec<_>>()), ("TEL", "12:3", vec!["home", "voice", "PREF"]));
        assert_eq!(entries[1].text(), "a\nb, cd");
        assert_eq!(entries[2].fields(), ["Müller", "An;a"]);
        assert_eq!((entries[3].told("Y").next(), entries[3].value.as_str(), entries.len()), (Some("a:b"), "c", 4));
    }
}
