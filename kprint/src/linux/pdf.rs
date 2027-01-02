//! Pages as a PDF. Its letters stay letters, and bring along only those parts of their fonts that are needed.
//! https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf

use crate::page::Paper;
use crate::work::Picture;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use kit::glyphs::{self, Font, Ink, Source};
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Content, Filter, Finish, Name, Rect, Ref, Str, TextStr};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use subsetter::{subset, GlyphRemapper};
use super::pages::Mark;

const ALL: SystemInfo = SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"Identity"), supplement: 0 };

/// A font and what was used of it. Its letters have new numbers.
struct Used {
    id: Ref,
    source: Source,
    numbers: GlyphRemapper,
    widths: BTreeMap<u16, f32>,
    texts: BTreeMap<u16, String>,
}

pub struct Pdf {
    out: pdf_writer::Pdf,
    last: i32,
    tree: Ref,
    pages: Vec<Ref>,
    paper: Paper,
    is_grey: bool,
    /// Nothing for those that are no outlines, whose letters become pictures.
    fonts: Vec<(Font, Option<Used>)>,
}

fn packed(bytes: &[u8]) -> Vec<u8> {
    let mut packer = ZlibEncoder::new(Vec::new(), Compression::new(5));
    packer.write_all(bytes).and_then(|()| packer.finish()).unwrap_or_default()
}

impl Pdf {
    pub fn new(paper: Paper, is_grey: bool) -> Self {
        Self { out: pdf_writer::Pdf::new(), last: 1, tree: Ref::new(1), pages: Vec::new(), paper, is_grey, fonts: Vec::new() }
    }

    fn next(&mut self) -> Ref {
        self.last += 1;
        Ref::new(self.last)
    }

    /// Dots across and down as points from the lower left corner.
    fn place(&self, x: f32, y: f32) -> (f32, f32) {
        (x * 72.0 / self.paper.dots.0 as f32, (self.paper.whole.1 as f32 - y) * 72.0 / self.paper.dots.1 as f32)
    }

    /// A colour as it is filled with, on printers without colours as grey.
    fn ink(&self, ink: u32) -> [f32; 3] {
        let parts = [16, 8, 0].map(|shift| (ink >> shift & 255) as f32 / 255.0);
        if self.is_grey { [parts[0] * 0.3 + parts[1] * 0.59 + parts[2] * 0.11; 3] } else { parts }
    }

    fn used(&mut self, font: Font) -> Option<usize> {
        let at = self.fonts.iter().position(|(own, _)| *own == font).unwrap_or_else(|| {
            let id = self.next();
            let source = glyphs::source(font).filter(|source| source.is_drawn && subset(&source.bytes, source.index, &GlyphRemapper::new()).is_ok());
            let used = source.map(|source| Used { id, source, numbers: GlyphRemapper::new(), widths: BTreeMap::new(), texts: BTreeMap::new() });
            self.fonts.push((font, used));
            self.fonts.len() - 1
        });
        self.fonts[at].1.is_some().then_some(at)
    }

    pub fn add(&mut self, marks: &[Mark]) {
        let (mut content, mut pictures, mut fonts) = (Content::new(), Vec::<Ref>::new(), Vec::<usize>::new());
        for mark in marks {
            match mark {
                Mark::Box { x, y, w, h, ink } => {
                    let ((left, high), (right, low), [r, g, b]) = (self.place(*x, *y), self.place(x + w, y + h), self.ink(*ink));
                    content.set_fill_rgb(r, g, b).rect(left, low, right - left, high - low).fill_nonzero();
                }
                Mark::Text(own) => {
                    let (text, size, x, y) = (&own.text, &own.size, own.x, own.y);
                    let letters = glyphs::set(text, own.face(1.0));
                    let [r, g, b] = self.ink(own.ink);
                    content.begin_text().set_fill_rgb(r, g, b);
                    let mut others = Vec::new();
                    for run in letters.chunk_by(|a, b| a.font == b.font && a.y == b.y) {
                        let Some(at) = self.used(run[0].font) else {
                            others.extend(run.iter().map(|letter| (letter.from..letter.to, letter.x)));
                            continue;
                        };
                        if !fonts.contains(&at) {
                            fonts.push(at);
                        }
                        let (left, low) = self.place(x + run[0].x, y - run[0].y);
                        let points = size * 72.0 / self.paper.dots.1 as f32;
                        content.set_font(Name(format!("F{at}").as_bytes()), points).set_text_matrix([1.0, 0.0, 0.0, 1.0, left, low]);
                        let Some(used) = self.fonts[at].1.as_mut() else { continue };
                        let mut show = content.show_positioned();
                        let mut items = show.items();
                        let (mut bytes, mut pen, mut before) = (Vec::new(), run[0].x, usize::MAX);
                        for letter in run {
                            let gap = letter.x - pen;
                            if gap.abs() > size * 0.002 {
                                if !bytes.is_empty() {
                                    items.show(Str(&bytes));
                                    bytes.clear();
                                }
                                items.adjust(-gap * 1000.0 / size);
                                pen = letter.x;
                            }
                            let number = used.numbers.remap(letter.number);
                            bytes.extend(number.to_be_bytes());
                            pen += *used.widths.entry(number).or_insert(letter.w * 1000.0 / size) * size / 1000.0;
                            // Of several drawings for the same letters only the first stands for them.
                            if letter.from != before {
                                used.texts.entry(number).or_insert_with(|| text[letter.from..letter.to].into());
                            }
                            before = letter.from;
                        }
                        items.show(Str(&bytes));
                    }
                    content.end_text();
                    for (part, left) in others {
                        for piece in glyphs::draw(&text[part], own.face(1.0), 0.0, (0.0, 0.0)).1 {
                            let px = match piece.ink {
                                Ink::Grey(strength) => strength.iter().map(|a| (255 - *a as u32) * 0x01_0101).collect(),
                                Ink::Coloured(own) => own.iter().map(|p| (p & 0xFF_FFFF) + (255 - (p >> 24)) * 0x01_0101).collect(),
                            };
                            pictures.push(self.picture(&Picture { w: piece.w, h: piece.h, px, inches: (0.0, 0.0) }));
                            let corner = (x + left + piece.x as f32, y + piece.y as f32);
                            self.put(&mut content, pictures.len() - 1, corner, (piece.w as f32, piece.h as f32));
                        }
                    }
                }
                Mark::Picture { file, picture, from, to } => {
                    let plain = if self.is_grey { None } else { jpeg(file, picture) };
                    pictures.push(match plain {
                        Some((bytes, is_grey)) => self.write(&bytes, Filter::DctDecode, (picture.w, picture.h), is_grey),
                        None => self.picture(picture),
                    });
                    let by = ((to.right - to.left) as f32 / (from.right - from.left) as f32, (to.bottom - to.top) as f32 / (from.bottom - from.top) as f32);
                    let (left, low) = self.place(to.left as f32, to.bottom as f32);
                    let (right, high) = self.place(to.right as f32, to.top as f32);
                    content.save_state().rect(left, low, right - left, high - low).clip_nonzero().end_path();
                    self.put(&mut content, pictures.len() - 1, (to.left as f32 - from.left as f32 * by.0, to.top as f32 - from.top as f32 * by.1), (picture.w as f32 * by.0, picture.h as f32 * by.1));
                    content.restore_state();
                }
            }
        }
        let (page, body) = (self.next(), self.next());
        let (w, h) = self.place(self.paper.whole.0 as f32, 0.0);
        self.out.stream(body, &packed(&content.finish())).filter(Filter::FlateDecode);
        let mut about = self.out.page(page);
        about.media_box(Rect::new(0.0, 0.0, w, h)).parent(self.tree).contents(body);
        let mut means = about.resources();
        let mut all = means.x_objects();
        pictures.iter().enumerate().for_each(|(i, id)| _ = all.pair(Name(format!("P{i}").as_bytes()), *id));
        all.finish();
        let mut all = means.fonts();
        for at in fonts {
            if let Some(used) = &self.fonts[at].1 {
                all.pair(Name(format!("F{at}").as_bytes()), used.id);
            }
        }
        all.finish();
        means.finish();
        about.finish();
        self.pages.push(page);
    }

    /// Draws the picture with this number, from its upper left corner.
    fn put(&self, content: &mut Content, number: usize, (x, y): (f32, f32), (w, h): (f32, f32)) {
        let (left, low) = self.place(x, y + h);
        let (right, high) = self.place(x + w, y);
        content.save_state().transform([right - left, 0.0, 0.0, high - low, left, low]).x_object(Name(format!("P{number}").as_bytes())).restore_state();
    }

    fn picture(&mut self, picture: &Picture) -> Ref {
        let parts = |p: &u32| [p >> 16 & 255, p >> 8 & 255, p & 255];
        let bytes: Vec<u8> = if self.is_grey {
            picture.px.iter().map(parts).map(|[r, g, b]| (r * 77 + g * 150 + b * 29 >> 8) as u8).collect()
        } else {
            picture.px.iter().flat_map(|p| parts(p).map(|part| part as u8)).collect()
        };
        self.write(&packed(&bytes), Filter::FlateDecode, (picture.w, picture.h), self.is_grey)
    }

    fn write(&mut self, bytes: &[u8], filter: Filter, (w, h): (i32, i32), is_grey: bool) -> Ref {
        let id = self.next();
        let mut out = self.out.image_xobject(id, bytes);
        out.filter(filter);
        out.width(w).height(h).bits_per_component(8);
        if is_grey { out.color_space().device_gray() } else { out.color_space().device_rgb() }
        id
    }

    pub fn finish(mut self, title: &str) -> Vec<u8> {
        let (catalog, about) = (self.next(), self.next());
        for used in std::mem::take(&mut self.fonts).into_iter().filter_map(|(_, used)| used) {
            self.embed(&used);
        }
        self.out.catalog(catalog).pages(self.tree);
        self.out.pages(self.tree).kids(self.pages.iter().copied()).count(self.pages.len() as i32);
        self.out.document_info(about).title(TextStr(title)).producer(TextStr("K Suite"));
        self.out.finish()
    }

    fn embed(&mut self, used: &Used) {
        let (cid, descriptor, file, texts) = (self.next(), self.next(), self.next(), self.next());
        let source = &used.source;
        // Readers keep the parts of a font from different files apart by six letters in front.
        let mark: String = (0..6).map(|i| (b'A' + (used.id.get() as usize * 7919 >> (i * 3)) as u8 % 26) as char).collect();
        let name: String = source.name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        let name = format!("{mark}+{name}");
        let name = Name(name.as_bytes());
        self.out.type0_font(used.id).base_font(name).encoding_predefined(Name(b"Identity-H")).descendant_font(cid).to_unicode(texts);
        let mut out = self.out.cid_font(cid);
        out.subtype(if source.is_cubic { CidFontType::Type0 } else { CidFontType::Type2 }).base_font(name).system_info(ALL).font_descriptor(descriptor).default_width(0.0);
        if !source.is_cubic {
            out.cid_to_gid_map_predefined(Name(b"Identity"));
        }
        let mut widths = out.widths();
        used.widths.iter().for_each(|(number, wide)| _ = widths.same(*number, *number, *wide));
        widths.finish();
        out.finish();
        let mut out = self.out.font_descriptor(descriptor);
        let [left, low, right, high] = source.bounds;
        out.name(name).flags(FontFlags::SYMBOLIC).bbox(Rect::new(left, low, right, high)).italic_angle(source.slant).ascent(source.up).descent(-source.down).cap_height(source.capital).stem_v(80.0);
        if source.is_cubic { out.font_file3(file) } else { out.font_file2(file) };
        out.finish();
        let part = subset(&source.bytes, source.index, &used.numbers).unwrap_or_default();
        if source.is_cubic {
            self.out.stream(file, &packed(table(&part, b"CFF ").unwrap_or(&part))).filter(Filter::FlateDecode).pair(Name(b"Subtype"), Name(b"CIDFontType0C"));
        } else {
            self.out.stream(file, &packed(&part)).filter(Filter::FlateDecode).pair(Name(b"Length1"), part.len() as i32);
        }
        let mut map = UnicodeCmap::new(Name(b"Custom"), ALL);
        used.texts.iter().for_each(|(number, text)| map.pair_with_multiple(*number, text.chars()));
        self.out.cmap(texts, &packed(&map.finish())).filter(Filter::FlateDecode);
    }
}

/// A part of a font file by its name.
fn table<'a>(font: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let count = u16::from_be_bytes(font.get(4..6)?.try_into().ok()?) as usize;
    let entry = font.get(12..12 + count * 16)?.chunks_exact(16).find(|entry| entry.starts_with(name))?;
    let number = |at: usize| u32::from_be_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
    font.get(number(8)..number(8) + number(12))
}

/// The bytes of a photo that can go into the file as they are, and whether it has no colours.
fn jpeg(file: &Path, picture: &Picture) -> Option<(Vec<u8>, bool)> {
    let bytes = std::fs::read(file).ok()?;
    let is_plain = bytes.starts_with(&[0xFF, 0xD8]) && kit::pictures::held(&bytes).is_none_or(|held| held == 1);
    let has_own_colours = bytes.windows(11).any(|part| part == b"ICC_PROFILE");
    if !is_plain || has_own_colours {
        return None;
    }
    let mut at = 2;
    loop {
        let &[0xFF, kind, high, low, ref rest @ ..] = bytes.get(at..)? else { return None };
        if let (0xC0..=0xC2, &[8, h1, h0, w1, w0, parts, ..]) = (kind, rest) {
            let size = (u16::from_be_bytes([w1, w0]) as i32, u16::from_be_bytes([h1, h0]) as i32);
            return (size == (picture.w, picture.h) && [1, 3].contains(&parts)).then_some((bytes, parts == 1));
        }
        at += 2 + u16::from_be_bytes([high, low]) as usize;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::pages::Text;
    use windows::Win32::Foundation::RECT;

    const A4: Paper = Paper { whole: (2480, 3508), reach: RECT { left: 0, top: 0, right: 2480, bottom: 3508 }, dots: (300, 300) };

    /// What a program that reads PDFs says to it, if there is one.
    fn told(program: &str, words: &[&str], pdf: &[u8]) -> Option<String> {
        let file = std::env::temp_dir().join(format!("kprint {program} {}.pdf", std::process::id()));
        std::fs::write(&file, pdf).unwrap();
        let said = std::process::Command::new(program).arg(&file).args(words).output().ok();
        std::fs::remove_file(file).unwrap();
        let said = said?;
        assert!(said.status.success() && said.stderr.is_empty(), "{}", String::from_utf8_lossy(&said.stderr));
        Some(String::from_utf8_lossy(&said.stdout).into_owned())
    }

    fn line(text: &str, font: &str, y: f32) -> Mark {
        Mark::Text(Text { text: text.into(), font: font.into(), size: 42.0, weight: 400, is_slanted: false, x: 225.0, y, ink: 0 })
    }

    #[test]
    fn letters_can_be_read_again() {
        let mut pdf = Pdf::new(A4, false);
        let lines = ["An office, flawless: 3 \u{D7} 4 = 12 \u{20AC}", "Gr\u{FC}\u{DF}e an \u{17B}\u{F3}\u{142}w, \u{41C}\u{438}\u{440}, \u{395}\u{3BB}\u{3BB}\u{3AC}\u{3B4}\u{3B1}"];
        pdf.add(&[line(lines[0], kit::text::usual_font(), 300.0), line(lines[1], kit::text::fixed_font(), 400.0)]);
        pdf.add(&[line("The second page", kit::text::usual_font(), 300.0)]);
        let bytes = pdf.finish("A title");
        assert!(bytes.starts_with(b"%PDF-1.") && bytes.len() < 200_000, "only parts of the fonts: {}", bytes.len());
        if let Some(text) = told("pdftotext", &["-layout", "-"], &bytes) {
            assert!(lines.iter().all(|line| text.contains(line)) && text.contains("\u{C}") && text.contains("The second page"), "{text}");
        }
        if let Some(about) = told("pdfinfo", &[], &bytes) {
            assert!(about.contains("A title") && about.contains("Pages:           2") && about.contains("A4"), "{about}");
        }
    }

    #[test]
    fn pictures_and_signs_are_in_it() {
        let px = (0..40 * 20).map(|i| 0xFF00_0000 | i * 977).collect();
        let (file, picture) = (std::path::PathBuf::from("/not there.png"), Picture { w: 40, h: 20, px, inches: (1.0, 0.5) });
        let (from, to) = (RECT { left: 10, top: 0, right: 30, bottom: 20 }, RECT { left: 100, top: 100, right: 700, bottom: 700 });
        for is_grey in [false, true] {
            let mut pdf = Pdf::new(A4, is_grey);
            let picture = Picture { px: picture.px.clone(), ..picture };
            pdf.add(&[Mark::Picture { file: file.clone(), picture, from, to }, Mark::Box { x: 10.0, y: 900.0, w: 2000.0, h: 4.0, ink: 0xCC3311 }, line("Good \u{1F44D} work", kit::text::usual_font(), 900.0)]);
            if let Some(text) = told("pdftotext", &["-"], &pdf.finish("")) {
                assert!(text.contains("Good"), "{text}");
            }
        }
    }
}
