//! Text in the letters that programs used before Unicode, by Windows' numbers for them.

use windows::core::{BOOL, PCSTR};
use windows::Win32::Globalization::*;

pub const WESTERN: u32 = 1252;

/// What the programs of this country used. Where Windows has UTF-8 for it, the rest is Western.
pub fn usual() -> u32 {
    match unsafe { GetACP() } {
        CP_UTF8 => WESTERN,
        page => page,
    }
}

/// The same for a language, by Windows' number for that.
pub fn of_language(language: u32) -> u32 {
    let mut page = [0u16; 2];
    let _ = unsafe { GetLocaleInfoW(language & 0xFFFF, LOCALE_IDEFAULTANSICODEPAGE | LOCALE_RETURN_NUMBER, Some(&mut page)) };
    Some(page[0] as u32).filter(|page| *page != 0).unwrap_or(WESTERN)
}

/// None if nobody knows these letters.
pub fn read(page: u32, bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    unsafe {
        let count = MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None);
        let mut units = vec![0; usize::try_from(count).ok().filter(|count| *count > 0)?];
        MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut units));
        Some(String::from_utf16_lossy(&units))
    }
}

/// None if these letters cannot write the text.
pub fn write(page: u32, text: &str) -> Option<Vec<u8>> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut bytes = vec![0; units.len() * 2];
    let mut lost = BOOL(0);
    let count = unsafe { WideCharToMultiByte(page, WC_NO_BEST_FIT_CHARS, &units, Some(&mut bytes), PCSTR::null(), Some(&mut lost)) };
    bytes.truncate(count.max(0) as usize);
    (!lost.as_bool() && (count > 0 || units.is_empty())).then_some(bytes)
}
