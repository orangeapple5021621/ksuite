//! Text in the alphabets that came before UTF-8, which old mails and help files are full of.

use windows::Win32::Globalization::{GetLocaleInfoW, MultiByteToWideChar, LOCALE_IDEFAULTANSICODEPAGE, LOCALE_RETURN_NUMBER, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};

const WESTERN: u32 = 1252;
const UTF_8: u32 = 65001;

/// Windows' number for an alphabet, by the name it has in mails and web pages.
fn page_of(name: &str) -> Option<u32> {
    let name = name.trim().trim_matches(['"', '\'']).to_lowercase().replace('_', "-");
    let number = |start: &str| name.strip_prefix(start).and_then(|rest| rest.parse::<u32>().ok());
    if let Some(page) = number("windows-").or(number("cp")).or(number("ibm")).or(number("x-cp")) {
        return Some(page);
    }
    // The first one differs from Windows' only where it has nothing to show.
    if let Some(part) = number("iso-8859-").or(number("iso8859-")) {
        return Some(if part == 1 { WESTERN } else { 28590 + part });
    }
    Some(match name.as_str() {
        "utf-8" | "utf8" => UTF_8,
        "us-ascii" | "ascii" | "latin1" | "latin-1" | "iso-8859-1-windows-3.1-latin-1" => WESTERN,
        "utf-7" => 65000,
        "koi8-r" => 20866,
        "koi8-u" => 21866,
        "gb2312" | "gbk" | "x-gbk" => 936,
        "gb18030" => 54936,
        "hz-gb-2312" => 52936,
        "big5" | "big5-hkscs" => 950,
        "shift-jis" | "sjis" | "x-sjis" => 932,
        "euc-jp" => 20932,
        "iso-2022-jp" => 50220,
        "euc-kr" => 51949,
        "ks-c-5601-1987" | "korean" => 949,
        "macintosh" => 10000,
        "tis-620" => 874,
        _ => return None,
    })
}

/// The alphabet that Windows used where a language is spoken.
pub fn of_language(language: u32) -> u32 {
    let mut page = [0u16; 2];
    let _ = unsafe { GetLocaleInfoW(language & 0xFFFF, LOCALE_IDEFAULTANSICODEPAGE | LOCALE_RETURN_NUMBER, Some(&mut page)) };
    Some(page[0] as u32).filter(|page| *page != 0).unwrap_or(WESTERN)
}

fn turned(bytes: &[u8], page: u32) -> Option<String> {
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

/// Text that says itself what it is written in, or is what is `usual` where it comes from.
fn sure(bytes: &[u8]) -> Option<String> {
    let wide = |of: &[u8], join: fn([u8; 2]) -> u16| String::from_utf16_lossy(&of.chunks_exact(2).map(|pair| join([pair[0], pair[1]])).collect::<Vec<_>>());
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => Some(String::from_utf8_lossy(rest).into_owned()),
        [0xFF, 0xFE, rest @ ..] => Some(wide(rest, u16::from_le_bytes)),
        [0xFE, 0xFF, rest @ ..] => Some(wide(rest, u16::from_be_bytes)),
        _ => None,
    }
}

/// `name` is what the file says about itself. Many are wrong, or say nothing.
pub fn decode(bytes: &[u8], name: Option<&str>, usual: u32) -> String {
    if let Some(text) = sure(bytes) {
        return text;
    }
    let told = name.and_then(page_of);
    if told.is_none_or(|page| page == UTF_8 || page == WESTERN) {
        if let Ok(text) = std::str::from_utf8(bytes) {
            return text.into();
        }
    }
    let page = told.filter(|page| *page != UTF_8).unwrap_or(usual);
    turned(bytes, page).or_else(|| turned(bytes, WESTERN)).unwrap_or_default()
}

/// A web page, which says near its beginning what it is written in.
pub fn decode_page(bytes: &[u8], told: Option<&str>, usual: u32) -> String {
    const NEAR: usize = 2048;
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(NEAR)]).to_lowercase();
    let inside = start.split_once("charset=").map(|(_, rest)| rest.trim_start_matches(['"', '\'', ' ']).split(['"', '\'', ' ', '>', ';', '/']).next().unwrap_or_default());
    decode(bytes, told.or(inside), usual)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_alphabets_are_read() {
        assert_eq!(decode(b"Gr\xFC\xDFe", Some("ISO-8859-1"), WESTERN), "Grüße");
        assert_eq!(decode(b"\xCF\xF0\xE8\xE2\xE5\xF2", Some("windows-1251"), WESTERN), "Привет");
        assert_eq!(decode(b"\x1B$B$3$s\x1B(B", Some("iso-2022-jp"), WESTERN), "こん");
        assert_eq!(decode(b"\xCF\xF0\xE8", None, 1251), "При");
        assert_eq!(decode("Grüße".as_bytes(), Some("us-ascii"), WESTERN), "Grüße");
        assert_eq!(decode(b"\xFF\xFEa\0b\0", None, WESTERN), "ab");
        assert_eq!(decode(b"\x80 5", Some("nonsense"), WESTERN), "€ 5");
        assert_eq!(of_language(0x419), 1251);
    }

    #[test]
    fn pages_say_what_they_are_written_in() {
        assert_eq!(decode_page(b"<META content='text/html; charset=windows-1251'>\xCF\xF0", None, WESTERN), "<META content='text/html; charset=windows-1251'>Пр");
    }
}
