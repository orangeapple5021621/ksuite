//! Contacts: cards as phones and mail programs exchange them (`.vcf`), and Windows' own (`.contact`).

use crate::book::{field, head, quiet};
use crate::mime::{self, from_base64, Entry};
use crate::when;
use kwrite::model::{Block, Form, Line, Piece, INCH};
use kwrite::picture;

#[derive(Default)]
struct Person {
    name: String,
    /// What they do, and where.
    work: String,
    picture: Option<Vec<u8>>,
    /// What it is, the value, and where it leads.
    fields: Vec<(String, String, Option<String>)>,
    note: String,
}

/// `home` and the like in words, in front of what it is about.
fn kind(entry: &Entry, what: &str) -> String {
    let known = [("CELL", "Mobile"), ("HOME", "Home"), ("WORK", "Work"), ("FAX", "Fax"), ("PAGER", "Pager"), ("MAIN", "Main"), ("CAR", "Car")];
    let types: Vec<String> = entry.told("TYPE").map(str::to_uppercase).collect();
    let words: Vec<&str> = known.iter().filter(|(name, _)| types.iter().any(|own| own == name)).map(|(_, word)| *word).collect();
    match words.join(" ").as_str() {
        "" => what.into(),
        one if what == "Phone" => one.into(),
        some => format!("{some} {}", what.to_lowercase()),
    }
}

fn link(kind: &str, value: &str) -> Option<String> {
    match kind {
        "mail" => Some(format!("mailto:{}", value.trim())),
        "web" if value.starts_with("http://") || value.starts_with("https://") => Some(value.trim().into()),
        "web" if value.contains('.') && !value.contains(':') => Some(format!("https://{}", value.trim())),
        _ => None,
    }
}

/// `19801231` or `1980-12-31`, and `--1231` for people who keep the year to themselves.
fn birthday(text: &str) -> String {
    let digits: String = text.split('T').next().unwrap_or_default().chars().filter(char::is_ascii_digit).collect();
    let number = |from: usize, to: usize| digits.get(from..to).and_then(|part| part.parse::<i64>().ok());
    match (digits.len(), number(0, 4), number(4, 6), number(6, 8)) {
        (8, Some(year), Some(month @ 1..=12), Some(day @ 1..=31)) => when::day_words(when::days(year, month, day) * when::DAY),
        _ => text.into(),
    }
}

fn filled(parts: &[String], between: &str) -> String {
    parts.iter().map(|part| part.trim()).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(between)
}

fn from_card(entries: &[Entry]) -> Person {
    let mut person = Person::default();
    let mut work = [String::new(), String::new()];
    for entry in entries {
        let text = entry.text();
        let mut add = |name: String, value: String, to: Option<String>| person.fields.push((name, value, to));
        match entry.name.as_str() {
            "FN" => person.name = text,
            "N" if person.name.is_empty() => {
                let parts = entry.fields();
                let part = |at: usize| parts.get(at).cloned().unwrap_or_default();
                person.name = filled(&[part(3), part(1), part(2), part(0), part(4)], " ");
            }
            "NICKNAME" => add("Nickname".into(), text, None),
            "TITLE" | "ROLE" if work[0].is_empty() => work[0] = text,
            "ORG" => work[1] = filled(&entry.fields(), ", "),
            "TEL" => add(kind(entry, "Phone"), text.trim_start_matches("tel:").into(), None),
            "EMAIL" => add(kind(entry, "Mail"), text.clone(), link("mail", &text)),
            "ADR" => {
                let parts = entry.fields();
                let part = |at: usize| parts.get(at).cloned().unwrap_or_default();
                let place = filled(&[part(5), part(3)], " ");
                add(kind(entry, "Address"), filled(&[part(2), part(0), part(1), place, part(4), part(6)], "\n"), None);
            }
            "URL" => add("Web page".into(), text.clone(), link("web", &text)),
            "IMPP" | "X-SKYPE" | "X-JABBER" | "X-AIM" | "X-ICQ" => add("Chat".into(), text, None),
            "BDAY" => add("Birthday".into(), birthday(&text), None),
            "ANNIVERSARY" => add("Anniversary".into(), birthday(&text), None),
            "NOTE" => person.note = text,
            "PHOTO" => person.picture = text.split_once("base64,").map(|(_, data)| from_base64(data.as_bytes())).or_else(|| (!text.contains("://")).then(|| from_base64(text.as_bytes()))),
            _ => {}
        }
    }
    person.work = filled(&work, ", ");
    person
}

fn shown(person: Person) -> (String, Vec<Block>) {
    let mut blocks = Vec::new();
    let drawn = person.picture.and_then(|bytes| picture::ready(bytes, None));
    if let Some(picture) = drawn {
        let h = INCH;
        let w = (picture.w as i64 * h as i64 / picture.h.max(1) as i64).clamp(200, 4 * INCH as i64) as i32;
        blocks.push(Block::Line(Line { form: Form { after: 120, ..Form::default() }, pieces: vec![Piece::Picture(kwrite::model::Picture { w, h, ..picture })], bare: None }));
    }
    blocks.push(Block::Line(head(&person.name)));
    if !person.work.is_empty() {
        blocks.push(quiet(&person.work));
    }
    blocks.extend(person.fields.into_iter().filter_map(|(name, value, to)| field(&name, &value, to)));
    blocks.extend(field("Note", &person.note, None));
    (if person.name.trim().is_empty() { "Untitled".into() } else { person.name }, blocks)
}

/// Every card in the file, with the names.
pub fn read(bytes: &[u8]) -> Option<Vec<(String, Vec<Block>)>> {
    let entries = mime::entries(bytes);
    let mut people = Vec::new();
    let mut from = None;
    for (at, entry) in entries.iter().enumerate() {
        let is_card = entry.value.trim().eq_ignore_ascii_case("VCARD");
        match entry.name.as_str() {
            "BEGIN" if is_card => from = Some(at + 1),
            "END" if is_card => people.extend(from.take().map(|from| shown(from_card(&entries[from..at])))),
            _ => {}
        }
    }
    people.extend(from.map(|from| shown(from_card(&entries[from..]))));
    (!people.is_empty()).then_some(people)
}

pub fn from_windows(bytes: &[u8]) -> Option<Vec<(String, Vec<Block>)>> {
    let text = kit::paper::text_of(bytes);
    let page = roxmltree::Document::parse(&text).ok()?;
    let root = page.root_element();
    if root.tag_name().name() != "contact" {
        return None;
    }
    let find = |node: roxmltree::Node, name: &str| node.descendants().find(|part| part.tag_name().name() == name).and_then(|part| part.text()).unwrap_or_default().trim().to_string();
    let kind = |node: roxmltree::Node, what: &str| {
        let labels: Vec<String> = node.descendants().filter(|part| part.tag_name().name() == "Label").filter_map(|part| part.text()).map(str::to_lowercase).collect();
        let word = [("cellular", "Mobile"), ("fax", "Fax"), ("personal", "Home"), ("business", "Work")].iter().find(|(label, _)| labels.iter().any(|own| own == label)).map(|(_, word)| *word);
        match word {
            Some(word) if what == "Phone" => word.to_string(),
            Some(word) => format!("{word} {}", what.to_lowercase()),
            None => what.into(),
        }
    };
    let mut person = Person { name: find(root, "FormattedName"), note: find(root, "Notes"), ..Person::default() };
    if person.name.is_empty() {
        person.name = filled(&[find(root, "GivenName"), find(root, "MiddleName"), find(root, "FamilyName")], " ");
    }
    person.work = filled(&[find(root, "JobTitle"), find(root, "Company")], ", ");
    for node in root.descendants() {
        let mut add = |name: String, value: String, to: Option<String>| person.fields.push((name, value, to));
        match node.tag_name().name() {
            "PhoneNumber" => add(kind(node, "Phone"), find(node, "Number"), None),
            "EmailAddress" => {
                let address = find(node, "Address");
                add("Mail".into(), address.clone(), link("mail", &address));
            }
            "PhysicalAddress" => {
                let place = filled(&[find(node, "PostalCode"), find(node, "Locality")], " ");
                add(kind(node, "Address"), filled(&[find(node, "Street"), place, find(node, "Region"), find(node, "Country")], "\n"), None);
            }
            "Url" => {
                let address = find(node, "Value");
                add("Web page".into(), address.clone(), link("web", &address));
            }
            "Date" => add(if kind(node, "").trim().is_empty() { "Date" } else { "Birthday" }.into(), birthday(&find(node, "Value")), None),
            "Photo" if person.picture.is_none() => person.picture = Some(from_base64(find(node, "Value").as_bytes())).filter(|bytes| !bytes.is_empty()),
            _ => {}
        }
    }
    Some(vec![shown(person)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(blocks: &[Block]) -> String {
        let lines = blocks.iter().filter_map(|block| if let Block::Line(line) = block { Some(line) } else { None });
        lines.map(|line| line.pieces.iter().map(|piece| if let Piece::Text(text, _) = piece { text.as_str() } else { "[picture]" }).collect::<String>()).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn cards_are_read() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let card = "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Lee;Ann;;Dr.;\r\nORG:Works;Lab\r\nTITLE:Chemist\r\nTEL;TYPE=CELL,VOICE:+1 2\r\nEMAIL;TYPE=WORK:a@b.c\r\nADR;TYPE=HOME:;;1 Road;Town;;999;Land\r\nBDAY:1980-12-31\r\nNOTE:one\\, two\r\nPHOTO;ENCODING=b;TYPE=PNG:iVBORw0KGgoAAAANSUhEUgAAACgAAAAoCAIAAAADnC86AAAATklEQVR4nO3NMQHAIBAEwc8Kwb+UyKLlDCwFNwbm+9eaG7iyTmMRZnZqrMGrUmMNXpUaa/Cq1FiDV6XGGrwqNdbgVamxBq9KjTV41Twebzq0AVQGVb7ZAAAAAElFTkSuQmCC\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Bo\r\nEND:VCARD";
        let people = read(card.as_bytes()).unwrap();
        assert_eq!(people.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["Dr. Ann Lee", "Bo"]);
        let text = words(&people[0].1);
        assert!(text.starts_with("[picture]|Dr. Ann Lee|Chemist, Works, Lab|Mobile\t+1 2|Work mail\ta@b.c|Home address\t1 Road\n999 Town\nLand|Birthday\t") && text.contains("1980") && text.ends_with("|Note\tone, two"), "{text}");
        assert!(read(b"nothing").is_none());
    }

    #[test]
    fn contacts_of_windows_are_read() {
        let contact = "<?xml version='1.0'?><c:contact xmlns:c='x'><c:NameCollection><c:Name><c:FormattedName>Ann Lee</c:FormattedName></c:Name></c:NameCollection><c:PhoneNumberCollection><c:PhoneNumber><c:Number>12</c:Number><c:LabelCollection><c:Label>Cellular</c:Label></c:LabelCollection></c:PhoneNumber></c:PhoneNumberCollection><c:EmailAddressCollection><c:EmailAddress><c:Address>a@b.c</c:Address></c:EmailAddress></c:EmailAddressCollection></c:contact>";
        let people = from_windows(contact.as_bytes()).unwrap();
        assert_eq!(words(&people[0].1), "Ann Lee|Mobile\t12|Mail\ta@b.c");
        assert!(from_windows(b"<x/>").is_none() && from_windows(b"x").is_none());
    }
}
