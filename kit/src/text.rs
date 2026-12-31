//! DirectWrite text turned into cached coverage masks.

use crate::canvas::{Canvas, Color, Rect};
use crate::fonts::{Borrowed, Face};
use crate::scale;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;
use windows::core::*;
use windows::Win32::Foundation::{E_NOTIMPL, RECT};
use windows::Win32::Graphics::DirectWrite::*;

/// Room around a mask for glyphs that lean outside their box.
const PAD: i32 = 3;
const CACHE_LIMIT: usize = 600;
/// Bytes of masks and cuts that are kept, for texts that are very long.
const CACHE_BYTES: usize = 24 << 20;

const LETTERS: &str = "Segoe UI Variable Text";
const HEADLINES: &str = "Segoe UI Variable Display";
const ICONS: &str = "Segoe Fluent Icons";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Style {
    family: &'static str,
    tenths: u16,
    weight: u16,
    /// Every line is equally high, whatever letters it has.
    even: bool,
    slanted: bool,
    /// How wide the letters are, from 1 over 5, as usual, to 9.
    stretch: u8,
    /// How large it really is, in percent.
    grown: u16,
    /// Only the soft edge around the letters.
    halo: bool,
}

impl Style {
    pub const fn ui(size: f32, weight: u16) -> Self {
        let family = if size >= 20.0 { HEADLINES } else { LETTERS };
        Self { weight, ..Self::family(family, size) }
    }

    pub const fn icon(size: f32) -> Self {
        Self::family(ICONS, size)
    }

    pub const fn family(family: &'static str, size: f32) -> Self {
        Self { family, tenths: (size * 10.0) as u16, weight: 400, even: false, slanted: false, stretch: 5, grown: 100, halo: false }
    }

    /// For text of many lines.
    pub const fn lines(family: &'static str, size: f32) -> Self {
        Self { even: true, ..Self::family(family, size) }
    }

    /// One face of a family.
    pub fn of(family: &'static str, face: &Face, size: f32) -> Self {
        Self { weight: face.weight, stretch: face.stretch, slanted: face.is_slanted, ..Self::family(family, size) }
    }

    pub const fn slanted(self) -> Self {
        Self { slanted: true, ..self }
    }

    fn at(self, scale: f32) -> Self {
        Self { grown: (scale * 100.0).round() as u16, ..self }
    }

    /// The size of the letters in real pixels.
    fn size(self) -> f32 {
        self.tenths as f32 / 10.0 * (self.grown as f32 / 100.0)
    }
}

/// The font with letters of one width. Not every Windows has the newer one.
pub fn fixed_font() -> &'static str {
    static FONT: OnceLock<&str> = OnceLock::new();
    FONT.get_or_init(|| if has("CascadiaMono.ttf") { "Cascadia Mono" } else { "Consolas" })
}

fn has(file: &str) -> bool {
    std::env::var_os("windir").is_some_and(|windows| Path::new(&windows).join("Fonts").join(file).exists())
}

/// The family itself, or what Windows 10 has in its place.
fn at_hand(family: &'static str) -> &'static str {
    static HAS_NEW: OnceLock<[bool; 2]> = OnceLock::new();
    let [letters, icons] = *HAS_NEW.get_or_init(|| ["SegUIVar.ttf", "SegoeIcons.ttf"].map(has));
    match family {
        LETTERS | HEADLINES if !letters => "Segoe UI",
        ICONS if !icons => "Segoe MDL2 Assets",
        _ => family,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

/// In real pixels.
#[derive(Default)]
struct Mask {
    w: i32,
    h: i32,
    /// Room around the letters.
    pad: i32,
    advance: f32,
    a: Vec<u8>,
}

impl Mask {
    /// The letters blurred and made strong again: solid close to them, and gone a little farther out.
    fn halo(&self, size: f32) -> Self {
        const PASSES: i32 = 3;
        if self.a.is_empty() {
            return Self::default();
        }
        let reach = (size * 0.11 + 1.6).round() as i32;
        let more = reach * PASSES;
        let (w, h) = (self.w + more * 2, self.h + more * 2);
        let mut a = vec![0; (w * h) as usize];
        for (line, y) in self.a.chunks_exact(self.w as usize).zip(more..) {
            a[(y * w + more) as usize..][..line.len()].copy_from_slice(line);
        }
        for _ in 0..PASSES {
            blur(&mut a, (h, w), (w, 1), reach);
            blur(&mut a, (w, h), (1, w), reach);
        }
        // A thin line gets weaker by as much as it was spread.
        let stronger = (reach * 5) as u32;
        a.iter_mut().for_each(|a| *a = (*a as u32 * stronger / 2).min(255) as u8);
        Self { w, h, pad: self.pad + more, advance: self.advance, a }
    }
}

/// Gives every value the average of those up to `reach` away along lines of `long` values that are `step` apart.
fn blur(a: &mut [u8], (lines, long): (i32, i32), (next, step): (i32, i32), reach: i32) {
    let mut before = vec![0; long as usize];
    for line in 0..lines {
        let at = |i: i32| (line * next + i * step) as usize;
        before.iter_mut().zip(0..).for_each(|(kept, i)| *kept = a[at(i)] as i32);
        let value = |i: i32| before.get(i as usize).copied().unwrap_or(0);
        let mut sum: i32 = (0..reach).map(value).sum();
        for i in 0..long {
            sum += value(i + reach) - if i > reach { value(i - reach - 1) } else { 0 };
            a[at(i)] = (sum / (reach * 2 + 1)) as u8;
        }
    }
}

/// What was worked out for a text once and is needed again with the next frame.
struct Known<T> {
    texts: HashMap<Style, HashMap<Box<str>, Rc<T>>>,
    count: usize,
    bytes: usize,
}

impl<T> Known<T> {
    fn new() -> Self {
        Self { texts: HashMap::new(), count: 0, bytes: 0 }
    }

    fn get(&self, text: &str, style: Style) -> Option<Rc<T>> {
        self.texts.get(&style)?.get(text).cloned()
    }

    fn keep(&mut self, text: &str, style: Style, value: T, bytes: usize) -> Rc<T> {
        if self.count >= CACHE_LIMIT || self.bytes >= CACHE_BYTES {
            *self = Self::new();
        }
        self.count += 1;
        self.bytes += bytes;
        let value = Rc::new(value);
        self.texts.entry(style).or_default().insert(text.into(), value.clone());
        value
    }
}

/// A place where a text can be cut, in bytes, and the width up to there.
pub type Cut = (usize, f32);

/// The names of all fonts, in the order of the alphabet.
pub fn families() -> Vec<String> {
    let list = || unsafe {
        let mut all = None;
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        factory.GetSystemFontCollection(&mut all, false)?;
        let all: IDWriteFontCollection = all.ok_or(Error::from(E_NOTIMPL))?;
        let name = |i| {
            let names = all.GetFontFamily(i)?.GetFamilyNames()?;
            let (mut index, mut exists) = (0, BOOL(0));
            let _ = names.FindLocaleName(w!("en-us"), &mut index, &mut exists);
            let index = if exists.as_bool() { index } else { 0 };
            let mut name = vec![0; names.GetStringLength(index)? as usize + 1];
            names.GetString(index, &mut name)?;
            Result::Ok(String::from_utf16_lossy(&name[..name.len() - 1]))
        };
        Result::Ok((0..all.GetFontFamilyCount()).filter_map(|i| name(i).ok()).collect::<Vec<_>>())
    };
    let mut all = list().unwrap_or_default();
    all.sort_by_key(|name| name.to_lowercase());
    all.dedup();
    all
}

pub struct Text {
    factory: IDWriteFactory2,
    formats: HashMap<Style, IDWriteTextFormat>,
    masks: Known<Mask>,
    cuts: Known<Vec<Cut>>,
    /// A font from a file, and the name it has here.
    borrowed: Option<(&'static str, IDWriteFontCollection)>,
}

impl Text {
    pub fn new() -> Self {
        Self {
            factory: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED) }.expect("DirectWrite"),
            formats: HashMap::new(),
            masks: Known::new(),
            cuts: Known::new(),
            borrowed: None,
        }
    }

    /// Lets a style ask for the font of a file, by the name that is returned.
    pub fn borrow(&mut self, font: &Borrowed) -> &'static str {
        // A window shows one or a few fonts in its life, so their names may stay.
        let family = Box::leak(font.family.clone().into_boxed_str());
        self.borrowed = Some((family, font.collection.clone()));
        (self.formats, self.masks, self.cuts) = (HashMap::new(), Known::new(), Known::new());
        family
    }

    fn layout(&mut self, text: &str, style: Style) -> Result<IDWriteTextLayout> {
        let format = match self.formats.get(&style) {
            Some(format) => format.clone(),
            None => unsafe {
                let format = self.factory.CreateTextFormat(
                    &HSTRING::from(at_hand(style.family)),
                    self.borrowed.as_ref().filter(|(family, _)| *family == style.family).map(|(_, collection)| collection),
                    DWRITE_FONT_WEIGHT(style.weight as i32),
                    if style.slanted { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL },
                    DWRITE_FONT_STRETCH(style.stretch as i32),
                    style.size(),
                    w!("en-us"),
                )?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                if style.even {
                    let size = style.size();
                    format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * 1.5, size * 1.1)?;
                }
                self.formats.insert(style, format.clone());
                format
            },
        };
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe { self.factory.CreateTextLayout(&text, &format, 1e5, 1e5) }
    }

    fn mask(&mut self, text: &str, style: Style) -> Rc<Mask> {
        if let Some(mask) = self.masks.get(text, style) {
            return mask;
        }
        let mask = if style.halo { self.mask(text, Style { halo: false, ..style }).halo(style.size()) } else { self.rasterise(text, style).unwrap_or_default() };
        let bytes = mask.a.len();
        self.masks.keep(text, style, mask, bytes)
    }

    /// Everywhere `text` can be cut without breaking a character, from its start to its end.
    pub fn cuts(&mut self, text: &str, style: Style) -> Rc<Vec<Cut>> {
        let style = style.at(scale::now());
        if let Some(cuts) = self.cuts.get(text, style) {
            return cuts;
        }
        let cuts = self.measure(text, style).unwrap_or_else(|_| vec![(0, 0.0)]);
        let bytes = cuts.len() * size_of::<Cut>();
        self.cuts.keep(text, style, cuts, bytes)
    }

    /// Where each line starts, in bytes, when `text` is broken between words to fit `width`.
    pub fn rows(&mut self, text: &str, style: Style, width: f32) -> Vec<u32> {
        self.broken(text, style, width).unwrap_or_else(|_| vec![0])
    }

    fn broken(&mut self, text: &str, style: Style, width: f32) -> Result<Vec<u32>> {
        let scale = scale::now();
        let layout = self.layout(text, style.at(scale))?;
        let mut lines = Vec::new();
        let mut count = 0;
        unsafe {
            layout.SetMaxWidth(width * scale)?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            let _ = layout.GetLineMetrics(None, &mut count);
            lines.resize(count as usize, DWRITE_LINE_METRICS::default());
            layout.GetLineMetrics(Some(&mut lines), &mut count)?;
        }
        let (mut starts, mut chars, mut at) = (vec![0], text.chars(), 0);
        for line in lines.iter().take(lines.len().saturating_sub(1)) {
            let mut units = line.length as usize;
            while units > 0 {
                let Some(c) = chars.next() else { break };
                units = units.saturating_sub(c.len_utf16());
                at += c.len_utf8() as u32;
            }
            starts.push(at);
        }
        Ok(starts)
    }

    fn measure(&mut self, text: &str, style: Style) -> Result<Vec<Cut>> {
        let (layout, scale) = (self.layout(text, style)?, scale::now());
        let mut clusters = vec![DWRITE_CLUSTER_METRICS::default(); text.encode_utf16().count()];
        let mut count = 0;
        if !clusters.is_empty() {
            unsafe { layout.GetClusterMetrics(Some(&mut clusters), &mut count)? };
        }
        let mut cuts = vec![(0, 0.0)];
        let mut chars = text.chars();
        let (mut bytes, mut width) = (0, 0.0);
        for cluster in &clusters[..count as usize] {
            let mut units = cluster.length as usize;
            while units > 0 {
                let Some(c) = chars.next() else { break };
                units = units.saturating_sub(c.len_utf16());
                bytes += c.len_utf8();
            }
            width += cluster.width;
            cuts.push((bytes, width / scale));
        }
        Ok(cuts)
    }

    fn rasterise(&mut self, text: &str, style: Style) -> Result<Mask> {
        let layout = self.layout(text, style)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics)? };
        let w = metrics.widthIncludingTrailingWhitespace.ceil() as i32 + PAD * 2;
        let h = metrics.height.ceil() as i32 + PAD * 2;
        let raster = ComObject::new(Raster {
            factory: self.factory.clone(),
            mask: RefCell::new(Mask {
                w,
                h,
                pad: PAD,
                advance: metrics.widthIncludingTrailingWhitespace,
                a: vec![0; (w * h) as usize],
            }),
        });
        let renderer: IDWriteTextRenderer = raster.to_interface();
        unsafe { layout.Draw(None, &renderer, PAD as f32, PAD as f32)? };
        let mask = raster.mask.take();
        Ok(mask)
    }

    pub fn width(&mut self, text: &str, style: Style) -> f32 {
        let scale = scale::now();
        self.mask(text, style.at(scale)).advance / scale
    }

    /// Draws one line centred on `y` and returns its width.
    pub fn draw(&mut self, c: &mut Canvas, text: &str, style: Style, (x, y): (f32, f32), align: Align, color: Color) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let mask = self.mask(text, style.at(c.scale));
        let (x, y) = (x * c.scale, y * c.scale);
        let left = match align {
            Align::Left => x,
            Align::Centre => x - mask.advance / 2.0,
            Align::Right => x - mask.advance,
        };
        c.mask(&mask.a, mask.w, left.round() as i32 - mask.pad, (y - mask.h as f32 / 2.0).round() as i32, color);
        mask.advance / c.scale
    }

    /// Draws a soft edge for a line that `draw` puts in the same place, so that it can be read on any background.
    pub fn draw_halo(&mut self, c: &mut Canvas, text: &str, style: Style, at: (f32, f32), align: Align, color: Color) {
        self.draw(c, text, Style { halo: true, ..style }, at, align, color);
    }

    /// Draws one line grown by `zoom` around its left end, smoothly at any size.
    pub fn draw_zoomed(&mut self, c: &mut Canvas, text: &str, style: Style, (x, y): (f32, f32), zoom: f32, align: Align, color: Color) {
        if text.is_empty() {
            return;
        }
        // Twice the size gives clean edges both when shrinking and when growing.
        let mask = self.mask(text, Style { tenths: style.tenths * 2, ..style }.at(c.scale));
        let (x, y) = (x * c.scale, y * c.scale);
        let half = zoom / 2.0;
        let left = match align {
            Align::Left => x,
            Align::Centre => x - mask.advance * half / 2.0,
            Align::Right => x - mask.advance * half,
        };
        let area = Rect::new(left - PAD as f32 * half, y - mask.h as f32 * half / 2.0, mask.w as f32 * half, mask.h as f32 * half);
        c.mask_stretched(&mask.a, mask.w, area, color);
    }

    /// Like `draw`, but shortens the text with an ellipsis to fit `width`.
    pub fn draw_fit(&mut self, c: &mut Canvas, text: &str, style: Style, at: (f32, f32), width: f32, color: Color) -> f32 {
        let short = self.fit(text, style, width);
        self.draw(c, &short, style, at, Align::Left, color)
    }

    pub fn fit(&mut self, text: &str, style: Style, width: f32) -> String {
        if self.cuts(text, style).last().is_none_or(|(_, whole)| *whole <= width) {
            return text.to_string();
        }
        format!("{}…", text[..self.prefix(text, "…", style, width)].trim_end())
    }

    /// The text in lines of that width, `most` of them at the most.
    pub fn in_lines(&mut self, text: &str, style: Style, width: f32, most: usize) -> Vec<String> {
        if text.is_empty() || self.width(text, style) <= width {
            return vec![text.into()];
        }
        let starts: Vec<usize> = self.rows(text, style, width).into_iter().map(|start| start as usize).collect();
        let ends = starts.iter().skip(1).copied().chain([text.len()]);
        let mut lines: Vec<String> = starts.iter().zip(ends).map(|(from, to)| text[*from..to].trim_end().to_string()).collect();
        if lines.len() > most {
            lines.truncate(most - 1);
            lines.push(self.fit(&text[starts[most - 1]..], style, width));
        }
        lines
    }

    /// How many bytes of `text` fit into `width` when `end` follows them.
    pub fn prefix(&mut self, text: &str, end: &str, style: Style, width: f32) -> usize {
        let room = width - self.cuts(end, style).last().map_or(0.0, |(_, whole)| *whole);
        let cuts = self.cuts(text, style);
        let fitting = cuts.partition_point(|(_, so_far)| *so_far <= room);
        cuts[fitting.saturating_sub(1)].0
    }
}

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

/// Receives the shaped glyphs of a layout and adds them to a mask.
#[implement(IDWriteTextRenderer)]
struct Raster {
    factory: IDWriteFactory2,
    mask: RefCell<Mask>,
}

impl IDWritePixelSnapping_Impl for Raster_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(false.into())
    }

    fn GetCurrentTransform(&self, _: *const c_void, transform: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe { *transform = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }

    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Raster_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        measuring: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        unsafe {
            let glyphs = self.factory.CreateGlyphRunAnalysis(
                run,
                None,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                measuring,
                DWRITE_GRID_FIT_MODE_DEFAULT,
                DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                x,
                y,
            )?;
            let RECT { left, top, right, bottom } = glyphs.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
            let (w, h) = (right - left, bottom - top);
            if w <= 0 || h <= 0 {
                return Ok(());
            }
            let mut texture = vec![0u8; (w * h) as usize];
            glyphs.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &RECT { left, top, right, bottom }, &mut texture)?;
            let mut mask = self.mask.borrow_mut();
            let (mw, mh) = (mask.w, mask.h);
            for gy in top.max(0)..bottom.min(mh) {
                for gx in left.max(0)..right.min(mw) {
                    let value = texture[((gy - top) * w + gx - left) as usize];
                    let cell = &mut mask.a[(gy * mw + gx) as usize];
                    *cell = (*cell).max(value);
                }
            }
        }
        Ok(())
    }

    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }

    fn DrawInlineObject(&self, _: *const c_void, _: f32, _: f32, _: Ref<IDWriteInlineObject>, _: BOOL, _: BOOL, _: Ref<IUnknown>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_leaves_ink_and_long_text_is_shortened() {
        let mut text = Text::new();
        let style = Style::ui(13.0, 400);
        assert!(text.mask("Hello", style).a.iter().any(|a| *a > 200));
        let short = text.fit("a very long file name that cannot fit.txt", style, 90.0);
        assert!(short.ends_with('…') && text.width(&short, style) <= 91.0);
        assert_eq!(text.fit("ok", style, 90.0), "ok");
    }

    #[test]
    fn a_halo_lies_evenly_around_its_text() {
        let mut text = Text::new();
        for style in [Style::ui(13.0, 400), Style::ui(30.0, 650)] {
            let (plain, halo) = (text.mask("Hello", style), text.mask("Hello", Style { halo: true, ..style }));
            let more = halo.pad - plain.pad;
            assert!((halo.w, halo.h) == (plain.w + more * 2, plain.h + more * 2) && halo.advance == plain.advance);
            for (i, _) in plain.a.iter().enumerate().filter(|(_, a)| **a > 200) {
                let (x, y) = (i as i32 % plain.w + more, i as i32 / plain.w + more);
                assert!(halo.a[(y * halo.w + x) as usize] > 200, "too thin at {x}, {y}");
            }
            assert!(halo.a[..halo.w as usize].iter().all(|a| *a < 40), "cut off at the top");
        }
    }

    #[test]
    fn cuts_never_split_a_character() {
        let mut text = Text::new();
        let style = Style::ui(13.0, 400);
        for line in ["", "plain", "naïve façade", "e\u{301}te\u{301}", "日本語の名前", "a 👨‍👩‍👧 b", "office fi"] {
            let cuts = text.cuts(line, style);
            assert!(cuts.iter().all(|(at, _)| line.is_char_boundary(*at)), "{line}");
            assert_eq!(cuts.last().unwrap().0, line.len(), "{line}");
            assert!((cuts.last().unwrap().1 - text.width(line, style)).abs() < 0.6, "{line}");
            for width in [0.0, 12.0, 30.0] {
                let end = text.prefix(line, "…", style, width);
                assert!(end == 0 || text.width(&line[..end], style) <= width + 0.6, "{line} at {width}");
            }
        }
    }
}
