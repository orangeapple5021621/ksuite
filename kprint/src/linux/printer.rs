//! The printers that CUPS knows, and one that makes a PDF.

use crate::page::Paper;
use crate::printer::{Abilities, Choices};
use super::ipp::{ask, of, word, About, Sort, Value, Wish, PRINTER};
use windows::Win32::Foundation::RECT;

const PDF: &str = "Save as PDF";
/// So many dots to an inch is what everything is counted in.
const DOTS: i32 = 300;

/// A size of paper: our number for it, and how CUPS calls it. Its sides are in hundredths of a millimetre.
#[derive(Clone, PartialEq, Debug)]
struct Kind {
    number: i16,
    key: String,
    name: String,
    size: (i32, i32),
}

pub struct Printer {
    /// Nothing for the one that makes a file.
    queue: Option<String>,
    is_usual: bool,
    papers: Vec<Kind>,
    /// What it can't reach on the left, at the top, on the right and at the bottom, in hundredths of a millimetre.
    edges: [i32; 4],
    pub can: Abilities,
}

/// Every printer, the usual one first and the one that makes a PDF last.
pub fn all() -> Vec<Printer> {
    const GET_PRINTERS: u16 = 0x4002;
    let wanted = [
        "printer-name", "printer-info", "printer-type", "media-supported", "media-default", "color-supported", "sides-supported",
        "media-left-margin-supported", "media-top-margin-supported", "media-right-margin-supported", "media-bottom-margin-supported",
    ];
    let wish: Wish = (Sort::Keyword, "requested-attributes", wanted.map(|name| Value::Word(name.into())).to_vec());
    let groups = ask(GET_PRINTERS, "/", &[wish], &[], &[]).unwrap_or_default();
    let mut all: Vec<Printer> = groups.iter().filter(|(sort, _)| *sort == PRINTER).filter_map(|(_, about)| Printer::of(about)).collect();
    if let Some(own) = chosen_usual() {
        all.iter_mut().for_each(|printer| printer.is_usual = printer.queue.as_ref() == Some(&own));
    }
    all.sort_by_key(|printer| (!printer.is_usual, printer.can.name.to_lowercase()));
    let names: Vec<String> = all.iter().map(|printer| printer.can.name.clone()).collect();
    for printer in &mut all {
        if names.iter().filter(|name| **name == printer.can.name).count() > 1 {
            printer.can.name = printer.queue.clone().unwrap_or_default();
        }
    }
    all.push(Printer::for_files());
    all
}

/// The printer that this user made the usual one, which the service does not know.
fn chosen_usual() -> Option<String> {
    let own = std::env::var("PRINTER").ok().filter(|name| !name.is_empty());
    own.or_else(|| {
        let text = std::fs::read_to_string(std::path::Path::new(&std::env::var_os("HOME")?).join(".cups/lpoptions")).ok()?;
        text.lines().find_map(|line| line.strip_prefix("Default ")?.split([' ', '/']).next().map(String::from))
    })
}

impl Printer {
    pub fn open(name: &str) -> Result<Self, String> {
        let mut all = all().into_iter();
        if name.is_empty() { all.next() } else { all.find(|printer| printer.can.name == name || printer.queue.as_deref() == Some(name)) }.ok_or_else(|| format!("There is no printer called {name}"))
    }

    fn of(about: &About) -> Option<Self> {
        const USUAL: i32 = 0x2_0000;
        let text = |name| of(about, name).first().map(Value::word).unwrap_or_default().trim();
        let queue = text("printer-name");
        if queue.is_empty() {
            return None;
        }
        let mut papers: Vec<Kind> = Vec::new();
        for key in of(about, "media-supported").iter().map(Value::word) {
            if let Some(kind) = kind(key, papers.len()).filter(|kind| papers.iter().all(|known| known.number != kind.number && known.name != kind.name)) {
                papers.push(kind);
            }
        }
        if papers.is_empty() {
            papers = usual_papers();
        }
        let paper = papers.iter().find(|kind| kind.key == text("media-default")).unwrap_or(&papers[0]).number;
        let edge = |side: &str| {
            let least = of(about, &format!("media-{side}-margin-supported")).iter().filter_map(|value| if let Value::Number(edge) = value { Some(*edge) } else { None }).min();
            least.filter(|edge| (0..5000).contains(edge)).unwrap_or(635)
        };
        let name = Some(text("printer-info")).filter(|info| !info.is_empty()).unwrap_or(queue);
        let can = Abilities {
            name: name.into(),
            papers: papers.iter().map(|kind| (kind.number, kind.name.clone())).collect(),
            paper,
            colour: of(about, "color-supported").contains(&Value::Yes(true)),
            both_sides: of(about, "sides-supported").iter().any(|value| value.word().starts_with("two-sided")),
            makes: None,
        };
        let is_usual = of(about, "printer-type").iter().any(|value| matches!(value, Value::Number(kind) if kind & USUAL != 0));
        Some(Self { queue: Some(queue.into()), is_usual, papers, edges: ["left", "top", "right", "bottom"].map(edge), can })
    }

    fn for_files() -> Self {
        let papers = usual_papers();
        let can = Abilities { name: PDF.into(), papers: papers.iter().map(|kind| (kind.number, kind.name.clone())).collect(), paper: own_paper(), colour: true, both_sides: false, makes: Some("pdf") };
        Self { queue: None, is_usual: false, papers, edges: [0; 4], can }
    }

    fn kind(&self, choices: &Choices) -> &Kind {
        let wanted = choices.paper.unwrap_or(self.can.paper);
        self.papers.iter().find(|kind| kind.number == wanted).unwrap_or(&self.papers[0])
    }

    pub fn paper(&self, choices: &Choices, sideways: bool) -> Paper {
        let dots = |hundredths: i32| (hundredths as f32 * DOTS as f32 / 2540.0).round() as i32;
        let (w, h) = self.kind(choices).size;
        let [left, top, right, bottom] = self.edges.map(dots);
        let (w, h) = (dots(w), dots(h));
        // Turned to the left, what was on the right is at the top.
        let (whole, reach) = if sideways {
            ((h, w), RECT { left: top, top: right, right: h - bottom, bottom: w - left })
        } else {
            ((w, h), RECT { left, top, right: w - right, bottom: h - bottom })
        };
        Paper { whole, reach, dots: (DOTS, DOTS) }
    }

    pub fn is_file(&self) -> bool {
        self.queue.is_none()
    }

    /// Hands over the pages as a PDF.
    pub fn print(&self, pdf: &[u8], title: &str, choices: &Choices, sideways: bool) -> Result<(), String> {
        const PRINT_JOB: u16 = 2;
        let Some(queue) = &self.queue else { return Ok(()) };
        let path = format!("/printers/{}", escaped(queue));
        let about = [word(Sort::Address, "printer-uri", format!("ipp://localhost{path}")), word(Sort::Name, "job-name", title), word(Sort::Format, "document-format", "application/pdf")];
        let mut job = vec![
            (Sort::Number, "copies", vec![Value::Number(choices.copies.clamp(1, 999) as i32)]),
            word(Sort::Keyword, "multiple-document-handling", "separate-documents-collated-copies"),
            word(Sort::Keyword, "media", &*self.kind(choices).key),
            word(Sort::Keyword, "print-scaling", "none"),
        ];
        if self.can.both_sides {
            let sides = match (choices.both_sides, sideways) {
                (false, _) => "one-sided",
                (true, false) => "two-sided-long-edge",
                (true, true) => "two-sided-short-edge",
            };
            job.push(word(Sort::Keyword, "sides", sides));
        }
        if self.can.colour {
            job.push(word(Sort::Keyword, "print-color-mode", if choices.colour { "color" } else { "monochrome" }));
        }
        ask(PRINT_JOB, &path, &about, &job, pdf).map(|_| ())
    }
}

fn escaped(name: &str) -> String {
    name.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) { (byte as char).to_string() } else { format!("%{byte:02X}") }).collect()
}

/// Windows' number for it, what its key begins with, and its name.
const KNOWN: [(i16, &str, &str); 10] = [
    (9, "iso_a4_", "A4"), (1, "na_letter_", "Letter"), (5, "na_legal_", "Legal"), (8, "iso_a3_", "A3"), (11, "iso_a5_", "A5"), (3, "na_ledger_", "Tabloid"),
    (3, "na_tabloid_", "Tabloid"), (7, "na_executive_", "Executive"), (27, "iso_dl_", "Envelope DL"), (20, "na_number-10_", "Envelope 10"),
];

/// What a key such as `iso_a4_210x297mm` stands for. `others` is how many papers there are already.
fn kind(key: &str, others: usize) -> Option<Kind> {
    const OWN: i16 = 1000;
    let (place, shape) = key.split('_').enumerate().find(|(_, part)| part.starts_with(|c: char| c.is_ascii_digit()) && part.contains('x') && (part.contains("mm") || part.contains("in")))?;
    let (measure, unit, in_words) = if let Some((measure, _)) = shape.split_once("mm") { (measure, 100.0, "mm") } else { (shape.split_once("in")?.0, 2540.0, "in") };
    let (w, h) = measure.split_once('x')?;
    let (wide, high): (f32, f32) = (w.parse().ok()?, h.parse().ok()?);
    if key.starts_with("custom_m") || wide <= 0.0 || high <= 0.0 {
        return None;
    }
    let size = ((wide * unit).round() as i32, (high * unit).round() as i32);
    let known = KNOWN.iter().find(|(_, start, _)| key.starts_with(start));
    let name = known.map(|(.., name)| name.to_string()).unwrap_or_else(|| {
        let own = key.split('_').take(place).skip(1).collect::<Vec<_>>().join(" ").replace('-', " ");
        let mut letters = own.chars();
        let own: String = letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect();
        format!("{own} ({w} \u{D7} {h} {in_words})").trim_start().into()
    });
    Some(Kind { number: known.map_or(OWN + others as i16, |(number, ..)| *number), key: key.into(), name, size })
}

fn usual_papers() -> Vec<Kind> {
    ["iso_a4_210x297mm", "na_letter_8.5x11in", "na_legal_8.5x14in", "iso_a3_297x420mm", "iso_a5_148x210mm", "na_ledger_11x17in"].iter().enumerate().filter_map(|(i, key)| kind(key, i)).collect()
}

/// What paper people use where they say they are.
fn own_paper() -> i16 {
    let place = ["LC_ALL", "LC_PAPER", "LANG"].iter().filter_map(|name| std::env::var(name).ok()).find(|place| !place.is_empty()).unwrap_or_default();
    let is_letter = ["_US", "_CA", "_MX", "_PH", "_CO", "_VE", "_CL", "_GT", "_CR", "_PR"].iter().any(|land| place.contains(land));
    if is_letter { 1 } else { 9 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn papers_are_understood() {
        let of = |key| kind(key, 4).map(|kind| (kind.number, kind.name, kind.size));
        assert_eq!(of("iso_a4_210x297mm"), Some((9, "A4".into(), (21000, 29700))));
        assert_eq!(of("na_letter_8.5x11in"), Some((1, "Letter".into(), (21590, 27940))));
        assert_eq!(of("jis_b5_182x257mm"), Some((1004, "B5 (182 \u{D7} 257 mm)".into(), (18200, 25700))));
        assert_eq!(of("na_index-4x6_4x6in"), Some((1004, "Index 4x6 (4 \u{D7} 6 in)".into(), (10160, 15240))));
        assert!(of("custom_min_76.2x127mm").is_none() && of("custom_max_8.5x14in").is_none() && of("auto").is_none() && of("").is_none());
        assert_eq!(usual_papers().len(), 6);
    }

    #[test]
    fn a_printer_says_what_it_can() {
        let words = |all: &[&str]| all.iter().map(|word| Value::Word(word.to_string())).collect::<Vec<_>>();
        let about: About = vec![
            ("printer-name".into(), words(&["Office"])),
            ("printer-type".into(), vec![Value::Number(0x2_0004)]),
            ("media-supported".into(), words(&["na_letter_8.5x11in", "iso_a4_210x297mm", "iso_a4_210x297mm"])),
            ("media-default".into(), words(&["iso_a4_210x297mm"])),
            ("sides-supported".into(), words(&["one-sided", "two-sided-long-edge"])),
            ("media-left-margin-supported".into(), vec![Value::Number(423), Value::Number(1270)]),
        ];
        let printer = Printer::of(&about).unwrap();
        assert!(printer.is_usual && printer.can.both_sides && !printer.can.colour);
        assert_eq!((printer.can.name.as_str(), printer.can.paper, printer.can.papers.len(), printer.edges), ("Office", 9, 2, [423, 635, 635, 635]));
        let upright = printer.paper(&Choices::default(), false);
        assert_eq!((upright.whole, upright.reach.left), ((2480, 3508), 50));
        let sideways = printer.paper(&Choices::default(), true);
        assert_eq!((sideways.whole, sideways.reach.bottom), ((3508, 2480), 2430));
        assert!(Printer::of(&Vec::new()).is_none());
    }
}
