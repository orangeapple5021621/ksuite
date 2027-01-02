//! Single letters as pictures, for what puts them into a grid of its own.

use super::letters::{family, shop};
use cosmic_text::{fontdb, Attrs, Buffer, Metrics, Shaping, Style, SwashContent, Weight, Wrap};

#[derive(Clone, Copy)]
pub struct Face<'a> {
    pub family: &'a str,
    /// In real pixels.
    pub size: f32,
    pub weight: u16,
    pub is_slanted: bool,
}

/// What a font says about its letters, in real pixels. Everything is above or below the line that they stand on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct About {
    pub up: f32,
    pub down: f32,
    /// What it wants between two lines.
    pub gap: f32,
    /// How far a digit moves on.
    pub advance: f32,
    pub under: f32,
    pub strike: f32,
    pub line: f32,
}

pub enum Ink {
    Grey(Vec<u8>),
    /// With what is clear multiplied in.
    Coloured(Vec<u32>),
}

/// A drawn letter and where its corner lies, from the start of the text and the line that it stands on.
pub struct Piece {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub ink: Ink,
}

/// A font that letters come from, for as long as the program runs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Font(fontdb::ID);

/// One drawing of a font and where it stands, from the start of the text and up from the line that it stands on.
pub struct Letter {
    pub font: Font,
    pub number: u16,
    pub x: f32,
    pub y: f32,
    /// How far the next one is away.
    pub w: f32,
    /// The bytes of the text that it stands for.
    pub from: usize,
    pub to: usize,
}

/// A font as it lies on the disk. Everything is in thousandths of the size of its letters.
pub struct Source {
    pub bytes: Vec<u8>,
    pub index: u32,
    pub name: String,
    pub up: f32,
    pub down: f32,
    pub capital: f32,
    /// The left, lower, right and upper end of all letters together.
    pub bounds: [f32; 4],
    pub slant: f32,
    /// Its letters are drawn with the curves of PostScript.
    pub is_cubic: bool,
    /// It has outlines at all, and not only pictures.
    pub is_drawn: bool,
}

/// The names of all fonts. Those whose letters are equally wide come first, and are counted.
pub fn families() -> (Vec<String>, usize) {
    let mut even: Vec<String> = {
        let shop = shop();
        let is_even = |name: &str| ["Mono", "Code", "Console"].iter().any(|part| name.contains(part));
        let all = shop.fonts.db().faces().filter_map(|face| Some((face.families.first()?.0.clone(), face.monospaced)));
        all.filter(|(name, says_so)| *says_so || is_even(name)).map(|(name, _)| name).collect()
    };
    even.sort_by_key(|name| name.to_lowercase());
    even.dedup();
    let others: Vec<String> = super::letters::families().into_iter().filter(|name| !even.contains(name)).collect();
    let all_known: Vec<String> = super::letters::families();
    even.retain(|name| all_known.contains(name));
    let count = even.len();
    even.extend(others);
    (even, count)
}

fn laid<T>(text: &str, face: Face, look: impl FnOnce(&mut super::letters::Shop, &[cosmic_text::LayoutGlyph]) -> T) -> Option<T> {
    let slant = if face.is_slanted { Style::Italic } else { Style::Normal };
    let plain = Attrs::new().family(family(face.family)).weight(Weight(face.weight)).style(slant);
    let parts = super::letters::parts(text, &plain);
    let shop = &mut *shop();
    let size = face.size.max(1.0);
    let mut buffer = Buffer::new_empty(Metrics::new(size, size * 1.3));
    buffer.set_wrap(Wrap::None);
    buffer.set_size(None, None);
    buffer.set_rich_text(parts, &plain, Shaping::Advanced, None);
    buffer.shape_until_scroll(&mut shop.fonts, false);
    let run = buffer.layout_runs().next()?;
    Some(look(shop, run.glyphs))
}

/// Which letters a text becomes, in the order in which they are drawn.
pub fn set(text: &str, face: Face) -> Vec<Letter> {
    laid(text, face, |_, glyphs| {
        glyphs.iter().map(|glyph| Letter {
            font: Font(glyph.font_id),
            number: glyph.glyph_id,
            x: glyph.x + glyph.x_offset * glyph.font_size,
            y: glyph.y + glyph.y_offset * glyph.font_size,
            w: glyph.w,
            from: glyph.start,
            to: glyph.end,
        }).collect()
    }).unwrap_or_default()
}

pub fn source(font: Font) -> Option<Source> {
    shop().fonts.db().with_face_data(font.0, |bytes, index| {
        let face = ttf_parser::Face::parse(bytes, index).ok()?;
        let part = |units: i16| units as f32 * 1000.0 / face.units_per_em().max(1) as f32;
        let bounds = face.global_bounding_box();
        let name = face.names().into_iter().filter(|name| name.name_id == ttf_parser::name_id::POST_SCRIPT_NAME).find_map(|name| name.to_string());
        let (tables, is_cubic) = (face.tables(), face.tables().cff.is_some());
        Some(Source {
            index,
            name: name.unwrap_or_else(|| "Font".into()),
            up: part(face.ascender()),
            down: -part(face.descender()),
            capital: part(face.capital_height().unwrap_or_else(|| face.ascender())),
            bounds: [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max].map(part),
            slant: face.italic_angle(),
            is_cubic,
            is_drawn: is_cubic || tables.glyf.is_some(),
            bytes: bytes.to_vec(),
        })
    })?
}

pub fn about(face: Face) -> Option<About> {
    laid("0", face, |shop, glyphs| {
        let first = glyphs.first()?;
        let font = shop.fonts.get_font(first.font_id, first.font_weight)?;
        let own = font.metrics();
        let part = face.size / own.units_per_em.max(1) as f32;
        let (under, strike) = (own.underline, own.strikeout);
        Some(About {
            up: own.ascent * part,
            down: -own.descent * part,
            gap: own.leading * part,
            advance: first.w,
            under: under.map_or(face.size * 0.12, |own| -own.offset * part),
            strike: strike.map_or(-face.size * 0.3, |own| -own.offset * part),
            line: under.map_or(face.size * 0.06, |own| own.thickness * part),
        })
    })?
}

/// Draws a short text. `more` is added after every letter. Returns how wide it is as well.
pub fn draw(text: &str, face: Face, more: f32, (left, down): (f32, f32)) -> (f32, Vec<Piece>) {
    laid(text, face, |shop, glyphs| {
        let (mut wide, mut all) = (0f32, Vec::new());
        for glyph in glyphs {
            let before = text.get(..glyph.start).map_or(0, |text| text.chars().count()) as f32 * more;
            wide = wide.max(glyph.x + glyph.w + before + more);
            let at = glyph.physical((left + before, down), 1.0);
            let Some(picture) = shop.drawn.get_image_uncached(&mut shop.fonts, at.cache_key) else { continue };
            let (w, h) = (picture.placement.width as i32, picture.placement.height as i32);
            if w == 0 || h == 0 {
                continue;
            }
            let ink = match picture.content {
                SwashContent::Mask => Ink::Grey(picture.data),
                _ => Ink::Coloured(picture.data.chunks_exact(4).map(|p| {
                    let a = p[3] as u32;
                    [p[0], p[1], p[2]].iter().fold(a, |all, channel| all << 8 | (*channel as u32 * a + 127) / 255)
                }).collect()),
            };
            all.push(Piece { x: at.x + picture.placement.left, y: at.y - picture.placement.top, w, h, ink });
        }
        (wide, all)
    }).unwrap_or_default()
}
