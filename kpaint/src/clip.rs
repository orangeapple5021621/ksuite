//! Pictures from the clipboard and onto it.

use crate::files::{self, Found};
use windows::core::w;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;

const DIB: u32 = 8;
const DIBV5: u32 = 17;
const FILES: u32 = 15;

fn png_kind() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

unsafe fn bytes_of(kind: u32) -> Option<Vec<u8>> {
    let memory = HGLOBAL(GetClipboardData(kind).ok()?.0);
    let from = GlobalLock(memory) as *const u8;
    if from.is_null() {
        return None;
    }
    let bytes = std::slice::from_raw_parts(from, GlobalSize(memory)).to_vec();
    let _ = GlobalUnlock(memory);
    Some(bytes)
}

/// Puts the head of a file in front of a picture as programs hand it over.
fn as_file(dib: &[u8]) -> Option<Vec<u8>> {
    let word = |at: usize| dib.get(at..at + 4).map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()));
    let (head, bits, packed, colours) = (word(0)?, word(12)? >> 16, word(16)?, word(32)?);
    let colours = if bits <= 8 && colours == 0 { 1 << bits } else { colours };
    let masks = if head == 40 && packed == 3 { 12 } else { 0 };
    let start = 14 + head + masks + colours * 4;
    let mut file = b"BM".to_vec();
    [dib.len() as u32 + 14, 0, start].iter().for_each(|x| file.extend(x.to_le_bytes()));
    file.extend(dib);
    Some(file)
}

pub fn has_picture() -> bool {
    unsafe { [png_kind(), DIB, FILES].into_iter().any(|kind| IsClipboardFormatAvailable(kind).is_ok()) }
}

/// How large the picture on the clipboard is, without reading all of it.
pub fn size() -> Option<(usize, usize)> {
    unsafe {
        OpenClipboard(None).ok()?;
        let found = if IsClipboardFormatAvailable(DIB).is_ok() { bytes_of(DIB) } else { None };
        let _ = CloseClipboard();
        let head = found?;
        let number = |at: usize| Some(i32::from_le_bytes(head.get(at..at + 4)?.try_into().ok()?).unsigned_abs() as usize);
        Some((number(4)?, number(8)?)).filter(|(w, h)| (1..65_536).contains(w) && (1..65_536).contains(h))
    }
}

/// The picture on the clipboard, or that in the first file there.
pub fn paste(owner: HWND) -> Option<Found> {
    let (mut found, mut path) = (None, None);
    unsafe {
        OpenClipboard(Some(owner)).ok()?;
        for (kind, is_dib) in [(png_kind(), false), (DIBV5, true), (DIB, true)] {
            if IsClipboardFormatAvailable(kind).is_ok() {
                found = bytes_of(kind).and_then(|bytes| files::decode(&if is_dib { as_file(&bytes)? } else { bytes }).ok());
                if found.is_some() {
                    break;
                }
            }
        }
        if found.is_none() && IsClipboardFormatAvailable(FILES).is_ok() {
            path = GetClipboardData(FILES).ok().and_then(|data| {
                let mut name = vec![0; 1024];
                let long = windows::Win32::UI::Shell::DragQueryFileW(windows::Win32::UI::Shell::HDROP(data.0), 0, Some(&mut name));
                (long > 0).then(|| std::path::PathBuf::from(String::from_utf16_lossy(&name[..long as usize])))
            });
        }
        let _ = CloseClipboard();
    }
    let from_file = || {
        let picture = files::open(&path?).ok()?;
        let (w, h) = (picture.state.w, picture.state.h);
        Some(Found { w, h, px: picture.state.merged(picture.whole()), dpi: picture.dpi })
    };
    let mut found = found.or_else(from_file)?;
    // Some programs leave the transparency empty although everything is meant to be seen.
    if found.px.iter().all(|p| p >> 24 == 0) {
        found.px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
    }
    Some(found)
}

/// Both as a PNG, which keeps what is transparent, and as the old kind that everybody reads.
pub fn copy(owner: HWND, w: usize, h: usize, px: &[u32]) -> bool {
    let solid = files::Choices { solid: true, ..Default::default() };
    let picture = crate::picture::Picture::from_pixels(w, h, px, "");
    let (Ok(png), Ok(bmp)) = (files::png(w, h, px, 96.0), files::bytes("bmp", &picture.state, picture.whole(), &solid, 96.0)) else { return false };
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let put = |kind: u32, bytes: &[u8]| {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory) as *mut u8, bytes.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(kind, Some(HANDLE(memory.0)))
        };
        let done = put(png_kind(), &png).is_ok() | put(DIB, &bmp[14..]).is_ok();
        let _ = CloseClipboard();
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_without_the_head_of_a_file_are_read() {
        let px: Vec<u32> = (0..40).map(|i| 0xFF00_0000 | i * 0x03_0507).collect();
        let picture = crate::picture::Picture::from_pixels(8, 5, &px, "");
        for solid in [true, false] {
            let bmp = files::bytes("bmp", &picture.state, picture.whole(), &files::Choices { solid, ..Default::default() }, 96.0).unwrap();
            let found = files::decode(&as_file(&bmp[14..]).unwrap()).unwrap();
            assert_eq!((found.w, found.h, found.px), (8, 5, px.clone()));
        }
        assert!(as_file(&[1, 2, 3]).is_none());
    }
}
