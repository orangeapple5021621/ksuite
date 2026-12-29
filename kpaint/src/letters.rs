//! Text as outlines, with any font of this PC.

use crate::path::{curve, Path, Point};
use std::cell::{OnceCell, RefCell};
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows_numerics::Vector2;

#[derive(Clone, PartialEq, Debug)]
pub struct Font {
    pub family: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    /// Left, middle or right of where the text was begun.
    pub side: u8,
    /// Space between letters and between lines, in parts of what the font wants.
    pub apart: f32,
    pub lines: f32,
}

impl Default for Font {
    fn default() -> Self {
        Self { family: "Segoe UI".into(), size: 48.0, bold: false, italic: false, under: false, strike: false, side: 0, apart: 0.0, lines: 1.0 }
    }
}

thread_local! {
    static FACTORY: OnceCell<Result<IDWriteFactory>> = const { OnceCell::new() };
}

fn factory() -> Result<IDWriteFactory> {
    FACTORY.with(|kept| kept.get_or_init(|| unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }).clone())
}

/// The names of all fonts, in the order of the alphabet.
pub fn families() -> Vec<String> {
    let list = || unsafe {
        let mut all = None;
        factory()?.GetSystemFontCollection(&mut all, false)?;
        let all: IDWriteFontCollection = all.ok_or(Error::from(E_FAIL))?;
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

/// Text that has found its place; 0, 0 is where it was begun, at the top of the first line.
pub struct Block {
    layout: IDWriteTextLayout,
    /// How far everything moves for text that is not on the left.
    shift: f32,
    pub path: Path,
    pub w: f32,
    pub h: f32,
}

/// Places in `text` count its UTF-16 units, as Windows does.
pub fn lay(text: &[u16], font: &Font) -> Result<Block> {
    const WIDEST: f32 = 1e6;
    unsafe {
        let factory = factory()?;
        let weight = if font.bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
        let slant = if font.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
        let format = factory.CreateTextFormat(&HSTRING::from(&font.family), None, weight, slant, DWRITE_FONT_STRETCH_NORMAL, font.size.max(1.0), w!("en-us"))?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let layout = factory.CreateTextLayout(text, &format, WIDEST, WIDEST)?;
        let all = DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 };
        layout.SetUnderline(font.under, all)?;
        layout.SetStrikethrough(font.strike, all)?;
        if font.apart != 0.0 {
            if let Ok(layout) = layout.cast::<IDWriteTextLayout1>() {
                layout.SetCharacterSpacing(0.0, font.apart * font.size, 0.0, all)?;
            }
        }
        if font.lines != 1.0 {
            let mut line = [DWRITE_LINE_METRICS::default()];
            let mut count = 0;
            let _ = layout.GetLineMetrics(Some(&mut line), &mut count);
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line[0].height * font.lines, line[0].baseline)?;
        }
        let mut size = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut size)?;
        let w = size.widthIncludingTrailingWhitespace;
        layout.SetMaxWidth(w.max(1.0))?;
        layout.SetTextAlignment([DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_TRAILING][font.side.min(2) as usize])?;
        let shift = -w * font.side.min(2) as f32 / 2.0;
        let pen: ComObject<Outliner> = Outliner { path: RefCell::default() }.into();
        let renderer: IDWriteTextRenderer = pen.to_interface();
        layout.Draw(None, &renderer, shift, 0.0)?;
        let path = Path(pen.path.take());
        Ok(Block { layout, shift, path, w, h: size.height })
    }
}

impl Block {
    /// Where the caret stands before a unit: its upper end and how high it is.
    pub fn caret(&self, at: usize) -> (f32, f32, f32) {
        let (mut x, mut y, mut found) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe { self.layout.HitTestTextPosition(at as u32, false, &mut x, &mut y, &mut found) };
        (x + self.shift, y, found.height)
    }

    /// The place in the text that is closest to a point.
    pub fn at(&self, (x, y): Point) -> usize {
        let (mut behind, mut inside, mut found) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe { self.layout.HitTestPoint(x - self.shift, y, &mut behind, &mut inside, &mut found) };
        (found.textPosition + if behind.as_bool() { found.length } else { 0 }) as usize
    }

    /// The rectangles that cover a part of the text: left, top, width, height.
    pub fn marks(&self, from: usize, to: usize) -> Vec<(f32, f32, f32, f32)> {
        let mut found = vec![DWRITE_HIT_TEST_METRICS::default(); 64];
        let mut count = 0;
        let ask = |found: &mut [_], count: &mut u32| unsafe { self.layout.HitTestTextRange(from as u32, (to - from) as u32, self.shift, 0.0, Some(found), count) };
        if ask(&mut found, &mut count).is_err() {
            found.resize(count as usize, Default::default());
            let _ = ask(&mut found, &mut count);
        }
        found.iter().take(count as usize).map(|m| (m.left, m.top, m.width, m.height)).collect()
    }
}

/// Collects the outlines of all letters.
#[implement(IDWriteTextRenderer)]
struct Outliner {
    path: RefCell<Vec<Vec<Point>>>,
}

impl IDWritePixelSnapping_Impl for Outliner_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(true.into())
    }

    fn GetCurrentTransform(&self, _: *const c_void, transform: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe { *transform = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }

    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl Outliner_Impl {
    fn bar(&self, x: f32, y: f32, wide: f32, thick: f32) {
        self.path.borrow_mut().push(vec![(x, y), (x + wide, y), (x + wide, y + thick), (x, y + thick)]);
    }
}

impl IDWriteTextRenderer_Impl for Outliner_Impl {
    fn DrawGlyphRun(&self, _: *const c_void, x: f32, y: f32, _: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<IUnknown>) -> Result<()> {
        unsafe {
            let run = &*run;
            let Some(face) = run.fontFace.as_ref() else { return Ok(()) };
            let sink: ComObject<Sink> = Sink { path: RefCell::default() }.into();
            let to: ID2D1SimplifiedGeometrySink = sink.to_interface();
            let right_to_left = run.bidiLevel % 2 == 1;
            let some = |p: *const f32| (!p.is_null()).then_some(p);
            face.GetGlyphRunOutline(run.fontEmSize, run.glyphIndices, some(run.glyphAdvances), (!run.glyphOffsets.is_null()).then_some(run.glyphOffsets), run.glyphCount, run.isSideways.as_bool(), right_to_left, &to)?;
            let found = sink.path.take();
            self.path.borrow_mut().extend(found.into_iter().map(|points| points.into_iter().map(|(px, py)| (px + x, py + y)).collect()));
        }
        Ok(())
    }

    fn DrawUnderline(&self, _: *const c_void, x: f32, y: f32, line: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> {
        let line = unsafe { &*line };
        self.bar(x, y + line.offset, line.width, line.thickness.max(1.0));
        Ok(())
    }

    fn DrawStrikethrough(&self, _: *const c_void, x: f32, y: f32, line: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> Result<()> {
        let line = unsafe { &*line };
        self.bar(x, y + line.offset, line.width, line.thickness.max(1.0));
        Ok(())
    }

    fn DrawInlineObject(&self, _: *const c_void, _: f32, _: f32, _: Ref<IDWriteInlineObject>, _: BOOL, _: BOOL, _: Ref<IUnknown>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

/// Takes the outline of a letter from Windows, with curves as many short lines.
#[implement(ID2D1SimplifiedGeometrySink)]
struct Sink {
    path: RefCell<Vec<Vec<Point>>>,
}

fn point(p: &Vector2) -> Point {
    (p.X, p.Y)
}

impl ID2D1SimplifiedGeometrySink_Impl for Sink_Impl {
    fn SetFillMode(&self, _: D2D1_FILL_MODE) {}

    fn SetSegmentFlags(&self, _: D2D1_PATH_SEGMENT) {}

    fn BeginFigure(&self, start: &Vector2, _: D2D1_FIGURE_BEGIN) {
        self.path.borrow_mut().push(vec![point(start)]);
    }

    fn AddLines(&self, points: *const Vector2, count: u32) {
        let points = unsafe { std::slice::from_raw_parts(points, count as usize) };
        if let Some(last) = self.path.borrow_mut().last_mut() {
            last.extend(points.iter().map(point));
        }
    }

    fn AddBeziers(&self, curves: *const D2D1_BEZIER_SEGMENT, count: u32) {
        let curves = unsafe { std::slice::from_raw_parts(curves, count as usize) };
        if let Some(last) = self.path.borrow_mut().last_mut() {
            for D2D1_BEZIER_SEGMENT { point1, point2, point3 } in curves {
                let from = last[last.len() - 1];
                last.extend(curve(from, point(point1), point(point2), point(point3)));
            }
        }
    }

    fn EndFigure(&self, _: D2D1_FIGURE_END) {}

    fn Close(&self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::area::Area;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn letters_have_ink_and_holes() {
        let font = Font { family: "Arial".into(), size: 100.0, ..Default::default() };
        let block = lay(&units("O"), &font).unwrap();
        let mask = block.path.fill(Area::of(200, 200), false).trimmed();
        let (x, y) = ((mask.area.x0 + mask.area.x1) / 2, (mask.area.y0 + mask.area.y1) / 2);
        assert_eq!((mask.at(x, y), mask.at(mask.area.x0 + 5, y)), (0, 255));
        assert!((65..80).contains(&mask.area.h()), "{:?}", mask.area);
        let bold = lay(&units("O"), &Font { bold: true, under: true, ..font }).unwrap();
        assert!(bold.path.0.len() == 3);
    }

    #[test]
    fn the_caret_finds_its_way() {
        let font = Font::default();
        let text = units("Hello\nyou");
        let block = lay(&text, &font).unwrap();
        for at in 0..=text.len() {
            let (x, y, high) = block.caret(at);
            assert!(high > 40.0);
            let there = block.at((x + 0.5, y + high / 2.0));
            assert!(there == at || at == 5 && there == 6, "{at} {there}");
        }
        assert!(block.caret(6).1 > block.caret(0).1 + 40.0);
        assert_eq!(block.marks(1, 8).len(), 2);
        let (left, middle) = (lay(&text, &font).unwrap(), lay(&text, &Font { side: 1, ..font.clone() }).unwrap());
        assert!((middle.caret(0).0 + left.w / 2.0).abs() < 1.0);
        let right = lay(&text, &Font { side: 2, ..font }).unwrap();
        assert!(right.caret(5).0.abs() < 1.0 && right.caret(text.len()).0.abs() < 1.0);
        assert!(lay(&[], &Font::default()).unwrap().caret(0).2 > 40.0);
        assert!(families().contains(&"Segoe UI".to_string()));
    }
}
