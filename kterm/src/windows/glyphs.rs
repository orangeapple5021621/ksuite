//! Letters for the grid, drawn by DirectWrite.

use crate::glyphs::{Cell, Glyph, Ink, Type, BOLD, ITALIC, STYLES};
use std::cell::RefCell;
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL, RECT};
use windows::Win32::Graphics::DirectWrite::*;

pub struct Maker {
    factory: IDWriteFactory2,
    kind: Type,
    /// The font that is there for what was asked for.
    family: HSTRING,
    cell: Cell,
    /// How far a letter moves on in the font itself.
    advance: f32,
    formats: [Option<IDWriteTextFormat>; STYLES],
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

impl Maker {
    pub fn new(kind: &Type) -> (Self, Cell) {
        let factory = factory();
        let family = HSTRING::from(if has(&factory, &kind.family) { &kind.family } else { kit::text::fixed_font() });
        let (cell, advance) = unsafe { measure(&factory, &family, kind) }.unwrap_or_else(|_| (Cell::guessed(kind), kind.size * 0.6));
        (Self { factory, kind: kind.clone(), family, cell, advance, formats: Default::default() }, cell)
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

    pub fn draw(&mut self, text: &str, style: u8, cells: i32) -> Option<Glyph> {
        self.try_draw(text, style, cells).ok()?
    }

    fn try_draw(&mut self, text: &str, style: u8, cells: i32) -> Result<Option<Glyph>> {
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
    fn join(&self, runs: Vec<Run>) -> Option<Glyph> {
        let bounds = runs.iter().map(|run| run.area).reduce(|a, b| RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) });
        let all = bounds.filter(|all| all.right > all.left)?;
        let (w, h) = (all.right - all.left, all.bottom - all.top);
        let count = (w * h) as usize;
        let place = |run: &Run, i: usize| {
            let wide = (run.area.right - run.area.left) as usize;
            ((run.area.top - all.top) as usize + i / wide) * w as usize + (run.area.left - all.left) as usize + i % wide
        };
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
                    (0..3).for_each(|k| p[k] = p[k].max(self.kind.stronger(a[k])));
                });
            }
            Ink::Striped(mask)
        } else {
            let mut mask = vec![0u8; count];
            for run in &runs {
                run.mask.iter().enumerate().for_each(|(i, a)| {
                    let p = &mut mask[place(run, i)];
                    *p = (*p).max(self.kind.stronger(a[1]));
                });
            }
            Ink::Grey(mask)
        };
        Some(Glyph { x: all.left, y: all.top, w, ink })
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
