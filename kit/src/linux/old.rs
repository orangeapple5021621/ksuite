//! Text in the letters that programs used before Unicode, by Windows' numbers for them.

use encoding_rs::*;

pub const WESTERN: u32 = 1252;

fn letters(page: u32) -> Option<&'static Encoding> {
    Some(match page {
        0 | 1252 | 28591 => WINDOWS_1252,
        866 => IBM866,
        874 | 28601 => WINDOWS_874,
        932 => SHIFT_JIS,
        936 => GBK,
        949 | 51949 => EUC_KR,
        950 => BIG5,
        1250 => WINDOWS_1250,
        1251 => WINDOWS_1251,
        1253 => WINDOWS_1253,
        1254 => WINDOWS_1254,
        1255 => WINDOWS_1255,
        1256 => WINDOWS_1256,
        1257 => WINDOWS_1257,
        1258 => WINDOWS_1258,
        10000 => MACINTOSH,
        20866 => KOI8_R,
        20932 | 51932 => EUC_JP,
        21866 => KOI8_U,
        28592 => ISO_8859_2,
        28593 => ISO_8859_3,
        28594 => ISO_8859_4,
        28595 => ISO_8859_5,
        28596 => ISO_8859_6,
        28597 => ISO_8859_7,
        28598 => ISO_8859_8,
        28599 => WINDOWS_1254,
        28603 => ISO_8859_13,
        28605 => ISO_8859_15,
        50220 => ISO_2022_JP,
        54936 => GB18030,
        65001 => UTF_8,
        _ => return None,
    })
}

/// What the programs of this country used.
pub fn usual() -> u32 {
    let language = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty())).unwrap_or_default();
    of_name(&language)
}

fn of_name(language: &str) -> u32 {
    match language.get(..2).unwrap_or_default() {
        "pl" | "cs" | "sk" | "hu" | "ro" | "hr" | "sl" | "sq" | "bs" => 1250,
        "ru" | "uk" | "be" | "bg" | "sr" | "mk" | "kk" => 1251,
        "el" => 1253,
        "tr" | "az" => 1254,
        "he" => 1255,
        "ar" | "fa" | "ur" => 1256,
        "et" | "lv" | "lt" => 1257,
        "vi" => 1258,
        "th" => 874,
        "ja" => 932,
        "ko" => 949,
        "zh" if ["_TW", "_HK"].iter().any(|place| language.contains(place)) => 950,
        "zh" => 936,
        _ => WESTERN,
    }
}

/// The same for a language, by Windows' number for that.
pub fn of_language(language: u32) -> u32 {
    of_name(match language & 0x3FF {
        0x01 => "ar",
        0x02 => "bg",
        0x04 if matches!(language, 0x0404 | 0x0C04) => "zh_TW",
        0x04 => "zh",
        0x05 => "cs",
        0x08 => "el",
        0x0D => "he",
        0x0E => "hu",
        0x11 => "ja",
        0x12 => "ko",
        0x15 => "pl",
        0x18 => "ro",
        0x19 => "ru",
        0x1A => "hr",
        0x1B => "sk",
        0x1C => "sq",
        0x1E => "th",
        0x1F => "tr",
        0x20 => "ur",
        0x22 => "uk",
        0x23 => "be",
        0x24 => "sl",
        0x25 => "et",
        0x26 => "lv",
        0x27 => "lt",
        0x29 => "fa",
        0x2A => "vi",
        _ => "",
    })
}

/// None if nobody knows these letters.
pub fn read(page: u32, bytes: &[u8]) -> Option<String> {
    Some(letters(page)?.decode_without_bom_handling(bytes).0.into_owned())
}

/// None if these letters cannot write the text.
pub fn write(page: u32, text: &str) -> Option<Vec<u8>> {
    let (bytes, _, has_lost) = letters(page)?.encode(text);
    (!has_lost).then(|| bytes.into_owned())
}
