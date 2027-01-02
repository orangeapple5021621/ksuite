//! What was opened, whichever kind of file it is: what stands at its side, its pages, and what came along with it.

use crate::help::Help;
use crate::html::{self, Reader};
use crate::letter::Letter;
use crate::sheets::Sheets;
use crate::{letter, people, plans};
use kit::text::usual_font;
use kwrite::model::{Block, Document, Form, Line, Look, Piece, Side};
use std::collections::HashMap;
use std::path::Path;

/// Larger files would fill the memory.
const BIGGEST: u64 = 1 << 30;
pub const READABLE: &str = "*.chm;*.eml;*.msg;*.vcf;*.contact;*.ics;*.xps;*.oxps";

/// A line at the side.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub depth: usize,
    /// Where it leads. Some only hold others together.
    pub goes: Option<String>,
}

/// A file that came with a mail.
pub struct Attached {
    pub name: String,
    pub bytes: Vec<u8>,
}

pub struct Shown {
    pub document: Document,
    /// Pictures that lie on the web.
    pub missing: Vec<String>,
}

pub enum What {
    Help(Box<Help>),
    Letter(Letter),
    /// Contacts, or dates: everything is on one page.
    One(Document),
    Sheets(Sheets),
}

pub struct Book {
    pub title: String,
    pub entries: Vec<Entry>,
    pub attached: Vec<Attached>,
    pub what: What,
}

fn why(error: &std::io::Error) -> String {
    kit::paper::why(error)
}

pub fn open(path: &Path) -> Result<Book, String> {
    let about = std::fs::metadata(path).map_err(|error| why(&error))?;
    if about.is_dir() {
        return Err("it is a folder".into());
    }
    if about.len() > BIGGEST {
        return Err("it is too big".into());
    }
    let bytes = std::fs::read(path).map_err(|error| why(&error))?;
    let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    understand(bytes, &ending, &kit::paper::name_of(path)).ok_or_else(|| "it is damaged, or not what its name says".into())
}

/// Goes by what a file is first, and by what it is called where that says nothing.
fn understand(bytes: Vec<u8>, ending: &str, name: &str) -> Option<Book> {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).trim_start_matches('\u{FEFF}').trim_start().to_uppercase();
    if bytes.starts_with(b"ITSF") {
        let help = Help::open(bytes)?;
        return Some(Book { title: help.title().unwrap_or(name).into(), entries: help.entries(), attached: Vec::new(), what: What::Help(Box::new(help)) });
    }
    if bytes.starts_with(b"PK\x03\x04") {
        let sheets = Sheets::open(bytes)?;
        return Some(Book { title: name.into(), entries: Vec::new(), attached: Vec::new(), what: What::Sheets(sheets) });
    }
    if kwrite::store::Store::is_one(&bytes) {
        return Some(of_letter(letter::from_outlook(&bytes)?, name));
    }
    if start.starts_with("BEGIN:VCALENDAR") || start.starts_with("BEGIN:VEVENT") || ending == "ics" {
        return one(name, plans::read(&bytes)?);
    }
    if start.starts_with("BEGIN:VCARD") || ending == "vcf" {
        return one(name, people::read(&bytes)?);
    }
    if ending == "contact" {
        return one(name, people::from_windows(&bytes)?);
    }
    Some(of_letter(letter::from_mail(&bytes)?, name))
}

fn of_letter((letter, attached): (Letter, Vec<Attached>), name: &str) -> Book {
    let title = Some(letter.subject.trim()).filter(|subject| !subject.is_empty()).unwrap_or(name).to_string();
    Book { title, entries: Vec::new(), attached, what: What::Letter(letter) }
}

/// Everything on one page, with the names at the side if there are several.
fn one(name: &str, parts: Vec<(String, Vec<Block>)>) -> Option<Book> {
    if parts.is_empty() {
        return None;
    }
    let entry = |(at, (name, _)): (usize, &(String, Vec<Block>))| Entry { name: name.clone(), depth: 0, goes: Some(format!("#{at}")) };
    let entries = if parts.len() > 1 { parts.iter().enumerate().map(entry).collect() } else { Vec::new() };
    let title = if parts.len() == 1 { parts[0].0.clone() } else { name.into() };
    let mut blocks = Vec::new();
    for (at, (_, part)) in parts.into_iter().enumerate() {
        if at > 0 {
            blocks.extend([Block::Line(Line::default()), rule()]);
        }
        blocks.extend(part);
    }
    Some(Book { title, entries, attached: Vec::new(), what: What::One(Document { blocks, sheet: kwrite::file::usual_sheet(), lost: Vec::new() }) })
}

impl Book {
    /// Where one begins to read.
    pub fn home(&self) -> String {
        match &self.what {
            What::Help(help) => help.home(),
            _ => String::new(),
        }
    }

    /// The page at an address. `fetched` is what was got from the web for it.
    pub fn show(&self, address: &str, fetched: &HashMap<String, Vec<u8>>) -> Option<Shown> {
        match &self.what {
            What::Help(help) => help.show(address),
            What::Letter(letter) => Some(letter.show(fetched)),
            What::One(document) => {
                let mut document = document.clone();
                let at = address.strip_prefix('#').and_then(|at| at.parse::<usize>().ok());
                if let Some(line) = at.and_then(|at| heads(&mut document).nth(at)) {
                    line.pieces.insert(0, Piece::Text(html::HERE.into(), Look::default()));
                }
                Some(Shown { document, missing: Vec::new() })
            }
            What::Sheets(_) => None,
        }
    }
}

/// The lines with which its parts begin.
fn heads(document: &mut Document) -> impl Iterator<Item = &mut Line> {
    document.blocks.iter_mut().filter_map(|block| match block {
        Block::Line(line) if matches!(line.pieces.first(), Some(Piece::Text(_, look)) if look.size == HEAD) => Some(line),
        _ => None,
    })
}

// How everything looks that is not a page already.

const HEAD: i32 = 36;
const QUIET: u32 = 0x70757A;
/// How far in the values stand behind their names.
const FIELD: i32 = 1700;

pub fn look(size: i32) -> Look {
    Look { font: usual_font().into(), size, ..Look::default() }
}

/// What a part begins with.
pub fn head(text: &str) -> Line {
    let mut line = Line { form: Form { after: 100, ..Form::default() }, ..Line::default() };
    line.write(if text.trim().is_empty() { "Untitled" } else { text.trim() }, &Look { bold: true, ..look(HEAD) });
    line
}

pub fn quiet(text: &str) -> Block {
    let mut line = Line { form: Form { after: 60, ..Form::default() }, ..Line::default() };
    line.write(text, &Look { ink: Some(QUIET), ..look(20) });
    Block::Line(line)
}

/// What something is, and its value behind that. `to` is where it leads.
pub fn field(name: &str, value: &str, to: Option<String>) -> Option<Block> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let form = Form { left: FIELD, first: -FIELD, after: 60, tabs: vec![(Side::Left, FIELD)], ..Form::default() };
    let mut line = Line { form, ..Line::default() };
    line.write(&format!("{name}\t"), &Look { ink: Some(QUIET), ..look(20) });
    let own = if to.is_some() { Look { link: to, ink: Some(0x0B57D0), under: true, ..look(20) } } else { look(20) };
    line.write(value, &own);
    Some(Block::Line(line))
}

/// A line across the page.
pub fn rule() -> Block {
    let sheet = kwrite::file::usual_sheet();
    let form = Form { tabs: vec![(Side::Right, sheet.w - sheet.left - sheet.right - 20)], after: 180, ..Form::default() };
    let mut line = Line { form, ..Line::default() };
    line.write("\t", &Look { under: true, ink: Some(0xC8CCD0), ..look(12) });
    Block::Line(line)
}

/// Text without any looks, as lines. What was quoted from others is quieter.
pub fn plain(text: &str) -> Vec<Block> {
    let lines = text.lines().map(|row| {
        let mut line = Line::default();
        let ink = row.trim_start().starts_with('>').then_some(QUIET);
        line.write(row.trim_end(), &Look { ink, ..look(21) });
        if line.pieces.is_empty() {
            line.bare = Some((usual_font().into(), 21));
        }
        Block::Line(line)
    });
    lines.collect()
}

/// A web page out of a mail.
pub fn from_page(text: &str, get: &dyn Fn(&str) -> Option<Vec<u8>>) -> (Vec<Block>, Vec<String>) {
    let page = html::read(text, &Reader { get, mark: None, shows_hidden: false });
    (page.document.blocks, page.missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIL: &str = "From: =?utf-8?q?J=C3=B6?= <j@x.y>\nTo: b@x.y, \"B, C\" <c@x.y>\nSubject: =?iso-8859-1?B?SGFsbPY=?= again\nDate: Tue, 3 Dec 2024 12:00:00 +0000\nContent-Type: multipart/mixed; boundary=m\n\n--m\nContent-Type: multipart/alternative; boundary=a\n\n--a\nContent-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: quoted-printable\n\nplain =E2=82=AC\n> quoted =\n--a\nContent-Type: text/html\n\n<html><head><style>p.x, td > b { color: #f80; margin: 1em 2px; font: bold 12px/1.4 'Arial' } @media print { p { color: red } }</style></head><body bgcolor=#fff><p class=x style='background:url(a.png); width:50%'>page &amp; &#8364; &nbsp;<img src='cid:pic' width=40 height=40><a href=\"mailto:x@y.z?subject=Hi%20there\">write</a><table border=1 width=90%><tr><td colspan=2 rowspan=3>a<td>b</tr><tr><th>c<table><tr><td>inner</table></table><ul><li>one<ol start=3><li>two</ol></ul><pre>  kept\n\tso</pre><!-- note --></body></html>\n--a--\n--m\nContent-Type: application/pdf\nContent-Disposition: attachment; filename*0*=utf-8''a%20; filename*1=\"b.pdf\"\nContent-Transfer-Encoding: base64\n\nAAEC\n--m\nContent-Type: message/rfc822\n\nSubject: Inner\n\nx\n--m--\n";
    const CARD: &str = "BEGIN:VCARD\nVERSION:3.0\nN:Lee;Ann;M;Dr;\nFN:Ann Lee\nORG:Tea;Shop\nTEL;TYPE=CELL,VOICE:+1 555\nEMAIL;TYPE=work:a@b.c\nADR;TYPE=HOME:;;1 Way;Town;;123;Land\nBDAY:1990-02-30\nNOTE:one\\ntwo\\, three\nPHOTO;ENCODING=b;TYPE=PNG:iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==\nitem1.URL;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:https=3A//x.y=\n/z\nEND:VCARD\nBEGIN:VCARD\nFN:Bo\nEND:VCARD\n";
    const DATES: &str = "BEGIN:VCALENDAR\nMETHOD:REQUEST\nBEGIN:VTIMEZONE\nTZID:Europe/Berlin\nBEGIN:DAYLIGHT\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0200\nDTSTART:19700329T020000\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\nEND:DAYLIGHT\nEND:VTIMEZONE\nBEGIN:VEVENT\nSUMMARY:Tea\nDTSTART;TZID=Europe/Berlin:20260701T150000\nDURATION:P1DT2H30M\nRRULE:FREQ=MONTHLY;INTERVAL=2;BYDAY=2TU,-1FR;COUNT=5\nEXDATE:20260801\nLOCATION:Here\\, there\nORGANIZER;CN=\"Bo\":mailto:b@x.y\nATTENDEE;PARTSTAT=ACCEPTED;CN=Cy:mailto:c@x.y\nBEGIN:VALARM\nTRIGGER:-PT15M\nEND:VALARM\nEND:VEVENT\nBEGIN:VTODO\nSUMMARY:Cups\nDUE;VALUE=DATE:20260230\nPERCENT-COMPLETE:40\nEND:VTODO\nEND:VCALENDAR\n";
    const PERSON: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><c:contact xmlns:c=\"http://schemas.microsoft.com/Contact\"><c:NameCollection><c:Name><c:GivenName>Ann</c:GivenName></c:Name></c:NameCollection><c:PhoneNumberCollection><c:PhoneNumber><c:Number>1</c:Number><c:LabelCollection><c:Label>Cellular</c:Label></c:LabelCollection></c:PhoneNumber></c:PhoneNumberCollection></c:contact>";

    /// The round is in the message, so that it can be looked at again.
    #[test]
    fn spoilt_files_bring_nothing_down() {
        for (whole, ending) in [(MAIL, "eml"), (CARD, "vcf"), (DATES, "ics"), (PERSON, "contact")] {
            assert!(understand(whole.into(), ending, "name").is_some(), "{ending}");
            let mut read_anyway = 0;
            for round in 0..4000 {
                let start = std::time::Instant::now();
                let file = kit::spoil::spoilt(whole.as_bytes(), round);
                let read = std::panic::catch_unwind(|| understand(file, ending, "name").map(|book| book.show(&book.home(), &HashMap::new())).is_some());
                assert!(read.is_ok() && start.elapsed().as_secs() < 2, "{ending}, round {round}, {:?}", start.elapsed());
                read_anyway += read.unwrap() as u32;
            }
            assert!(read_anyway > 50, "{ending}: only {read_anyway} were still read");
        }
    }

    #[test]
    fn files_are_known_by_what_they_are() {
        let what = |bytes: &[u8], ending: &str| understand(bytes.to_vec(), ending, "name").map(|book| (book.title, book.entries.len()));
        assert_eq!(what(b"BEGIN:VCARD\nFN:Ann\nEND:VCARD\nBEGIN:VCARD\nFN:Bo\nEND:VCARD", "txt"), Some(("name".into(), 2)));
        assert_eq!(what(b"BEGIN:VCARD\nFN:Ann\nEND:VCARD", "vcf"), Some(("Ann".into(), 0)));
        assert_eq!(what(b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:Tea\nDTSTART:20260101\nEND:VEVENT\nEND:VCALENDAR", "ics"), Some(("Tea".into(), 0)));
        assert_eq!(what(b"From: a@b.c\nSubject: Hello\n\nx", "eml"), Some(("Hello".into(), 0)));
        assert!(what(b"\x00\x01\x02 nothing", "eml").is_none() && what(b"ITSF", "chm").is_none() && what(b"PK\x03\x04", "xps").is_none());
    }

    #[test]
    fn one_goes_to_a_part_by_its_number() {
        let book = understand(b"BEGIN:VCARD\nFN:Ann\nEND:VCARD\nBEGIN:VCARD\nFN:Bo\nEND:VCARD".to_vec(), "vcf", "x").unwrap();
        let shown = book.show("#1", &HashMap::new()).unwrap();
        let texts: Vec<String> = shown.document.blocks.iter().filter_map(|block| if let Block::Line(line) = block { Some(line) } else { None }).flat_map(|line| &line.pieces).filter_map(|piece| if let Piece::Text(text, _) = piece { Some(text.clone()) } else { None }).collect();
        let at = texts.iter().position(|text| text.starts_with(html::HERE)).unwrap();
        assert_eq!(texts[at + 1], "Bo");
    }
}
