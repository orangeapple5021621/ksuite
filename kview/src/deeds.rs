//! What one can do with a picture besides looking at it.

use crate::load::Picture;
use std::path::Path;
use std::process::Command;
use windows::core::{w, Interface, Result, HSTRING};
use windows::Win32::Foundation::{GlobalFree, E_NOTIMPL, HANDLE, HWND};
use windows::Win32::Storage::EnhancedStorage::PKEY_Photo_Orientation;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP};
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;

/// How a camera was held, and how that is written after another quarter clockwise.
const QUARTER: [u32; 9] = [6, 6, 7, 8, 5, 2, 3, 4, 1];

/// Writes into the file that it is to be seen turned. Nothing of the picture itself is touched, so nothing is lost.
/// Of the kinds that have a place for that, only these are read right by other programs.
pub fn turn_file(path: &Path, quarters: u32) -> Result<()> {
    if !["jpg", "jpeg", "jfif", "tif", "tiff", "heic", "heif", "jxr"].contains(&kpaint::files::kind(path).as_str()) {
        return Err(E_NOTIMPL.into());
    }
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreFromParsingName(&HSTRING::from(path), None, GPS_READWRITE)?;
        store.cast::<IPropertyStoreCapabilities>()?.IsPropertyWritable(&PKEY_Photo_Orientation).ok()?;
        let held = u32::try_from(&store.GetValue(&PKEY_Photo_Orientation)?).unwrap_or(1).min(8);
        let held = (0..quarters).fold(held, |held, _| QUARTER[held as usize]);
        store.SetValue(&PKEY_Photo_Orientation, &PROPVARIANT::from(held as u16))?;
        store.Commit()
    }
}

/// Writes the file anew, for kinds that have no such place.
pub fn save_turned(path: &Path, quarters: u32) -> std::io::Result<()> {
    let mut found = kpaint::files::look(path)?;
    for _ in 0..quarters {
        let (w, h) = (found.h, found.w);
        found.px = (0..w * h).map(|i| found.px[(found.h - 1 - i % w) * found.w + i / w]).collect();
        (found.w, found.h) = (w, h);
    }
    kpaint::files::keep(path, &found)
}

/// Copies the file, for folders and chats, and what is seen of it, for programs that draw.
pub fn copy(owner: HWND, picture: &Picture) -> bool {
    let head = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
    let mut file = unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of_val(&head)) }.to_vec();
    file.extend(HSTRING::from(picture.path.as_path()).iter().chain(&[0, 0]).flat_map(|unit| unit.to_le_bytes()));
    put(owner, &[(CF_HDROP.0 as u32, &file), (CF_DIB.0 as u32, &as_dib(picture))])
}

/// Pixels as every program understands them: from the bottom up, on white.
fn as_dib(picture: &Picture) -> Vec<u8> {
    let whole = &picture.levels[0];
    let mut dib = Vec::with_capacity(40 + whole.px.len() * 4);
    for number in [40, whole.w as u32, whole.h as u32, 1 | 32 << 16, 0, (whole.px.len() * 4) as u32, 3780, 3780, 0, 0] {
        dib.extend(number.to_le_bytes());
    }
    for row in whole.px.chunks_exact(whole.w).rev() {
        // The alpha is multiplied in already, so white only fills up what is missing.
        dib.extend(row.iter().flat_map(|p| (p + (255 - (p >> 24)) * 0x0001_0101 | 0xFF00_0000).to_le_bytes()));
    }
    dib
}

fn put(owner: HWND, all: &[(u32, &[u8])]) -> bool {
    /// Another program may be looking at it just now.
    const TRIES: u32 = 10;
    unsafe {
        if !(0..TRIES).any(|_| OpenClipboard(Some(owner)).inspect_err(|_| std::thread::sleep(std::time::Duration::from_millis(15))).is_ok()) {
            return false;
        }
        let _ = EmptyClipboard();
        let done = all.iter().filter(|(kind, bytes)| {
            let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return false };
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory).cast(), bytes.len());
            let _ = GlobalUnlock(memory);
            let taken = SetClipboardData(*kind, Some(HANDLE(memory.0))).is_ok();
            if !taken {
                let _ = GlobalFree(Some(memory));
            }
            taken
        }).count();
        let _ = CloseClipboard();
        done == all.len()
    }
}

/// Another program of the suite does it, if it is there.
fn hand_to(program: &str, words: &[&str], path: &Path) -> bool {
    kit::sibling(program).is_some_and(|program| Command::new(program).args(words).arg(path).spawn().is_ok())
}

pub fn edit(path: &Path) -> bool {
    hand_to("kpaint.exe", &[], path)
}

pub fn print(path: &Path) -> bool {
    hand_to("kprint.exe", &[], path)
}

pub fn put_on_desktop(path: &Path) -> bool {
    hand_to("kshell.exe", &["--wallpaper"], path)
}

/// Shows what Windows knows about it.
pub fn properties(owner: HWND, path: &Path) {
    if !hand_to("ksettings.exe", &["--file"], path) {
        let _ = unsafe { SHObjectProperties(Some(owner), SHOP_FILEPATH, &HSTRING::from(path), w!("")) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Level;

    #[test]
    fn quarters_go_around() {
        for held in 1..=8u32 {
            let once = |held: u32| QUARTER[held as usize];
            assert_eq!(once(once(once(once(held)))), held);
            assert_ne!(once(once(held)), held);
        }
        assert_eq!((QUARTER[1], QUARTER[6], QUARTER[3], QUARTER[8]), (6, 3, 8, 1), "as cameras write them");
    }

    #[test]
    fn copies_stand_on_white() {
        let levels = vec![Level::new(1, 2, vec![0x80FF_0000, 0xFF12_3456])];
        let dib = as_dib(&Picture { path: "x.png".into(), levels, film: None, is_clear: true, bytes: 0, changed: 0 });
        assert_eq!((dib.len(), &dib[40..44], &dib[44..]), (48, &[0x56, 0x34, 0x12, 0xFF][..], &[0x7F, 0x7F, 0xFF, 0xFF][..]));
    }

    /// A file says how it was held, and the picture comes out that way.
    #[test]
    fn a_turned_file_is_read_turned() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let path = std::env::temp_dir().join(format!("kview turn {}.jpg", std::process::id()));
        let px: Vec<u32> = (0..32 * 16).map(|i| if i % 32 < 16 && i / 32 < 8 { 0xFFFF_0000 } else { 0xFF00_00FF }).collect();
        kpaint::files::keep(&path, &kpaint::files::Found { w: 32, h: 16, px, dpi: 96.0 }).unwrap();
        // Where the red corner is after each quarter: the first pixel, or the last one of the first row, and so on.
        for (size, corner) in [((16, 32), 1), ((32, 16), 2), ((16, 32), 3), ((32, 16), 0)] {
            turn_file(&path, 1).unwrap();
            let found = kpaint::files::look(&path).unwrap();
            assert_eq!((found.w, found.h), size);
            let is_red = |x: usize, y: usize| found.px[y * found.w + x] >> 16 & 255 > 150;
            let (right, down) = (found.w - 2, found.h - 2);
            assert_eq!([is_red(1, 1), is_red(right, 1), is_red(right, down), is_red(1, down)].iter().position(|red| *red), Some(corner));
        }
        let png = path.with_extension("png");
        kpaint::files::keep(&png, &kpaint::files::Found { w: 2, h: 1, px: vec![0xFFFF_0000, 0x8000_00FF], dpi: 96.0 }).unwrap();
        assert!(turn_file(&png, 1).is_err());
        save_turned(&png, 1).unwrap();
        let found = kpaint::files::look(&png).unwrap();
        assert_eq!((found.w, found.h, found.px), (1, 2, vec![0xFFFF_0000, 0x8000_00FF]));
        std::fs::remove_file(png).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
