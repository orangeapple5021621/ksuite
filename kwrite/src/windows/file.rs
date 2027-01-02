//! How files are replaced and held here.

use std::fs::{File, OpenOptions};
use std::io::Result;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IPAPERSIZE, LOCALE_RETURN_NUMBER};
use windows::Win32::Storage::FileSystem::{ReplaceFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, REPLACE_FILE_FLAGS};

/// Whether Letter is the usual paper where the user lives, and not A4.
pub fn is_letter_country() -> bool {
    const LETTER: u32 = 1;
    let mut paper = [0u16; 2];
    let _ = unsafe { GetLocaleInfoEx(None, LOCALE_IPAPERSIZE | LOCALE_RETURN_NUMBER, Some(&mut paper)) };
    paper[0] as u32 == LETTER
}

/// Puts a new file in the place of an old one.
pub fn replace(path: &Path, new: &Path) -> Result<()> {
    Ok(unsafe { ReplaceFileW(&HSTRING::from(path), &HSTRING::from(new), PCWSTR::null(), REPLACE_FILE_FLAGS(0), None, None) }?)
}

/// Opens a draft for this program alone.
pub fn hold(path: &Path, is_new: bool) -> Result<File> {
    OpenOptions::new().write(true).create(is_new).truncate(false).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0).open(path)
}
