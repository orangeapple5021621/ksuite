//! Sheets as Windows' own printing files keep them (`.xps`, `.oxps`). Windows' own library draws them.

use kwrite::print;
use windows::core::{Error, Interface, Result, GUID};
use windows::Win32::Graphics::Imaging::{IWICBitmapSource, WICRect};
use windows::Win32::Graphics::Printing::{IXpsRasterizationFactory, XPSRAS_RENDERING_MODE_ANTIALIASED};
use windows::Win32::Storage::Xps::{IXpsOMCanvas, IXpsOMGlyphs, IXpsOMObjectFactory, IXpsOMObjectFactory1, IXpsOMPage, IXpsOMPackage, IXpsOMVisualCollection, XpsOMObjectFactory};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::SHCreateMemStream;

/// Not among what the headers name.
const RASTERS: GUID = GUID::from_u128(0x503e79bf_1d09_4764_9d72_1eb0c65967c6);
/// How many dots an inch has where nothing is larger or smaller.
const INCH: f32 = 96.0;

pub struct Sheets {
    pages: Vec<Page>,
    rasters: IXpsRasterizationFactory,
}

struct Page {
    page: IXpsOMPage,
    w: f32,
    h: f32,
}

impl Sheets {
    pub fn open(bytes: Vec<u8>) -> Option<Self> {
        unsafe { read(&bytes) }.ok().filter(|sheets| !sheets.pages.is_empty())
    }

    pub fn count(&self) -> usize {
        self.pages.len()
    }

    /// How wide and high a page is, in points of a usual screen.
    pub fn size(&self, at: usize) -> (f32, f32) {
        self.pages.get(at).map_or((1.0, 1.0), |page| (page.w, page.h))
    }

    /// A page as large as `zoom` says, as pixels on white.
    pub fn draw(&self, at: usize, zoom: f32) -> Result<(Vec<u32>, i32, i32)> {
        let page = self.pages.get(at).ok_or_else(Error::empty)?;
        let (w, h) = ((page.w * zoom).round().max(1.0) as i32, (page.h * zoom).round().max(1.0) as i32);
        unsafe {
            let raster = self.rasters.CreateRasterizer(&page.page, INCH * zoom, XPSRAS_RENDERING_MODE_ANTIALIASED, XPSRAS_RENDERING_MODE_ANTIALIASED)?;
            let drawn: IWICBitmapSource = raster.RasterizeRect(0, 0, w, h, None)?.cast()?;
            let (mut own_w, mut own_h) = (0, 0);
            drawn.GetSize(&mut own_w, &mut own_h)?;
            let mut bytes = vec![0u8; own_w as usize * own_h as usize * 4];
            drawn.CopyPixels(&WICRect { X: 0, Y: 0, Width: own_w as i32, Height: own_h as i32 }, own_w * 4, &mut bytes)?;
            let on_white = |pixel: &[u8]| {
                let clear = 255 - pixel[3] as u32;
                let part = |at: usize| (pixel[at] as u32 + clear).min(255);
                0xFF00_0000 | part(2) << 16 | part(1) << 8 | part(0)
            };
            Ok((bytes.chunks_exact(4).map(on_white).collect(), own_w as i32, own_h as i32))
        }
    }

    /// What is written on a page, row by row.
    pub fn text(&self, at: usize) -> String {
        let mut found = Vec::new();
        if let Some(page) = self.pages.get(at) {
            let _ = unsafe { page.page.GetVisuals().and_then(|parts| gather(&parts, &mut found)) };
        }
        // Programs write in single words and in any order: what stands in one row belongs together.
        found.sort_by(|a, b| (a.1 / 3.0).round().total_cmp(&(b.1 / 3.0).round()).then(a.0.total_cmp(&b.0)));
        let mut text = String::new();
        let mut row = None;
        for (_, y, piece) in &found {
            let own = (y / 3.0).round();
            if row.is_some_and(|row| row != own) {
                text.push('\n');
            } else if row.is_some() && !text.ends_with(' ') && !piece.starts_with(' ') {
                text.push(' ');
            }
            text.push_str(piece);
            row = Some(own);
        }
        text
    }

    /// Draws every page into a folder, for the printer.
    pub fn save(&self, folder: &std::path::Path) -> Result<()> {
        const FINE: f32 = 200.0 / INCH;
        const TWIPS: f32 = 1440.0 / INCH;
        for (at, page) in self.pages.iter().enumerate() {
            let (pixels, w, h) = self.draw(at, FINE)?;
            print::draw_picture(&pixels, (w, h), ((page.w * TWIPS) as i32, (page.h * TWIPS) as i32), folder, at)?;
        }
        Ok(())
    }
}

unsafe fn read(bytes: &[u8]) -> Result<Sheets> {
    let stream = || SHCreateMemStream(Some(bytes)).ok_or_else(Error::empty);
    let tools: IXpsOMObjectFactory = CoCreateInstance(&XpsOMObjectFactory, None, CLSCTX_INPROC_SERVER)?;
    // The newer kind, which is a standard, needs newer tools.
    let package: IXpsOMPackage = tools.CreatePackageFromStream(&stream()?, true).or_else(|_| tools.cast::<IXpsOMObjectFactory1>()?.CreatePackageFromStream1(&stream()?, true)?.cast())?;
    let documents = package.GetDocumentSequence()?.GetDocuments()?;
    let mut pages = Vec::new();
    for at in 0..documents.GetCount()? {
        let sheets = documents.GetAt(at)?.GetPageReferences()?;
        for at in 0..sheets.GetCount()? {
            let page = sheets.GetAt(at)?.GetPage()?;
            let size = page.GetPageDimensions()?;
            pages.push(Page { page, w: size.width, h: size.height });
        }
    }
    Ok(Sheets { pages, rasters: CoCreateInstance(&RASTERS, None, CLSCTX_INPROC_SERVER)? })
}

unsafe fn gather(parts: &IXpsOMVisualCollection, found: &mut Vec<(f32, f32, String)>) -> Result<()> {
    for at in 0..parts.GetCount()? {
        let part = parts.GetAt(at)?;
        if let Ok(glyphs) = part.cast::<IXpsOMGlyphs>() {
            let text = glyphs.GetUnicodeString()?;
            let origin = glyphs.GetOrigin()?;
            if !text.is_null() {
                let piece = text.to_string().unwrap_or_default();
                CoTaskMemFree(Some(text.0.cast()));
                if !piece.trim().is_empty() {
                    found.push((origin.x, origin.y, piece));
                }
            }
        } else if let Ok(canvas) = part.cast::<IXpsOMCanvas>() {
            gather(&canvas.GetVisuals()?, found)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws a file into a folder and prints its text: `XPS` and `XPS_OUT`.
    #[test]
    #[ignore]
    fn draw_one() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let sheets = Sheets::open(std::fs::read(std::env::var("XPS").unwrap()).unwrap()).unwrap();
        println!("{} pages, {:?}", sheets.count(), sheets.size(0));
        println!("{}", sheets.text(0));
        let begun = std::time::Instant::now();
        sheets.save(std::path::Path::new(&std::env::var("XPS_OUT").unwrap())).unwrap();
        println!("{:?}", begun.elapsed());
    }

    #[test]
    fn broken_files_are_refused() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        assert!(Sheets::open(b"PK\x03\x04".to_vec()).is_none());
    }
}
