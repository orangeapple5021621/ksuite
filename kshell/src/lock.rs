//! The picture behind Windows' lock and sign-in screens: the wallpaper, softened and dark
//! enough for the white letters that Windows writes on it.

use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Storage::StorageFile;
use windows::System::UserProfile::LockScreen;
use windows::Win32::Foundation::{E_FAIL, GENERIC_READ};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WIDEST: u32 = 2560;
/// The brightest a whole picture may be on average, 0 to 1.
const BRIGHTEST: f32 = 0.45;
/// Goes up when the pictures should look different, so they are made again.
const VERSION: u32 = 1;

/// `--lock-picture`: does nothing if the picture still belongs to the wallpaper.
pub fn dress() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let folder = kit::settings::folder();
    let (note, file) = (folder.join("lock.txt"), folder.join("lock.bmp"));
    let wallpaper = wallpaper().ok_or(E_FAIL)?;
    let changed = std::fs::metadata(&wallpaper).and_then(|about| about.modified())?;
    let made_from = format!("{VERSION} {} {changed:?}", wallpaper.display());
    if std::fs::read_to_string(&note).is_ok_and(|text| text == made_from) {
        return Ok(());
    }
    let mut picture = Picture::read(&wallpaper)?;
    picture.soften((picture.w / 300).max(1));
    picture.darken();
    picture.save(&file)?;
    let picture = StorageFile::GetFileFromPathAsync(&HSTRING::from(file.as_os_str()))?.join()?;
    LockScreen::SetImageFileAsync(&picture)?.join()?;
    // Windows keeps a copy of its own.
    let _ = std::fs::remove_file(&file);
    std::fs::write(note, made_from)?;
    Ok(())
}

fn wallpaper() -> Option<PathBuf> {
    let mut path = [0u16; 520];
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr() as *mut _), Default::default()).ok()? };
    let path = PathBuf::from(String::from_utf16_lossy(&path).trim_end_matches('\0'));
    path.is_file().then_some(path)
}

/// Blue, green, red and an unused byte for each pixel.
struct Picture {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
}

impl Picture {
    fn read(path: &Path) -> Result<Self> {
        unsafe {
            let maker: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let file = maker.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let frame = file.GetFrame(0)?;
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            let (wide, high) = (w.clamp(1, WIDEST), (h as u64 * w.clamp(1, WIDEST) as u64 / w.max(1) as u64).max(1) as u32);
            let scaled = maker.CreateBitmapScaler()?;
            scaled.Initialize(&frame, wide, high, WICBitmapInterpolationModeFant)?;
            let plain = maker.CreateFormatConverter()?;
            plain.Initialize(&scaled, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let mut bytes = vec![0; wide as usize * high as usize * 4];
            plain.CopyPixels(std::ptr::null(), wide * 4, &mut bytes)?;
            Ok(Self { w: wide as usize, h: high as usize, px: bytes.chunks_exact(4).map(|p| [p[0], p[1], p[2], 0]).collect() })
        }
    }

    fn save(&self, path: &Path) -> Result<()> {
        let mut canvas = kit::Canvas::exact(self.w as i32, self.h as i32);
        canvas.pixels_mut().iter_mut().zip(&self.px).for_each(|(out, p)| *out = u32::from_le_bytes([p[0], p[1], p[2], 255]));
        Ok(canvas.save(&path.to_string_lossy())?)
    }

    /// Three averages in a row come close to a soft lens.
    fn soften(&mut self, reach: usize) {
        for _ in 0..3 {
            for _ in 0..2 {
                let (w, h) = (self.w, self.h);
                let mut turned = vec![[0; 4]; w * h];
                for (y, line) in self.px.chunks_exact(w).enumerate() {
                    average(line, reach, |x, p| turned[x * h + y] = p);
                }
                (self.w, self.h, self.px) = (h, w, turned);
            }
        }
    }

    fn darken(&mut self) {
        let light = |p: &[u8; 4]| p[2] as f32 * 0.299 + p[1] as f32 * 0.587 + p[0] as f32 * 0.114;
        let mean = self.px.iter().map(light).sum::<f32>() / self.px.len().max(1) as f32 / 255.0;
        let share = (BRIGHTEST / mean.max(0.01)).min(1.0);
        // Bright pictures also get deeper shadows, or they would turn into plain grey.
        let table: [f32; 256] = std::array::from_fn(|v| (v as f32 / 255.0).powf(1.0 + 0.6 * (1.0 - share)) * share * 255.0);
        let (w, middle) = (self.w, self.h as f32 / 2.0);
        for (y, line) in self.px.chunks_exact_mut(w).enumerate() {
            let edge = 1.0 - 0.14 * ((y as f32 - middle) / middle).powi(2);
            line.iter_mut().flatten().for_each(|v| *v = (table[*v as usize] * edge) as u8);
        }
    }
}

/// Hands out the average of the `reach` pixels on both sides of each pixel.
fn average(line: &[[u8; 4]], reach: usize, mut put: impl FnMut(usize, [u8; 4])) {
    let last = line.len() - 1;
    let count = (reach * 2 + 1) as u32;
    let mut sum = [0u32; 4];
    let add = |sum: &mut [u32; 4], at: usize, on: bool| {
        for (sum, v) in sum.iter_mut().zip(line[at.min(last)]) {
            *sum = if on { *sum + v as u32 } else { *sum - v as u32 };
        }
    };
    (0..reach * 2 + 1).for_each(|i| add(&mut sum, i.saturating_sub(reach), true));
    for x in 0..line.len() {
        put(x, sum.map(|v| (v / count) as u8));
        add(&mut sum, x + reach + 1, true);
        add(&mut sum, x.saturating_sub(reach), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(v: u8) -> Picture {
        Picture { w: 90, h: 50, px: vec![[v, v, v, 0]; 90 * 50] }
    }

    #[test]
    fn white_letters_can_be_read_on_any_wallpaper() {
        for v in [0, 60, 110, 180, 255] {
            let mut picture = plain(v);
            picture.soften(3);
            assert!(picture.w == 90 && picture.px.iter().all(|p| p[0] == v), "softening keeps plain colours");
            picture.darken();
            let brightest = picture.px.iter().map(|p| p[1]).max().unwrap();
            assert!(brightest <= 116 && brightest <= v, "{v} became {brightest}");
            assert!(v > 110 || brightest == v, "dark pictures stay as they are");
        }
    }

    #[test]
    fn edges_are_softened() {
        let mut picture = plain(0);
        picture.px.iter_mut().enumerate().filter(|(i, _)| i % 90 > 44).for_each(|(_, p)| *p = [200; 4]);
        picture.soften(2);
        let row: Vec<u8> = picture.px[20 * 90..21 * 90].iter().map(|p| p[0]).collect();
        assert!(row[0] == 0 && row[89] == 200 && row.is_sorted() && (60..140).contains(&row[45]), "{row:?}");
    }

    /// `cargo test -p kshell lock_picture -- --ignored`: writes what the current wallpaper turns into.
    #[test]
    #[ignore = "reads the wallpaper and writes a picture"]
    fn lock_picture_of_the_wallpaper() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
        let start = std::time::Instant::now();
        let mut picture = Picture::read(&wallpaper().unwrap()).unwrap();
        picture.soften((picture.w / 300).max(1));
        picture.darken();
        println!("{}x{} in {:?}", picture.w, picture.h, start.elapsed());
        picture.save(&PathBuf::from(std::env::var("LOCK_OUT").unwrap())).unwrap();
    }
}
