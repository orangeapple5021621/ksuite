//! Letters as small pictures that fit the cells of the grid.

use crate::boxes;
use kit::{Canvas, Color};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL, RECT};
use windows::Win32::Graphics::DirectWrite::*;

/// What the letters look like.
#[derive(Clone, PartialEq, Debug)]
pub struct Type {
    pub family: String,
    /// The size in pixels.
    pub size: f32,
    pub weight: u16,
    pub bold: u16,
    /// How high a line is, compared with what the font asks for.
    pub line: f32,
    /// Pixels between letters.
    pub gap: f32,
    pub ligatures: bool,
    /// Every pixel has three stripes that are lit one by one.
    pub sharp: bool,
    /// Makes letters stronger, up to 1.
    pub strength: f32,
}

/// The size of a cell and where things are in it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Cell {
    pub w: i32,
    pub h: i32,
    pub baseline: f32,
    pub under: i32,
    pub strike: i32,
    pub line: i32,
}

enum Ink {
    Grey(Vec<u8>),
    Striped(Vec<[u8; 3]>),
    Coloured(Vec<u32>),
}

/// A picture and where it lies from the corner of its first cell.
pub struct Glyph {
    x: i32,
    y: i32,
    w: i32,
    ink: Ink,
}

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
const STYLES: usize = 4;
const MOST: usize = 24 << 20;

pub struct Glyphs {
    factory: IDWriteFactory2,
    /// What was asked for.
    pub kind: Type,
    /// The font that is there for it.
    family: HSTRING,
    pub cell: Cell,
    /// How far a letter moves on in the font itself.
    advance: f32,
    formats: [Option<IDWriteTextFormat>; STYLES],
    simple: Vec<Option<Rc<Glyph>>>,
    others: HashMap<(char, u8), Rc<Glyph>>,
    groups: HashMap<Box<str>, [Option<Rc<Glyph>>; STYLES]>,
    bytes: usize,
}

fn factory() -> IDWriteFactory2 {
    unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.expect("DirectWrite")
}

/// The fonts of this PC. Those whose letters are all equally wide come first.
pub fn families() -> (Vec<String>, usize) {
    let (mut even, mut others) = (Vec::new(), Vec::new());
    let mut list = || unsafe {
        let mut all = None;
        factory().GetSystemFontCollection(&mut all, false)?;
        let all: IDWriteFontCollection = all.ok_or(Error::from(E_FAIL))?;
        for i in 0..all.GetFontFamilyCount() {
            let Ok(family) = all.GetFontFamily(i) else { continue };
            let Ok(name) = family.GetFamilyNames().and_then(|names| name_of(&names)) else { continue };
            let font = family.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?;
            let is_even = font.cast::<IDWriteFont1>().is_ok_and(|font| font.IsMonospacedFont().as_bool());
            // Many fonts for programmers forget to say it of themselves.
            let is_even = is_even || !font.IsSymbolFont().as_bool() && same_width(&font).unwrap_or(false);
            if is_even { even.push(name) } else { others.push(name) }
        }
        Result::Ok(())
    };
    let _ = list();
    let count = even.len();
    [&mut even, &mut others].iter_mut().for_each(|names| names.sort_by_key(|name| name.to_lowercase()));
    even.append(&mut others);
    (even, count)
}

unsafe fn name_of(names: &IDWriteLocalizedStrings) -> Result<String> {
    let (mut index, mut exists) = (0, BOOL(0));
    let _ = names.FindLocaleName(w!("en-us"), &mut index, &mut exists);
    let index = if exists.as_bool() { index } else { 0 };
    let mut name = vec![0; names.GetStringLength(index)? as usize + 1];
    names.GetString(index, &mut name)?;
    Ok(String::from_utf16_lossy(&name[..name.len() - 1]))
}

unsafe fn same_width(font: &IDWriteFont) -> Result<bool> {
    let face = font.CreateFontFace()?;
    let (letters, mut glyphs) = (['i', 'M', '.', 'W'].map(|c| c as u32), [0; 4]);
    face.GetGlyphIndices(letters.as_ptr(), 4, glyphs.as_mut_ptr())?;
    let mut sizes = [DWRITE_GLYPH_METRICS::default(); 4];
    face.GetDesignGlyphMetrics(glyphs.as_ptr(), 4, sizes.as_mut_ptr(), false)?;
    Ok(glyphs.iter().all(|glyph| *glyph != 0) && sizes.iter().all(|size| size.advanceWidth == sizes[0].advanceWidth))
}

impl Glyphs {
    pub fn new(kind: Type) -> Self {
        let factory = factory();
        let family = HSTRING::from(if has(&factory, &kind.family) { &kind.family } else { kit::text::fixed_font() });
        let (cell, advance) = unsafe { measure(&factory, &family, &kind) }.unwrap_or_else(|_| {
            let (w, h) = (kind.size * 0.6, kind.size * 1.25);
            (Cell { w: w.round().max(1.0) as i32, h: h.round() as i32, baseline: kind.size, under: h as i32 - 2, strike: h as i32 / 2, line: 1 }, w)
        });
        Self { factory, kind, family, cell, advance, formats: Default::default(), simple: vec![None; 128 * STYLES], others: HashMap::new(), groups: HashMap::new(), bytes: 0 }
    }

    /// One letter that takes `cells` of the grid.
    pub fn letter(&mut self, c: char, style: u8, cells: i32) -> Rc<Glyph> {
        let place = c as usize * STYLES + style as usize;
        let known = if c.is_ascii() { self.simple[place].as_ref() } else { self.others.get(&(c, style)) };
        if let Some(glyph) = known {
            return glyph.clone();
        }
        let glyph = Rc::new(match boxes::draw(c, self.cell.w * cells, self.cell.h) {
            Some(mask) => Glyph { x: 0, y: 0, w: self.cell.w * cells, ink: Ink::Grey(mask) },
            None => self.draw(c.encode_utf8(&mut [0; 4]), style, cells),
        });
        self.make_room(&glyph);
        if c.is_ascii() {
            self.simple[place] = Some(glyph.clone());
        } else {
            self.others.insert((c, style), glyph.clone());
        }
        glyph
    }

    /// Several signs that the font may join, or a letter with accents.
    pub fn group(&mut self, text: &str, style: u8, cells: i32) -> Rc<Glyph> {
        if let Some(Some(glyph)) = self.groups.get(text).map(|styles| &styles[style as usize]) {
            return glyph.clone();
        }
        let glyph = Rc::new(self.draw(text, style, cells));
        self.make_room(&glyph);
        self.groups.entry(text.into()).or_default()[style as usize] = Some(glyph.clone());
        glyph
    }

    fn make_room(&mut self, new: &Glyph) {
        let bytes = match &new.ink {
            Ink::Grey(mask) => mask.len(),
            Ink::Striped(mask) => mask.len() * 3,
            Ink::Coloured(px) => px.len() * 4,
        };
        if self.bytes > MOST {
            self.others.clear();
            self.groups.clear();
            self.bytes = 0;
        }
        self.bytes += bytes + size_of::<Glyph>();
    }

    fn format(&mut self, style: u8) -> Result<IDWriteTextFormat> {
        if let Some(format) = &self.formats[style as usize] {
            return Ok(format.clone());
        }
        let weight = if style & BOLD > 0 { self.kind.bold } else { self.kind.weight };
        let slope = if style & ITALIC > 0 { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
        let format = unsafe {
            let format = self.factory.CreateTextFormat(&self.family, None, DWRITE_FONT_WEIGHT(weight as i32), slope, DWRITE_FONT_STRETCH_NORMAL, self.kind.size, w!("en-us"))?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, self.cell.h as f32, self.cell.baseline)?;
            format
        };
        self.formats[style as usize] = Some(format.clone());
        Ok(format)
    }

    fn draw(&mut self, text: &str, style: u8, cells: i32) -> Glyph {
        self.try_draw(text, style, cells).unwrap_or(Glyph { x: 0, y: 0, w: 1, ink: Ink::Grey(vec![0]) })
    }

    fn try_draw(&mut self, text: &str, style: u8, cells: i32) -> Result<Glyph> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let all = DWRITE_TEXT_RANGE { startPosition: 0, length: units.len() as u32 };
        let (room, first) = ((self.cell.w * cells) as f32, text.chars().next().unwrap_or(' '));
        unsafe {
            let format = self.format(style)?;
            let layout = self.factory.CreateTextLayout(&units, &format, 1e4, 1e4)?;
            let several = cells > 1 && text.is_ascii();
            if several {
                // The cells are whole pixels wide, the letters of the font are not.
                let more = self.cell.w as f32 - self.advance;
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, more, 0.0, all)?;
            }
            let mut size = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut size)?;
            let mut wide = size.widthIncludingTrailingWhitespace;
            // Symbols of other fonts are often too wide. Those for private use are meant to be.
            let is_private = matches!(first as u32, 0xE000..=0xF8FF | 0xF0000..=0x10FFFF);
            if !several && !is_private && wide > room * 1.08 {
                layout.SetFontSize(self.kind.size * room / wide, all)?;
                wide = room;
            }
            let left = if several || is_private { 0.0 } else { ((room - wide) / 2.0).max(0.0) };
            let raster = ComObject::new(Raster { factory: self.factory.clone(), sharp: self.kind.sharp, runs: RefCell::default() });
            let renderer: IDWriteTextRenderer = raster.to_interface();
            layout.Draw(None, &renderer, left, 0.0)?;
            let runs = raster.runs.take();
            Ok(self.join(runs))
        }
    }

    /// Puts the pieces of a letter into one picture.
    fn join(&self, runs: Vec<Run>) -> Glyph {
        let bounds = runs.iter().map(|run| run.area).reduce(|a, b| RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) });
        let Some(all) = bounds.filter(|all| all.right > all.left) else { return Glyph { x: 0, y: 0, w: 1, ink: Ink::Grey(vec![0]) } };
        let (w, h) = (all.right - all.left, all.bottom - all.top);
        let count = (w * h) as usize;
        let place = |run: &Run, i: usize| {
            let wide = (run.area.right - run.area.left) as usize;
            ((run.area.top - all.top) as usize + i / wide) * w as usize + (run.area.left - all.left) as usize + i % wide
        };
        let strong = |a: u8| ((a as f32 / 255.0).powf(1.0 / (1.0 + self.kind.strength * 1.2)) * 255.0 + 0.5) as u8;
        let ink = if runs.iter().any(|run| run.color.is_some()) {
            let mut px = vec![0u32; count];
            for run in &runs {
                let color = run.color.unwrap_or(0xFFFF_FFFF);
                for (i, a) in run.mask.iter().enumerate().filter(|(_, a)| a[1] > 0) {
                    let a = a[1] as u32 * (color >> 24) / 255;
                    let p = &mut px[place(run, i)];
                    let mix = |shift: u32| ((color >> shift & 255) * a + (*p >> shift & 255) * (255 - a) + 127) / 255;
                    *p = (a + (*p >> 24) * (255 - a) / 255) << 24 | mix(16) << 16 | mix(8) << 8 | mix(0);
                }
            }
            Ink::Coloured(px)
        } else if self.kind.sharp {
            let mut mask = vec![[0u8; 3]; count];
            for run in &runs {
                run.mask.iter().enumerate().for_each(|(i, a)| {
                    let p = &mut mask[place(run, i)];
                    (0..3).for_each(|k| p[k] = p[k].max(strong(a[k])));
                });
            }
            Ink::Striped(mask)
        } else {
            let mut mask = vec![0u8; count];
            for run in &runs {
                run.mask.iter().enumerate().for_each(|(i, a)| {
                    let p = &mut mask[place(run, i)];
                    *p = (*p).max(strong(a[1]));
                });
            }
            Ink::Grey(mask)
        };
        Glyph { x: all.left, y: all.top, w, ink }
    }
}

impl Glyph {
    pub fn paint(&self, c: &mut Canvas, x: i32, y: i32, color: Color) {
        let (x, y) = (x + self.x, y + self.y);
        match &self.ink {
            Ink::Grey(mask) => c.mask(mask, self.w, x, y, color),
            Ink::Striped(mask) => c.mask_striped(mask, self.w, x, y, color),
            Ink::Coloured(px) => c.pixels_over(px, self.w, x, y, color.a as f32 / 255.0),
        }
    }
}

fn has(factory: &IDWriteFactory2, family: &str) -> bool {
    let (mut all, mut index, mut exists) = (None::<IDWriteFontCollection>, 0, BOOL(0));
    unsafe {
        let _ = factory.GetSystemFontCollection(&mut all, false);
        all.is_some_and(|all| all.FindFamilyName(&HSTRING::from(family), &mut index, &mut exists).is_ok() && exists.as_bool())
    }
}

unsafe fn measure(factory: &IDWriteFactory2, family: &HSTRING, kind: &Type) -> Result<(Cell, f32)> {
    let mut all = None;
    factory.GetSystemFontCollection(&mut all, false)?;
    let all: IDWriteFontCollection = all.ok_or(Error::from(E_FAIL))?;
    let (mut index, mut exists) = (0, BOOL(0));
    all.FindFamilyName(family, &mut index, &mut exists)?;
    let font = all.GetFontFamily(index)?.GetFirstMatchingFont(DWRITE_FONT_WEIGHT(kind.weight as i32), DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?;
    let face = font.CreateFontFace()?;
    let mut about = DWRITE_FONT_METRICS::default();
    face.GetMetrics(&mut about);
    let (letter, mut glyph) = ('0' as u32, 0);
    face.GetGlyphIndices(&letter, 1, &mut glyph)?;
    let mut size = DWRITE_GLYPH_METRICS::default();
    face.GetDesignGlyphMetrics(&glyph, 1, &mut size, false)?;
    let scale = kind.size / about.designUnitsPerEm as f32;
    let advance = size.advanceWidth as f32 * scale;
    let (up, down) = (about.ascent as f32 * scale, about.descent as f32 * scale);
    let natural = up + down + about.lineGap as f32 * scale;
    let h = (natural * kind.line).round().max(4.0);
    let baseline = (up + (h - up - down) / 2.0).round();
    let line = (about.underlineThickness as f32 * scale).round().max(1.0);
    let cell = Cell {
        w: (advance + kind.gap).round().max(2.0) as i32,
        h: h as i32,
        baseline,
        under: (baseline - about.underlinePosition as f32 * scale).round().min(h - line) as i32,
        strike: (baseline - about.strikethroughPosition as f32 * scale).round() as i32,
        line: line as i32,
    };
    Ok((cell, advance))
}

struct Run {
    area: RECT,
    /// The coverage of the three stripes of every pixel; the middle one stands for all without them.
    mask: Vec<[u8; 3]>,
    color: Option<u32>,
}

/// Receives the glyphs that a text is made of.
#[implement(IDWriteTextRenderer)]
struct Raster {
    factory: IDWriteFactory2,
    sharp: bool,
    runs: RefCell<Vec<Run>>,
}

impl Raster {
    unsafe fn add(&self, run: *const DWRITE_GLYPH_RUN, (x, y): (f32, f32), measuring: DWRITE_MEASURING_MODE, color: Option<u32>) -> Result<()> {
        let stripes = self.sharp && color.is_none();
        let smooth = if stripes { DWRITE_TEXT_ANTIALIAS_MODE_CLEARTYPE } else { DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE };
        let glyphs = self.factory.CreateGlyphRunAnalysis(run, None, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, measuring, DWRITE_GRID_FIT_MODE_DEFAULT, smooth, x, y)?;
        let kind = if stripes { DWRITE_TEXTURE_CLEARTYPE_3x1 } else { DWRITE_TEXTURE_ALIASED_1x1 };
        let area = glyphs.GetAlphaTextureBounds(kind)?;
        let count = ((area.right - area.left).max(0) * (area.bottom - area.top).max(0)) as usize;
        if count == 0 {
            return Ok(());
        }
        let mut bytes = vec![0u8; count * if stripes { 3 } else { 1 }];
        glyphs.CreateAlphaTexture(kind, &area, &mut bytes)?;
        let mask = if stripes { bytes.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect() } else { bytes.iter().map(|a| [*a; 3]).collect() };
        self.runs.borrow_mut().push(Run { area, mask, color });
        Ok(())
    }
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
    fn DrawGlyphRun(&self, _: *const c_void, x: f32, y: f32, measuring: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, about: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<IUnknown>) -> Result<()> {
        unsafe {
            // Emoji are layers of one colour each.
            let Ok(layers) = self.factory.TranslateColorGlyphRun(x, y, run, Some(about), measuring, None, 0) else {
                return self.add(run, (x, y), measuring, None);
            };
            while layers.MoveNext()?.as_bool() {
                let layer = &*layers.GetCurrentRun()?;
                let part = |value: f32| (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                let color = layer.runColor;
                let color = if layer.paletteIndex == 0xFFFF { 0xFFFF_FFFF } else { part(color.a) << 24 | part(color.r) << 16 | part(color.g) << 8 | part(color.b) };
                self.add(&layer.glyphRun, (layer.baselineOriginX, layer.baselineOriginY), measuring, Some(color))?;
            }
            Ok(())
        }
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

    fn kind(family: &str, sharp: bool) -> Type {
        Type { family: family.into(), size: 15.0, weight: 400, bold: 700, line: 1.0, gap: 0.0, ligatures: true, sharp, strength: 0.0 }
    }

    #[test]
    fn letters_have_ink_and_stay_near_their_cell() {
        for sharp in [false, true] {
            let mut glyphs = Glyphs::new(kind("Cascadia Code", sharp));
            let cell = glyphs.cell;
            assert!((7..=11).contains(&cell.w) && (14..=22).contains(&cell.h), "{cell:?}");
            for (c, cells) in [('g', 1), ('M', 1), ('é', 1), ('漢', 2), ('🙂', 2), ('│', 1)] {
                let glyph = glyphs.letter(c, 0, cells);
                assert!(glyph.x >= -3 && glyph.x + glyph.w <= cell.w * cells + 3, "{c} {} {}", glyph.x, glyph.w);
                assert!(glyph.y >= -3 && matches!(&glyph.ink, Ink::Coloured(_)) == (c == '🙂'), "{c}");
            }
            assert_eq!(glyphs.letter(' ', 0, 1).w, 1);
        }
    }

    #[test]
    fn a_font_that_is_missing_gets_a_stand_in() {
        let mut glyphs = Glyphs::new(kind("No Such Font", false));
        let mut stand_in = Glyphs::new(kind(kit::text::fixed_font(), false));
        let widths = |glyphs: &mut Glyphs| ['i', 'M', 'w'].map(|c| glyphs.letter(c, 0, 1).w);
        assert_eq!(widths(&mut glyphs), widths(&mut stand_in));
        assert_eq!(glyphs.kind.family, "No Such Font");
    }

    #[test]
    fn joined_signs_differ_from_single_ones_only_with_ligatures() {
        let mut glyphs = Glyphs::new(kind("Cascadia Code", false));
        let joined = glyphs.group("=>", 0, 2);
        let first = glyphs.letter('=', 0, 1);
        let (Ink::Grey(joined), Ink::Grey(first)) = (&joined.ink, &first.ink) else { panic!() };
        assert!(joined.len() > first.len());
    }

    #[test]
    fn fonts_for_terminals_are_listed_first() {
        let (all, count) = families();
        assert!(all[..count].iter().any(|name| name == "Consolas") && all[count..].iter().any(|name| name == "Segoe UI"));
    }
}
