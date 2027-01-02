//! Frames of a GIF, read by Windows.

use kpaint::files::Found;
use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::*;

pub struct Gif {
    /// The thread that opens it is not the one that plays it.
    bytes: Vec<u8>,
    decoder: Option<IWICBitmapDecoder>,
    count: u32,
    at: u32,
    size: (usize, usize),
    canvas: Vec<u32>,
    /// What has to be undone before the next frame comes.
    undo: Undo,
}

unsafe impl Send for Gif {}

enum Undo {
    Nothing,
    Clear([usize; 4]),
    Back(Vec<u32>),
}

impl Gif {
    /// None if there is nothing that moves.
    pub fn open(bytes: Vec<u8>) -> Option<Self> {
        Self::begin(bytes).ok().filter(|gif| gif.count > 1)
    }

    /// The next frame as it is seen, from the start again after the last one.
    pub fn next(&mut self) -> Option<(Found, u32)> {
        unsafe { self.draw() }.ok()
    }

    fn begin(bytes: Vec<u8>) -> Result<Self> {
        let mut gif = Self { bytes, decoder: None, count: 0, at: 0, size: (0, 0), canvas: Vec::new(), undo: Undo::Nothing };
        unsafe {
            let decoder = gif.decoder()?;
            gif.count = decoder.GetFrameCount()?;
            let about = decoder.GetMetadataQueryReader()?;
            gif.size = (number(&about, w!("/logscrdesc/Width")) as usize, number(&about, w!("/logscrdesc/Height")) as usize);
        }
        gif.decoder = None;
        Ok(gif)
    }

    unsafe fn decoder(&mut self) -> Result<IWICBitmapDecoder> {
        if self.decoder.is_none() {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = tools.CreateStream()?;
            stream.InitializeFromMemory(&self.bytes)?;
            self.decoder = Some(tools.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?);
        }
        Ok(self.decoder.clone().unwrap())
    }

    unsafe fn draw(&mut self) -> Result<(Found, u32)> {
        let decoder = self.decoder()?;
        if self.at == 0 {
            (self.canvas, self.undo) = (vec![0; self.size.0 * self.size.1], Undo::Nothing);
        }
        match std::mem::replace(&mut self.undo, Undo::Nothing) {
            Undo::Nothing => {}
            Undo::Back(before) => self.canvas = before,
            Undo::Clear([x, y, w, h]) => (y..y + h).for_each(|y| self.canvas[y * self.size.0 + x..][..w].fill(0)),
        }
        let frame = decoder.GetFrame(self.at)?;
        self.at = (self.at + 1) % self.count;
        let about = frame.GetMetadataQueryReader()?;
        let (left, top) = (number(&about, w!("/imgdesc/Left")) as usize, number(&about, w!("/imgdesc/Top")) as usize);
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &frame.cast::<IWICBitmapSource>()?)?;
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h)?;
        let mut px = vec![0u32; (w * h) as usize];
        source.CopyPixels(std::ptr::null(), w * 4, std::slice::from_raw_parts_mut(px.as_mut_ptr().cast(), px.len() * 4))?;
        let (wide, tall) = ((w as usize).min(self.size.0.saturating_sub(left)), (h as usize).min(self.size.1.saturating_sub(top)));
        self.undo = match number(&about, w!("/grctlext/Disposal")) {
            2 if wide * tall > 0 => Undo::Clear([left, top, wide, tall]),
            3 => Undo::Back(self.canvas.clone()),
            _ => Undo::Nothing,
        };
        for y in 0..if wide > 0 { tall } else { 0 } {
            let row = &mut self.canvas[(top + y) * self.size.0 + left..][..wide];
            row.iter_mut().zip(&px[y * w as usize..]).filter(|(_, new)| **new >> 24 != 0).for_each(|(p, new)| *p = *new);
        }
        let ms = number(&about, w!("/grctlext/Delay")) * 10;
        Ok((Found { w: self.size.0, h: self.size.1, px: self.canvas.clone(), dpi: 96.0 }, ms))
    }
}

unsafe fn number(about: &IWICMetadataQueryReader, name: PCWSTR) -> u32 {
    let mut value = PROPVARIANT::default();
    let _ = about.GetMetadataByName(name, &mut value);
    u32::try_from(&value).unwrap_or(0)
}
