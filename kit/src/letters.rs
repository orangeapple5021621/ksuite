//! Letters as Windows draws them, through DirectWrite.

use crate::fonts::Borrowed;
use crate::text::{Cut, Mask, Style, HEADLINES, ICONS, LETTERS, PAD};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::sync::OnceLock;
use windows::core::*;
use windows::Win32::Foundation::{E_NOTIMPL, RECT};
use windows::Win32::Graphics::DirectWrite::*;

/// The font with letters of one width. Not every Windows has the newer one.
pub fn fixed_font() -> &'static str {
    static FONT: OnceLock<&str> = OnceLock::new();
    FONT.get_or_init(|| if has("CascadiaMono.ttf") { "Cascadia Mono" } else { "Consolas" })
}

/// The font that text has when nobody chose one.
pub fn usual_font() -> &'static str {
    "Segoe UI"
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

pub(crate) struct Letters {
    factory: IDWriteFactory2,
    formats: HashMap<Style, IDWriteTextFormat>,
    /// A font from a file, and the name it has here.
    borrowed: Option<(&'static str, IDWriteFontCollection)>,
}

impl Letters {
    pub fn new() -> Self {
        let factory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED) }.expect("DirectWrite");
        Self { factory, formats: HashMap::new(), borrowed: None }
    }

    pub fn borrow(&mut self, family: &'static str, font: &Borrowed) {
        self.borrowed = Some((family, font.collection.clone()));
        self.formats.clear();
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

    /// Where each line starts when `text` may be `width` real pixels wide.
    pub fn broken(&mut self, text: &str, style: Style, width: f32) -> Result<Vec<u32>> {
        let layout = self.layout(text, style)?;
        let mut lines = Vec::new();
        let mut count = 0;
        unsafe {
            layout.SetMaxWidth(width)?;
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

    pub fn measure(&mut self, text: &str, style: Style, scale: f32) -> Result<Vec<Cut>> {
        let layout = self.layout(text, style)?;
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

    pub fn rasterise(&mut self, text: &str, style: Style) -> Result<Mask> {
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
