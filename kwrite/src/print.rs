//! Hands whole sheets, as drawings, to the suite's own printing.

use crate::model::{Sheet, INCH};
use crate::page::Page;
use std::path::{Path, PathBuf};
use windows::core::{w, Error, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Printing::GetDefaultPrinterW;

/// Returns what went wrong, if anything did.
pub fn print(page: Page, sheet: &Sheet, name: &str) -> Option<&'static str> {
    hand_in(name, |folder| draw(page, sheet, folder).map(|_| ()))
}

/// Has sheets drawn into a folder, and gives them to what prints.
pub fn hand_in(name: &str, draw: impl FnOnce(&Path) -> Result<()>) -> Option<&'static str> {
    const FAILED: Option<&str> = Some("It could not be printed");
    let Some(program) = kit::sibling("kprint.exe") else { return Some("The part of K Suite that prints is missing") };
    let moment = std::time::SystemTime::now().duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis();
    let all = std::env::temp_dir().join("K Suite print");
    sweep(&all);
    let folder = all.join(format!("{moment}-{}", std::process::id()));
    if std::fs::create_dir_all(&folder).is_err() || draw(&folder).is_err() {
        let _ = std::fs::remove_dir_all(&folder);
        return FAILED;
    }
    let started = std::process::Command::new(program).args(["--once", "--name", name]).arg(&folder).spawn();
    if started.is_err() { FAILED } else { None }
}

/// The printing deletes its sheets itself, unless it came to a sudden end. Nobody prints for a whole day.
fn sweep(all: &Path) {
    let is_old = |entry: &std::fs::DirEntry| {
        let changed = entry.metadata().and_then(|about| about.modified()).ok();
        changed.and_then(|moment| moment.elapsed().ok()).is_some_and(|age| age.as_secs() > 24 * 60 * 60)
    };
    let old = std::fs::read_dir(all).into_iter().flatten().flatten().filter(is_old);
    old.for_each(|entry| _ = std::fs::remove_dir_all(entry.path()));
}

/// What the letters are measured with: the usual printer, whose dots are fine, or the screen where there is none.
struct Ruler(HDC);

impl Ruler {
    fn new() -> Self {
        unsafe {
            let (mut name, mut length) = ([0u16; 512], 512);
            let has_printer = GetDefaultPrinterW(Some(PWSTR(name.as_mut_ptr())), &mut length).as_bool();
            let printer = if has_printer { CreateICW(w!("WINSPOOL"), PCWSTR(name.as_ptr()), None, None) } else { HDC::default() };
            Self(if printer.is_invalid() { CreateICW(w!("DISPLAY"), None, None, None) } else { printer })
        }
    }

    fn ask(&self, what: GET_DEVICE_CAPS_INDEX) -> i64 {
        unsafe { GetDeviceCaps(Some(self.0), what) }.max(1) as i64
    }
}

impl Drop for Ruler {
    fn drop(&mut self) {
        let _ = unsafe { DeleteDC(self.0) };
    }
}

/// Writes what is drawn on a sheet of paper into a file.
fn sheet(ruler: &Ruler, (w, h): (i32, i32), file: &Path, draw: impl FnOnce(HDC)) -> Result<()> {
    // A drawing counts in what its device says of itself, which is not what an inch really is.
    let long = |twips: i32, dots, whole, millimetres| (twips as i64 * ruler.ask(dots) / INCH as i64 * ruler.ask(millimetres) * 100 / ruler.ask(whole)) as i32;
    let frame = RECT { left: 0, top: 0, right: long(w, LOGPIXELSX, HORZRES, HORZSIZE), bottom: long(h, LOGPIXELSY, VERTRES, VERTSIZE) };
    let real = |twips: i32| (twips as i64 * 2540 / INCH as i64) as i32;
    let about = HSTRING::from(format!("K Suite\0{} {}\0\0", real(w), real(h)));
    unsafe {
        let to = CreateEnhMetaFileW(Some(ruler.0), &HSTRING::from(file), Some(&frame), &about);
        if to.is_invalid() {
            return Err(Error::from_thread());
        }
        // Kept in the drawing: pictures that are shown smaller would get dark rows otherwise.
        SetStretchBltMode(to, HALFTONE);
        draw(to);
        let _ = DeleteEnhMetaFile(Some(CloseEnhMetaFile(to)));
    }
    Ok(())
}

fn file_of(folder: &Path, at: usize) -> PathBuf {
    folder.join(format!("{at:05}.emf"))
}

/// Draws every sheet into a file of its own, and returns how many there are.
pub fn draw(page: Page, paper: &Sheet, folder: &Path) -> Result<usize> {
    let ruler = Ruler::new();
    let (mut from, mut count, end) = (0, 0, page.length());
    let result = loop {
        let mut next = from;
        if let Err(error) = sheet(&ruler, (paper.w, paper.h), &file_of(folder, count), |to| next = page.print(to, ruler.0, paper, from, true)) {
            break Err(error);
        }
        count += 1;
        if next <= from || next >= end {
            break Ok(count);
        }
        from = next;
    };
    page.printed();
    result
}

/// Draws one that is a picture already: its pixels, how many there are, and how large it is on paper.
pub fn draw_picture(pixels: &[u32], (w, h): (i32, i32), size: (i32, i32), folder: &Path, at: usize) -> Result<()> {
    let ruler = Ruler::new();
    // Three bytes are enough for each, and rows end at whole words.
    let long = (w as usize * 3).next_multiple_of(4);
    let mut bytes = vec![0u8; long * h as usize];
    for (row, line) in bytes.chunks_exact_mut(long).zip(pixels.chunks_exact(w as usize)) {
        row.chunks_exact_mut(3).zip(line).for_each(|(to, pixel)| to.copy_from_slice(&pixel.to_le_bytes()[..3]));
    }
    let about = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 24, ..Default::default() }, ..Default::default() };
    let dots = |twips: i32, each| (twips as i64 * ruler.ask(each) / INCH as i64) as i32;
    let (across, down) = (dots(size.0, LOGPIXELSX), dots(size.1, LOGPIXELSY));
    sheet(&ruler, size, &file_of(folder, at), |to| _ = unsafe { StretchDIBits(to, 0, 0, across, down, 0, 0, w, h, Some(bytes.as_ptr().cast()), &about, DIB_RGB_COLORS, SRCCOPY) })
}
