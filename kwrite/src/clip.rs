//! What lies on the clipboard, or is carried here with the mouse.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::core::w;
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

/// The number that Windows gave to rich text.
pub fn rich() -> u16 {
    static KIND: OnceLock<u16> = OnceLock::new();
    *KIND.get_or_init(|| unsafe { RegisterClipboardFormatW(w!("Rich Text Format")) } as u16)
}

fn wish(kind: u16) -> FORMATETC {
    FORMATETC { cfFormat: kind, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

pub fn has(data: &IDataObject, kind: u16) -> bool {
    unsafe { data.QueryGetData(&wish(kind)) }.is_ok()
}

unsafe fn named(files: HDROP) -> Vec<PathBuf> {
    let count = DragQueryFileW(files, u32::MAX, None);
    let name = |at| {
        let mut units = vec![0; DragQueryFileW(files, at, None) as usize + 1];
        let length = DragQueryFileW(files, at, Some(&mut units)) as usize;
        String::from_utf16_lossy(&units[..length]).into()
    };
    (0..count).map(name).collect()
}

/// A picture that was copied, if no text was copied with it.
pub fn picture() -> Option<Vec<u8>> {
    let is_there = |kind: u32| unsafe { IsClipboardFormatAvailable(kind) }.is_ok();
    if is_there(rich() as u32) || is_there(CF_UNICODETEXT.0 as u32) {
        return None;
    }
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    if is_there(png) {
        return held(png, |bytes, _| Some(bytes.to_vec()));
    }
    if is_there(CF_HDROP.0 as u32) {
        let files = held(CF_HDROP.0 as u32, |_, data| Some(unsafe { named(HDROP(data.0)) }))?;
        return files.iter().find(|file| is_picture(file)).and_then(|file| std::fs::read(file).ok());
    }
    held(CF_DIB.0 as u32, |bytes, _| as_file(bytes))
}

pub fn is_picture(file: &Path) -> bool {
    const KINDS: [&str; 14] = ["png", "jpg", "jpeg", "jfif", "gif", "bmp", "dib", "webp", "tif", "tiff", "heic", "avif", "ico", "jxr"];
    file.extension().is_some_and(|ending| KINDS.iter().any(|kind| ending.eq_ignore_ascii_case(kind)))
}

fn held<T>(kind: u32, look: impl FnOnce(&[u8], HANDLE) -> Option<T>) -> Option<T> {
    unsafe {
        OpenClipboard(None).ok()?;
        let found = GetClipboardData(kind).ok().and_then(|data| {
            let memory = HGLOBAL(data.0);
            let start = GlobalLock(memory) as *const u8;
            let found = (!start.is_null()).then(|| std::slice::from_raw_parts(start, GlobalSize(memory))).and_then(|bytes| look(bytes, data));
            let _ = GlobalUnlock(memory);
            found
        });
        let _ = CloseClipboard();
        found
    }
}

/// A copied bitmap lacks the first lines that it has as a file.
fn as_file(bitmap: &[u8]) -> Option<Vec<u8>> {
    let number = |at: usize| bitmap.get(at..at + 4).map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap_or_default()));
    let (head, bits, how, colours) = (number(0)?, number(12)? >> 16, number(16)?, number(32)?);
    let table = match (bits, colours) {
        (1..=8, 0) => 4 << bits,
        (_, colours) => colours.min(256) * 4,
    };
    // Three numbers that say which bits are which colour.
    let masks = if how == 3 && head == 40 { 12 } else { 0 };
    let start = 14 + head.min(1024) + table + masks;
    let size = 14 + bitmap.len() as u32;
    Some([b"BM", &size.to_le_bytes()[..], &[0; 4], &start.to_le_bytes(), bitmap].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_bitmap_becomes_a_picture() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let mut bitmap = vec![0u8; 40];
        for (at, number) in [(0, 40u32), (4, 2), (8, 1), (12, 1 | 32 << 16), (20, 8)] {
            bitmap[at..at + 4].copy_from_slice(&number.to_le_bytes());
        }
        bitmap.extend([255, 0, 0, 0, 0, 0, 255, 0]);
        let picture = crate::picture::ready(as_file(&bitmap).unwrap(), None).unwrap();
        assert_eq!((picture.kind, picture.w, picture.h), (crate::model::Kind::Png, 30, 15));
        assert!(as_file(&[1, 2, 3]).is_none());
    }
}
