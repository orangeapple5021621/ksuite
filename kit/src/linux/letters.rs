//! Letters from the fonts of the system, put in order by cosmic-text.

use super::fonts::Borrowed;
use crate::text::{Cut, Mask, Style, HEADLINES, ICONS, LETTERS, PAD};
use cosmic_text::fontdb::{FaceInfo, Language, Source};
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Stretch, SwashCache, SwashContent, Weight, Wrap};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

const SYMBOLS: &[u8] = include_bytes!("icons.ttf");
const SYMBOLS_NAME: &str = "KSuite Icons";
/// The first of them that is there is what the suite is written in.
const PLAIN: [&str; 12] = ["Inter", "Inter Variable", "Adwaita Sans", "Ubuntu", "Ubuntu Sans", "Noto Sans", "Cantarell", "Roboto", "Open Sans", "Source Sans 3", "DejaVu Sans", "Liberation Sans"];
const FIXED: [&str; 10] = ["Cascadia Mono", "JetBrains Mono", "Adwaita Mono", "Ubuntu Mono", "Ubuntu Sans Mono", "Noto Sans Mono", "Hack", "Source Code Pro", "DejaVu Sans Mono", "Liberation Mono"];
/// How high a line is for letters of a size, on its own and among many.
pub(super) const LINE: f32 = 1.33;
const EVEN_LINE: f32 = 1.5;

pub(super) struct Shop {
    pub fonts: FontSystem,
    pub drawn: SwashCache,
}

/// Looking through all fonts takes a while, so every text of a program uses the same ones.
pub(super) fn shop() -> MutexGuard<'static, Shop> {
    static SHOP: OnceLock<Mutex<Shop>> = OnceLock::new();
    let shop = SHOP.get_or_init(|| {
        let mut fonts = FontSystem::new();
        fonts.db_mut().load_font_source(Source::Binary(Arc::new(SYMBOLS)));
        Mutex::new(Shop { fonts, drawn: SwashCache::new() })
    });
    shop.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The names of all fonts, in the order of the alphabet.
pub fn families() -> Vec<String> {
    let shop = shop();
    let names = shop.fonts.db().faces().filter_map(|face| Some(face.families.first()?.0.clone()));
    let mut all: Vec<String> = names.filter(|name| name != SYMBOLS_NAME).collect();
    all.sort_by_key(|name| name.to_lowercase());
    all.dedup();
    all
}

fn first_of(wanted: &[&'static str]) -> Option<&'static str> {
    let all = families();
    wanted.iter().copied().find(|name| all.iter().any(|own| own == name))
}

/// The font with letters of one width.
pub fn fixed_font() -> &'static str {
    static FONT: OnceLock<&str> = OnceLock::new();
    FONT.get_or_init(|| first_of(&FIXED).unwrap_or("monospace"))
}

/// The font that text has when nobody chose one.
pub fn usual_font() -> &'static str {
    plain_font().unwrap_or("sans-serif")
}

fn plain_font() -> Option<&'static str> {
    static FONT: OnceLock<Option<&str>> = OnceLock::new();
    *FONT.get_or_init(|| first_of(&PLAIN))
}

pub(super) fn family(name: &str) -> Family<'_> {
    match name {
        ICONS => Family::Name(SYMBOLS_NAME),
        LETTERS | HEADLINES => plain_font().map_or(Family::SansSerif, Family::Name),
        "monospace" => Family::Monospace,
        "sans-serif" => Family::SansSerif,
        _ => Family::Name(name),
    }
}

/// The widths that Windows counts from 1 to 9.
fn stretch(count: u8) -> Stretch {
    use Stretch::*;
    [UltraCondensed, ExtraCondensed, Condensed, SemiCondensed, Normal, SemiExpanded, Expanded, ExtraExpanded, UltraExpanded][(count as usize).clamp(1, 9) - 1]
}

/// The font with coloured pictures for signs, if there is one.
fn pictures_font() -> Option<&'static str> {
    static FONT: OnceLock<Option<&str>> = OnceLock::new();
    *FONT.get_or_init(|| first_of(&["Noto Color Emoji", "Twemoji", "Twitter Color Emoji", "JoyPixels", "Blobmoji", "OpenMoji Color", "OpenMoji"]))
}

/// Signs that are pictures without having to ask for it.
fn is_picture(c: char) -> bool {
    const FEW: [u32; 50] = [
        0x231A, 0x231B, 0x23E9, 0x23EA, 0x23EB, 0x23EC, 0x23F0, 0x23F3, 0x25FD, 0x25FE, 0x2614, 0x2615, 0x267F, 0x2693, 0x26A1, 0x26AA, 0x26AB, 0x26BD, 0x26BE, 0x26C4, 0x26C5, 0x26CE, 0x26D4, 0x26EA, 0x26F2,
        0x26F3, 0x26F5, 0x26FA, 0x26FD, 0x2705, 0x270A, 0x270B, 0x2728, 0x274C, 0x274E, 0x2753, 0x2754, 0x2755, 0x2757, 0x2795, 0x2796, 0x2797, 0x27B0, 0x27BF, 0x2B1B, 0x2B1C, 0x2B50, 0x2B55, 0x1F004, 0x1F0CF,
    ];
    matches!(c as u32, 0x2648..=0x2653 | 0x1F18E..=0x1FAFF) || FEW.binary_search(&(c as u32)).is_ok()
}

/// The parts of a text and the look of each: pictures come from their own font, which others often have poor copies of.
pub(super) fn parts<'a>(text: &'a str, look: &Attrs<'a>) -> Vec<(&'a str, Attrs<'a>)> {
    const AS_PICTURE: char = '\u{FE0F}';
    const JOINED: char = '\u{200D}';
    let (mut ends, mut was_picture) = (Vec::<(usize, bool)>::new(), false);
    let mut rest = text.char_indices().peekable();
    while let Some((at, c)) = rest.next() {
        let next = rest.peek().map(|(_, next)| *next);
        let is_part = was_picture && matches!(c, AS_PICTURE | JOINED);
        let is_picture = is_part || is_picture(c) || next == Some(AS_PICTURE);
        if is_picture != was_picture || ends.is_empty() {
            ends.push((at, is_picture));
            was_picture = is_picture;
        }
    }
    let font = if ends.iter().any(|(_, is_picture)| *is_picture) { pictures_font() } else { None };
    let Some(font) = font else { return vec![(text, look.clone())] };
    let end = |i: usize| ends.get(i + 1).map_or(text.len(), |(at, _)| *at);
    ends.iter().enumerate().map(|(i, (at, is_picture))| {
        let look = if *is_picture { look.clone().family(Family::Name(font)) } else { look.clone() };
        (&text[*at..end(i)], look)
    }).collect()
}

fn line_height(style: Style) -> f32 {
    (style.size() * if style.even { EVEN_LINE } else { LINE }).max(1.0)
}

/// Sets `text`, in lines of at most `width` real pixels if there is one.
fn laid<T>(text: &str, style: Style, width: Option<f32>, look: impl FnOnce(&mut Shop, &Buffer) -> T) -> T {
    // Finding them looks into the shop as well.
    let family = family(style.family);
    let slant = if style.slanted { cosmic_text::Style::Italic } else { cosmic_text::Style::Normal };
    let look_of = Attrs::new().family(family).weight(Weight(style.weight)).style(slant).stretch(stretch(style.stretch));
    let parts = parts(text, &look_of);
    let shop = &mut *shop();
    let mut buffer = Buffer::new_empty(Metrics::new(style.size().max(0.1), line_height(style)));
    buffer.set_wrap(if width.is_some() { Wrap::WordOrGlyph } else { Wrap::None });
    buffer.set_size(width, None);
    buffer.set_rich_text(parts, &look_of, Shaping::Advanced, None);
    buffer.shape_until_scroll(&mut shop.fonts, false);
    look(shop, &buffer)
}

/// Line ends as spaces, which take as many bytes.
fn in_one_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

pub(crate) struct Letters;

impl Letters {
    pub fn new() -> Self {
        Self
    }

    /// The fonts of the file are known by this name from then on.
    pub fn borrow(&mut self, family: &'static str, font: &Borrowed) {
        let mut shop = shop();
        font.infos.iter().for_each(|info| {
            let families = vec![(family.to_string(), Language::English_UnitedStates)];
            shop.fonts.db_mut().push_face_info(FaceInfo { families, ..info.clone() });
        });
    }

    /// Where each line starts when `text` may be `width` real pixels wide.
    pub fn broken(&mut self, text: &str, style: Style, width: f32) -> Result<Vec<u32>, ()> {
        let ends = text.match_indices('\n').map(|(at, _)| at as u32 + 1);
        let parts: Vec<u32> = [0].into_iter().chain(ends).collect();
        let starts = laid(text, style, Some(width), |_, buffer| {
            let start = |run: cosmic_text::LayoutRun| parts.get(run.line_i).copied().unwrap_or(0) + run.glyphs.iter().map(|glyph| glyph.start).min().unwrap_or(0) as u32;
            buffer.layout_runs().map(start).collect::<Vec<_>>()
        });
        Ok(if starts.is_empty() { vec![0] } else { starts })
    }

    pub fn measure(&mut self, text: &str, style: Style, scale: f32) -> Result<Vec<Cut>, ()> {
        let mut parts: Vec<(usize, usize, f32)> = laid(&in_one_line(text), style, None, |_, buffer| {
            buffer.layout_runs().flat_map(|run| run.glyphs.iter().map(|glyph| (glyph.start, glyph.end, glyph.w))).collect()
        });
        parts.sort_by_key(|part| part.0);
        let (mut cuts, mut width) = (vec![(0, 0.0)], 0.0);
        for (start, end, wide) in parts {
            width += wide;
            match cuts.last_mut() {
                // One more drawing for what is already counted, such as an accent.
                Some(last) if start < last.0 => *last = (last.0.max(end), width / scale),
                _ => cuts.push((end, width / scale)),
            }
        }
        if cuts.last().is_some_and(|last| last.0 < text.len()) {
            cuts.push((text.len(), width / scale));
        }
        Ok(cuts)
    }

    pub fn rasterise(&mut self, text: &str, style: Style) -> Result<Mask, ()> {
        let mask = laid(&in_one_line(text), style, None, |shop, buffer| {
            let advance: f32 = buffer.layout_runs().flat_map(|run| run.glyphs.iter().map(|glyph| glyph.w)).sum();
            let (w, h) = (advance.ceil() as i32 + PAD * 2, line_height(style).ceil() as i32 + PAD * 2);
            let mut mask = Mask { w, h, pad: PAD, advance, a: vec![0; (w * h) as usize] };
            for run in buffer.layout_runs() {
                let down = PAD as f32 + run.line_y.round();
                for glyph in run.glyphs {
                    let at = glyph.physical((PAD as f32, down), 1.0);
                    if let Some(picture) = shop.drawn.get_image_uncached(&mut shop.fonts, at.cache_key) {
                        add(&mut mask, &picture, at.x + picture.placement.left, at.y - picture.placement.top);
                    }
                }
            }
            mask
        });
        Ok(mask)
    }
}

/// How strong a pixel of a coloured picture is when there is only one colour: dark parts stay, light ones fade.
fn strength(pixel: &[u8]) -> u8 {
    let light = (pixel[0] as u32 * 3 + pixel[1] as u32 * 6 + pixel[2] as u32) / 10;
    (pixel[3] as u32 * (340 - light) / 340) as u8
}

fn add(mask: &mut Mask, picture: &cosmic_text::SwashImage, left: i32, top: i32) {
    let wide = picture.placement.width as usize;
    if wide == 0 {
        return;
    }
    let step = if picture.content == SwashContent::Mask { 1 } else { 4 };
    for (line, y) in picture.data.chunks_exact(wide * step).zip(top..).filter(|(_, y)| (0..mask.h).contains(y)) {
        for (pixel, x) in line.chunks_exact(step).zip(left..).filter(|(_, x)| (0..mask.w).contains(x)) {
            let cell = &mut mask.a[(y * mask.w + x) as usize];
            *cell = (*cell).max(if step == 1 { pixel[0] } else { strength(pixel) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_have_a_font_of_their_own() {
        let plain = Attrs::new();
        let cut = |text: &'static str| parts(text, &plain).into_iter().map(|(text, _)| text).collect::<Vec<_>>();
        if pictures_font().is_some() {
            assert_eq!(cut("a 👍🏽 b"), ["a ", "👍🏽", " b"]);
            assert_eq!(cut("👩\u{200D}💻❤\u{FE0F}x❤"), ["👩\u{200D}💻❤\u{FE0F}", "x❤"]);
        }
        assert_eq!((cut("plain"), cut("")), (vec!["plain"], vec![""]));
    }
}
