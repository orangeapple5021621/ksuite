//! Hands whole sheets, as drawings, to the suite's own printing.

use crate::model::{Sheet, INCH};
use crate::page::Page;
use std::path::Path;
use windows::core::{w, Error, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Printing::GetDefaultPrinterW;

/// Returns what went wrong, if anything did.
pub fn print(page: Page, sheet: &Sheet, name: &str) -> Option<&'static str> {
    const FAILED: Option<&str> = Some("It could not be printed");
    let Some(program) = kit::sibling("kprint.exe") else { return Some("The part of K Suite that prints is missing") };
    let moment = std::time::SystemTime::now().duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis();
    let all = std::env::temp_dir().join("K Suite print");
    sweep(&all);
    let folder = all.join(format!("{moment}-{}", std::process::id()));
    if std::fs::create_dir_all(&folder).is_err() || draw(page, sheet, &folder).is_err() {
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

/// Draws every sheet into a file of its own, and returns how many there are.
pub fn draw(page: Page, sheet: &Sheet, folder: &Path) -> Result<usize> {
    let ruler = Ruler::new();
    // A drawing counts in what its device says of itself, which is not what an inch really is.
    let long = |twips: i32, dots, whole, millimetres| (twips as i64 * ruler.ask(dots) / INCH as i64 * ruler.ask(millimetres) * 100 / ruler.ask(whole)) as i32;
    let frame = RECT { left: 0, top: 0, right: long(sheet.w, LOGPIXELSX, HORZRES, HORZSIZE), bottom: long(sheet.h, LOGPIXELSY, VERTRES, VERTSIZE) };
    let real = |twips: i32| (twips as i64 * 2540 / INCH as i64) as i32;
    let about = HSTRING::from(format!("K Suite\0{} {}\0\0", real(sheet.w), real(sheet.h)));
    let (mut from, mut count, end) = (0, 0, page.length());
    let result = loop {
        let file = HSTRING::from(folder.join(format!("{count:05}.emf")).as_path());
        let drawn = unsafe {
            let to = CreateEnhMetaFileW(Some(ruler.0), &file, Some(&frame), &about);
            if to.is_invalid() {
                break Err(Error::from_thread());
            }
            // Kept in the drawing: pictures that are shown smaller would get dark rows otherwise.
            SetStretchBltMode(to, HALFTONE);
            let next = page.print(to, ruler.0, sheet, from, true);
            let _ = DeleteEnhMetaFile(Some(CloseEnhMetaFile(to)));
            next
        };
        count += 1;
        if drawn <= from || drawn >= end {
            break Ok(count);
        }
        from = drawn;
    };
    page.printed();
    result
}
