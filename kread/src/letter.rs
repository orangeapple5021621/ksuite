//! Mails, as every program for them saves them, and as Outlook does.

use crate::book::{self, field, head, plain, quiet, rule, Attached, Shown};
use crate::mime::Entity;
use crate::{charset, when};
use kwrite::model::{Block, Document};
use kwrite::store::Store;
use std::collections::HashMap;

enum Body {
    Page(String),
    Plain(String),
    /// Outlook writes some only as rich text.
    Rich(Vec<u8>),
    None,
}

pub struct Letter {
    pub subject: String,
    from: String,
    to: String,
    copy: String,
    sent: Option<i64>,
    body: Body,
    /// Pictures that came along, by the names the body has for them.
    inside: HashMap<String, Vec<u8>>,
}

impl Letter {
    pub fn show(&self, fetched: &HashMap<String, Vec<u8>>) -> Shown {
        let mut blocks = vec![Block::Line(head(&self.subject))];
        let sent = self.sent.map(|sent| when::words(when::here(sent))).unwrap_or_default();
        let fields = [("From", &self.from), ("To", &self.to), ("Copy", &self.copy), ("Sent", &sent)];
        blocks.extend(fields.into_iter().filter_map(|(name, value)| field(name, value, None)));
        blocks.push(rule());
        let get = |address: &str| {
            let own = address.strip_prefix("cid:").and_then(|name| self.inside.get(name));
            own.or_else(|| self.inside.get(address)).or_else(|| fetched.get(address)).cloned()
        };
        let mut missing = Vec::new();
        match &self.body {
            Body::Page(text) => {
                let (page, others) = book::from_page(text, &get);
                blocks.extend(page);
                missing = others.into_iter().filter(|address| address.starts_with("http://") || address.starts_with("https://")).collect();
            }
            Body::Plain(text) => blocks.extend(plain(text)),
            Body::Rich(rich) => blocks.extend(kwrite::rtf::read(rich).blocks),
            Body::None => blocks.push(quiet("Nothing is written in this mail.")),
        }
        Shown { document: Document { blocks, sheet: kwrite::file::usual_sheet(), lost: Vec::new() }, missing }
    }
}

/// Everything in a mail that has no parts itself, with whether it is one of several ways to say the same.
fn leaves<'a>(part: &'a Entity, is_choice: bool, found: &mut Vec<(&'a Entity, bool)>) {
    if part.parts.is_empty() {
        found.push((part, is_choice));
    }
    let is_choice = part.kind == "multipart/alternative" || is_choice && part.kind != "multipart/mixed";
    part.parts.iter().for_each(|inner| leaves(inner, is_choice, found));
}

fn name_of(part: &Entity, at: usize) -> String {
    let mut name = part.name().map(|name| name.rsplit(['/', '\\']).next().unwrap_or_default().trim().to_string()).unwrap_or_default();
    if name.is_empty() {
        let kind = match part.kind.as_str() {
            "message/rfc822" => {
                let subject = Entity::read(&part.bytes).head("subject").unwrap_or_default();
                return format!("{}.eml", if subject.trim().is_empty() { "Mail".into() } else { subject });
            }
            "text/calendar" => "ics",
            "text/html" => "html",
            "text/plain" => "txt",
            "image/jpeg" => "jpg",
            kind => kind.split_once('/').map_or("", |(_, kind)| kind).split(['+', '.']).next().unwrap_or_default(),
        };
        name = format!("Part {}.{kind}", at + 1);
    }
    name
}

pub fn from_mail(bytes: &[u8]) -> Option<(Letter, Vec<Attached>)> {
    let mail = Entity::read(bytes);
    let told = |name: &str| mail.head(name).unwrap_or_default();
    if ["from", "to", "subject", "date", "received", "mime-version"].iter().all(|name| told(name).is_empty()) {
        return None;
    }
    let mut parts = Vec::new();
    leaves(&mail, false, &mut parts);
    let is_text = |part: &Entity, kind: &str| part.kind == kind && !part.is_attached();
    let page = parts.iter().position(|(part, _)| is_text(part, "text/html"));
    let body = match (page, parts.iter().position(|(part, _)| is_text(part, "text/plain"))) {
        (Some(at), _) => Some((at, Body::Page(parts[at].0.text()))),
        (None, Some(at)) => {
            // Some programs cut a text where files lay in between.
            let texts = parts.iter().filter(|(part, _)| is_text(part, "text/plain") && part.name().is_none()).map(|(part, _)| part.text());
            let text = texts.collect::<Vec<_>>().join("\n");
            Some((at, Body::Plain(if text.is_empty() { parts[at].0.text() } else { text })))
        }
        _ => None,
    };
    let own = body.as_ref().map(|(at, _)| *at);
    let written = if let Some((_, Body::Page(text))) = &body { text.clone() } else { String::new() };
    let (mut inside, mut attached) = (HashMap::new(), Vec::new());
    for (at, (part, is_choice)) in parts.iter().enumerate() {
        if Some(at) == own || part.bytes.is_empty() {
            continue;
        }
        let names = [part.head("content-id").map(|name| name.trim_matches(['<', '>', ' ']).to_string()), part.head("content-location")];
        let mut is_shown = false;
        for name in names.into_iter().flatten().filter(|name| !name.is_empty()) {
            is_shown |= written.contains(&name);
            inside.insert(name, part.bytes.clone());
        }
        let is_said_already = part.kind == "text/plain" && !part.is_attached() && (*is_choice || page.is_none() && part.name().is_none());
        if !is_shown && !is_said_already {
            attached.push(Attached { name: name_of(part, at), bytes: part.bytes.clone() });
        }
    }
    let letter = Letter { subject: told("subject"), from: told("from"), to: told("to"), copy: told("cc"), sent: when::from_mail(&told("date")), body: body.map_or(Body::None, |(_, body)| body), inside };
    Some((letter, attached))
}

/// What Outlook keeps about a mail or a part of it, by Microsoft's numbers.
struct Kept<'a> {
    store: &'a Store,
    page: u32,
}

impl Kept<'_> {
    fn bytes(&self, what: &str) -> Option<Vec<u8>> {
        self.store.read(&format!("__substg1.0_{what}0102"))
    }

    fn text(&self, what: &str) -> Option<String> {
        let wide = self.store.read(&format!("__substg1.0_{what}001F")).map(|bytes| String::from_utf16_lossy(&bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect::<Vec<_>>()));
        let text = wide.or_else(|| self.store.read(&format!("__substg1.0_{what}001E")).map(|bytes| charset::decode(&bytes, None, self.page)))?;
        Some(text.trim_end_matches('\0').to_string()).filter(|text| !text.trim().is_empty())
    }
}

/// A number or a moment out of the list of what needs no file of its own. `skip` is how long its head is.
fn small(list: &[u8], skip: usize, what: u16) -> Option<u64> {
    let entry = list.get(skip..)?.chunks_exact(16).find(|entry| u16::from_le_bytes([entry[2], entry[3]]) == what)?;
    Some(u64::from_le_bytes(entry[8..].try_into().ok()?))
}

pub fn from_outlook(bytes: &[u8]) -> Option<(Letter, Vec<Attached>)> {
    const SENT: u16 = 0x0039;
    const CAME: u16 = 0x0E06;
    const PAGE: u16 = 0x3FFD;
    const WEB_PAGE: u16 = 0x3FDE;
    const HEAD: usize = 32;
    let store = Store::open(bytes).ok()?;
    let list = store.read("__properties_version1.0")?;
    let number = |what: u16| small(&list, HEAD, what);
    let kept = Kept { store: &store, page: number(PAGE).map_or(1252, |page| page as u32) };
    let (name, address) = (kept.text("0C1A").unwrap_or_default(), kept.text("5D01").or(kept.text("0C1F")).filter(|address| address.contains('@')).unwrap_or_default());
    let from = if address.is_empty() || name == address { name + &address } else { format!("{name} <{address}>") };
    let page = kept.bytes("1013").map(|bytes| charset::decode_page(&bytes, None, number(WEB_PAGE).map_or(kept.page, |page| page as u32))).or(kept.text("1013"));
    let rich = kept.bytes("1009").and_then(|bytes| unpacked(&bytes));
    let body = match (page, rich, kept.text("1000")) {
        (Some(page), ..) => Body::Page(page),
        (_, Some(rich), _) if rich.windows(9).any(|part| part == b"\\fromhtml") => Body::Page(page_in(&rich)),
        (_, Some(rich), text) if text.is_none() || !rich.windows(9).any(|part| part == b"\\fromtext") => Body::Rich(rich),
        (.., Some(text)) => Body::Plain(text),
        _ => Body::None,
    };
    let written = if let Body::Page(text) = &body { text.clone() } else { String::new() };
    let (mut inside, mut attached) = (HashMap::new(), Vec::new());
    let mut folders = store.folders();
    folders.sort();
    for (at, folder) in folders.iter().filter(|name| name.starts_with("__attach_version1.0_")).enumerate() {
        let Some(part) = store.inside(folder) else { continue };
        let of_part = Kept { store: &part, page: kept.page };
        let Some(bytes) = of_part.bytes("3701") else { continue };
        let name = of_part.text("3707").or(of_part.text("3704")).or(of_part.text("3001")).unwrap_or(format!("Part {}", at + 1));
        match of_part.text("3712").map(|id| id.trim_matches(['<', '>']).to_string()).filter(|id| written.contains(id.as_str())) {
            Some(id) => _ = inside.insert(id, bytes),
            None => attached.push(Attached { name: name.rsplit(['/', '\\']).next().unwrap_or_default().into(), bytes }),
        }
    }
    let sent = number(SENT).or(number(CAME)).filter(|ticks| *ticks > 0).map(when::from_windows);
    let letter = Letter { subject: kept.text("0037").unwrap_or_default(), from, to: kept.text("0E04").unwrap_or_default(), copy: kept.text("0E03").unwrap_or_default(), sent, body, inside };
    Some((letter, attached))
}

/// Outlook packs rich text in a way of its own, which begins with the words it needs most.
fn unpacked(bytes: &[u8]) -> Option<Vec<u8>> {
    const WORDS: &[u8] = b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \\froman \\fswiss \\fmodern \\fscript \\fdecor MS Sans SerifSymbolArialTimes New RomanCourier{\\colortbl\\red0\\green0\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx";
    const ROUND: usize = 4096;
    let size = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    let body = bytes.get(16..)?;
    match bytes.get(8..12)? {
        b"MELA" => return Some(body[..body.len().min(size)].to_vec()),
        b"LZFu" => {}
        _ => return None,
    }
    let mut held = [b' '; ROUND];
    held[..WORDS.len()].copy_from_slice(WORDS);
    let (mut at, mut from) = (WORDS.len(), 0);
    let mut out = Vec::new();
    while let Some(flags) = body.get(from) {
        from += 1;
        for bit in 0..8 {
            if flags >> bit & 1 == 0 {
                let Some(letter) = body.get(from) else { return Some(out) };
                held[at] = *letter;
                out.push(*letter);
                (at, from) = ((at + 1) % ROUND, from + 1);
                continue;
            }
            let Some([high, low]) = body.get(from..from + 2) else { return Some(out) };
            from += 2;
            let mut back = (*high as usize) << 4 | (*low as usize) >> 4;
            if back == at {
                return Some(out);
            }
            for _ in 0..(low & 15) + 2 {
                let letter = held[back];
                held[at] = letter;
                out.push(letter);
                (at, back) = ((at + 1) % ROUND, (back + 1) % ROUND);
            }
        }
    }
    Some(out)
}

/// The web page that lies in rich text between marks of its own.
fn page_in(rich: &[u8]) -> String {
    let mut out: Vec<u8> = Vec::new();
    // Whether text counts, for every brace that is open: what only rich text needs does not.
    let mut open = vec![(true, false)];
    let mut page = 1252;
    let mut at = 0;
    let mut skip = 0;
    while at < rich.len() {
        let letter = rich[at];
        at += 1;
        let (counts, is_extra) = *open.last().unwrap_or(&(true, false));
        let is_text = counts && !is_extra;
        match letter {
            b'{' => {
                let is_tag = rich[at..].starts_with(b"\\*\\htmltag");
                let is_other = !is_tag && (rich[at..].starts_with(b"\\*") || [&b"\\fonttbl"[..], b"\\colortbl", b"\\stylesheet", b"\\info", b"\\pntext"].iter().any(|start| rich[at..].starts_with(start)));
                open.push((counts && !is_other, is_extra && !is_tag));
            }
            b'}' if open.len() > 1 => _ = open.pop(),
            b'\r' | b'\n' | b'}' => {}
            b'\\' => {
                let Some(next) = rich.get(at) else { break };
                if !next.is_ascii_alphabetic() {
                    at += 1;
                    match next {
                        b'\'' => {
                            let byte = rich.get(at..at + 2).and_then(|two| std::str::from_utf8(two).ok()).and_then(|two| u8::from_str_radix(two, 16).ok());
                            at += 2;
                            if skip > 0 {
                                skip -= 1;
                            } else if is_text {
                                out.extend(byte.map(|byte| charset::decode(&[byte], None, page)).unwrap_or_default().bytes());
                            }
                        }
                        b'~' if is_text => out.extend("&nbsp;".bytes()),
                        b'\\' | b'{' | b'}' if is_text => out.push(*next),
                        _ => {}
                    }
                    continue;
                }
                let long = rich[at..].iter().take_while(|byte| byte.is_ascii_alphabetic()).count();
                let word = &rich[at..at + long];
                at += long;
                let digits = rich[at..].iter().enumerate().take_while(|(place, byte)| byte.is_ascii_digit() || *place == 0 && **byte == b'-').count();
                let number: Option<i64> = std::str::from_utf8(&rich[at..at + digits]).ok().and_then(|digits| digits.parse().ok());
                at += digits + (rich.get(at + digits) == Some(&b' ')) as usize;
                match word {
                    b"ansicpg" => page = number.unwrap_or(1252) as u32,
                    b"htmlrtf" => {
                        if let Some(last) = open.last_mut() {
                            last.1 = number != Some(0);
                        }
                    }
                    b"par" | b"line" if is_text => out.push(b'\n'),
                    b"tab" if is_text => out.push(b'\t'),
                    b"u" if is_text => {
                        out.extend(char::from_u32(number.unwrap_or(0) as u16 as u32).map(String::from).unwrap_or_default().bytes());
                        skip = 1;
                    }
                    _ => {}
                }
            }
            _ if skip > 0 => skip -= 1,
            _ if is_text => out.push(letter),
            _ => {}
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime::from_base64;
    use kwrite::model::Piece;

    fn words(letter: &Letter) -> String {
        let shown = letter.show(&HashMap::new());
        let lines = shown.document.blocks.iter().filter_map(|block| if let Block::Line(line) = block { Some(line) } else { None });
        lines.map(|line| line.pieces.iter().map(|piece| if let Piece::Text(text, _) = piece { text.as_str() } else { "[picture]" }).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAACgAAAAoCAIAAAADnC86AAAATklEQVR4nO3NMQHAIBAEwc8Kwb+UyKLlDCwFNwbm+9eaG7iyTmMRZnZqrMGrUmMNXpUaa/Cq1FiDV6XGGrwqNdbgVamxBq9KjTV41Twebzq0AVQGVb7ZAAAAAElFTkSuQmCC";

    #[test]
    fn the_nicest_body_is_shown_and_the_rest_is_attached() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let mail = format!("From: =?utf-8?q?J=C3=B6?= <j@x.y>\nTo: b@x.y\nSubject: S\nDate: Tue, 3 Dec 2024 12:00:00 +0000\nContent-Type: multipart/mixed; boundary=m\n\n--m\nContent-Type: multipart/related; boundary=r\n\n--r\nContent-Type: multipart/alternative; boundary=a\n\n--a\nContent-Type: text/plain\n\nplain\n--a\nContent-Type: text/html\n\n<p>page <img src='cid:pic' width=40 height=40><img src='https://x.y/p.png'></p>\n--a--\n--r\nContent-Type: image/png; name=p.png\nContent-ID: <pic>\nContent-Transfer-Encoding: base64\n\n{DOT}\n--r--\n--m\nContent-Type: application/pdf\nContent-Disposition: attachment; filename=\"..\\\\a.pdf\"\nContent-Transfer-Encoding: base64\n\nAAEC\n--m\nContent-Type: message/rfc822\n\nSubject: Inner\n\nx\n--m--");
        let (letter, attached) = from_mail(mail.as_bytes()).unwrap();
        let text = words(&letter);
        assert!(text.starts_with("S\nFrom\tJö <j@x.y>\nTo\tb@x.y\nSent\t") && text.contains("page [picture]") && !text.contains("plain"), "{text}");
        assert_eq!(attached.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["a.pdf", "Inner.eml"]);
        assert_eq!(letter.show(&HashMap::new()).missing, ["https://x.y/p.png"]);
        let fetched = HashMap::from([("https://x.y/p.png".to_string(), from_base64(DOT.as_bytes()))]);
        assert!(letter.show(&fetched).missing.is_empty());
    }

    #[test]
    fn plain_mails_and_no_mails() {
        let (letter, attached) = from_mail(b"Subject: a\nFrom: b\n\none\n> two").unwrap();
        assert!(words(&letter).ends_with("one\n> two") && attached.is_empty());
        assert!(from_mail(b"\x01\x02\x03: x\nabc").is_none());
        assert!(words(&from_mail(b"Subject: a\n\n").unwrap().0).contains("a"));
    }

    fn list(entries: &[(u16, u16, u64)]) -> Vec<u8> {
        let mut bytes = vec![0; 32];
        for (kind, what, value) in entries {
            bytes.extend(kind.to_le_bytes().into_iter().chain(what.to_le_bytes()).chain([6, 0, 0, 0]).chain(value.to_le_bytes()));
        }
        bytes
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn mails_of_outlook_are_read() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let files = [
            ("__properties_version1.0", list(&[(0x40, 0x0039, 133_777_008_000_000_000), (3, 0x3FFD, 1251)])),
            ("__substg1.0_0037001F", wide("Привет")),
            ("__substg1.0_0C1A001E", b"\xCF\xF0".to_vec()),
            ("__substg1.0_5D01001F", wide("p@x.y")),
            ("__substg1.0_0E04001F", wide("Me; You")),
            ("__substg1.0_10130102", b"<b>hello</b><img src='cid:one@1'>".to_vec()),
            ("__attach_version1.0_#00000000/__substg1.0_37010102", from_base64(DOT.as_bytes())),
            ("__attach_version1.0_#00000000/__substg1.0_3712001F", wide("one@1")),
            ("__attach_version1.0_#00000001/__substg1.0_37010102", vec![1, 2]),
            ("__attach_version1.0_#00000001/__substg1.0_3707001F", wide("list.xlsx")),
        ];
        let bytes = kwrite::store::packing::packed(&files);
        let (letter, attached) = from_outlook(&bytes).unwrap();
        let text = words(&letter);
        assert!(text.starts_with("Привет\nFrom\tПр <p@x.y>\nTo\tMe; You\nSent\t") && text.contains("2024") && text.ends_with("hello[picture]"), "{text}");
        assert_eq!((attached.len(), attached[0].name.as_str(), &attached[0].bytes[..]), (1, "list.xlsx", &[1u8, 2][..]));
    }

    #[test]
    fn packed_rich_text_is_unpacked() {
        // From Microsoft's description of it.
        let bytes = [0x2d, 0, 0, 0, 0x2b, 0, 0, 0, 0x4c, 0x5a, 0x46, 0x75, 0xf1, 0xc5, 0xc7, 0xa7, 0x03, 0x00, 0x0a, 0x00, 0x72, 0x63, 0x70, 0x67, 0x31, 0x32, 0x35, 0x42, 0x32, 0x0a, 0xf3, 0x20, 0x68, 0x65, 0x6c, 0x09, 0x00, 0x20, 0x62, 0x77, 0x05, 0xb0, 0x6c, 0x64, 0x7d, 0x0a, 0x80, 0x0f, 0xa0];
        assert_eq!(unpacked(&bytes).unwrap(), b"{\\rtf1\\ansi\\ansicpg1252\\pard hello world}\r\n");
        assert!(unpacked(b"short").is_none());
    }

    #[test]
    fn web_pages_come_out_of_rich_text() {
        let rich = br"{\rtf1\ansi\ansicpg1252\fromhtml1 \deff0{\fonttbl{\f0 Arial;}}{\*\htmltag64 <p>}\htmlrtf {\htmlrtf0 a\'fc \u8364?\{x\}{\*\htmltag84 <b>}\htmlrtf {\b\htmlrtf0 bold{\*\htmltag92 </b>}\htmlrtf }\htmlrtf0 \htmlrtf \par}\htmlrtf0 {\*\htmltag72 </p>}}";
        assert_eq!(page_in(rich).replace('\n', ""), "<p>aü €{x}<b>bold</b></p>");
    }
}
