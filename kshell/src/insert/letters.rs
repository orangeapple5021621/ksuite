//! The emoji and other symbols, their names, and their pictures.

use kit::Sprite;
use std::path::PathBuf;
use std::sync::OnceLock;
use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

/// Letters that keyboards do not have. Each line has one and its name, and after a `|` what else people call it.
pub struct Set {
    all: &'static str,
    /// Whether the characters that somebody drew stand among them.
    has_own: bool,
    /// Where the last ones that were used are kept.
    file: &'static str,
    font: &'static str,
    /// How much wider than its size a letter can be.
    wide: f32,
}

pub const EMOJI: Set = Set { all: include_str!("emoji.txt"), has_own: false, file: "emoji.txt", font: "Segoe UI Emoji", wide: 1.4 };
pub const SYMBOLS: Set = Set { all: include_str!("symbols.txt"), has_own: true, file: "symbols.txt", font: "Segoe UI", wide: 1.6 };
const RECENT: usize = 18;

pub struct Group {
    pub name: &'static str,
    /// Each with the words that find it.
    pub letters: Vec<(&'static str, &'static str)>,
}

/// The characters that somebody drew, in the same form.
fn own() -> &'static str {
    static OWN: OnceLock<String> = OnceLock::new();
    OWN.get_or_init(|| {
        let all = kit::own::characters();
        let line = |(one, number): (&kit::own::Character, usize)| if one.name.is_empty() { format!("{} character {number}\n", one.letter) } else { format!("{} {}\n", one.letter, one.name.to_lowercase()) };
        if all.is_empty() { String::new() } else { format!("# Yours\n{}", all.iter().zip(1..).map(line).collect::<String>()) }
    })
}

impl Set {
    fn lines(&self) -> impl Iterator<Item = &'static str> {
        if self.has_own { own() } else { "" }.lines().chain(self.all.lines())
    }

    /// Those whose words begin with everything in `wanted`, or all of them. The letter itself finds it as well.
    pub fn find(&self, wanted: &str) -> Vec<Group> {
        let wanted = wanted.to_lowercase();
        let fits = |words: &str| wanted.split_whitespace().all(|start| words.split([' ', '|', '-']).any(|word| word.starts_with(start)));
        let mut groups: Vec<Group> = Vec::new();
        for line in self.lines() {
            match (line.strip_prefix("# "), line.split_once(' '), groups.last_mut()) {
                (Some(name), ..) => groups.push(Group { name, letters: Vec::new() }),
                (None, Some((letter, words)), Some(group)) if fits(words) || letter == wanted => group.letters.push((letter, words)),
                _ => {}
            }
        }
        groups.retain(|group| !group.letters.is_empty());
        groups
    }

    fn file(&self) -> PathBuf {
        kit::settings::folder().join(self.file)
    }

    pub fn words(&self, letter: &str) -> Option<(&'static str, &'static str)> {
        self.lines().filter(|line| !line.starts_with("# ")).filter_map(|line| line.split_once(' ')).find(|(known, _)| *known == letter)
    }

    /// The last ones that were used, the newest first.
    pub fn recent(&self) -> Vec<(&'static str, &'static str)> {
        std::fs::read_to_string(self.file()).unwrap_or_default().lines().filter_map(|letter| self.words(letter)).take(RECENT).collect()
    }

    pub fn remember(&self, letter: &str) {
        let before = self.recent().into_iter().map(|(known, _)| known).filter(|known| *known != letter);
        let lines: Vec<&str> = std::iter::once(letter).chain(before).take(RECENT).collect();
        let _ = std::fs::write(self.file(), lines.join("\n"));
    }
}

/// What a letter is called, and its number in Unicode.
pub fn about((letter, words): (&str, &str)) -> String {
    let name = words.split('|').next().unwrap_or_default();
    let name: String = name.chars().take(1).flat_map(char::to_uppercase).chain(name.chars().skip(1)).collect();
    letter.chars().next().map_or(name.clone(), |letter| format!("{name}, U+{:04X}", letter as u32))
}

/// Draws letters in their own colours, which the text of the suite does not have.
pub struct Painter {
    picture: IWICBitmap,
    target: ID2D1RenderTarget,
    format: IDWriteTextFormat,
    brush: ID2D1SolidColorBrush,
    side: usize,
}

impl Painter {
    /// For pictures of `side` real pixels.
    pub fn new(side: usize, set: &Set) -> Result<Self> {
        unsafe {
            let pictures: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let picture = pictures.CreateBitmap(side as u32, side as u32, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateWicBitmapRenderTarget(&picture, &D2D1_RENDER_TARGET_PROPERTIES::default())?;
            let fonts: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let size = side as f32 / set.wide;
            let format = fonts.CreateTextFormat(&HSTRING::from(set.font), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let ink = kit::theme::ink().rgb;
            let part = |shift: u32| (ink >> shift & 255) as f32 / 255.0;
            let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a: 1.0 }, None)?;
            Ok(Self { picture, target, format, brush, side })
        }
    }

    pub fn paint(&self, letter: &str) -> Result<Sprite> {
        let units: Vec<u16> = letter.encode_utf16().collect();
        let side = self.side as f32;
        let area = D2D_RECT_F { left: 0.0, top: 0.0, right: side, bottom: side };
        let mut pixels = vec![0u32; self.side * self.side];
        unsafe {
            self.target.BeginDraw();
            self.target.Clear(None);
            self.target.DrawText(&units, &self.format, &area, &self.brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
            self.target.EndDraw(None, None)?;
            let bytes = std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast(), pixels.len() * 4);
            self.picture.CopyPixels(std::ptr::null(), self.side as u32 * 4, bytes)?;
        }
        Ok(Sprite::new(self.side, pixels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_are_found_by_what_people_call_them() {
        let first = |wanted: &str| EMOJI.find(wanted).into_iter().flat_map(|group| group.letters).map(|(letter, _)| letter).collect::<Vec<_>>();
        assert!(first("lol").contains(&"\u{1F602}"));
        assert!(first("thumbs up").contains(&"\u{1F44D}"));
        assert_eq!(first("red heart love"), ["\u{2764}\u{FE0F}"], "every word has to fit");
        assert!(first("Heart").len() > 10);
        assert!(first("no such thing").is_empty());
    }

    #[test]
    fn symbols_are_found_by_their_names_and_by_what_else_they_are_called() {
        let first = |wanted: &str| SYMBOLS.find(wanted).into_iter().flat_map(|group| group.letters).map(|(letter, _)| letter).next();
        for (wanted, letter) in [("times", "\u{D7}"), ("small e acute", "\u{E9}"), ("euro", "\u{20AC}"), ("up arrow", "\u{2191}"), ("half", "\u{BD}"), ("eszett", "\u{DF}"), ("\u{2030}", "\u{2030}")] {
            assert_eq!(first(wanted), Some(letter), "{wanted}");
        }
        assert_eq!(about(SYMBOLS.words("\u{D7}").unwrap()), "Multiplication sign, U+00D7");
    }

    #[test]
    fn every_letter_is_listed_once() {
        for set in [EMOJI, SYMBOLS] {
            let all: Vec<&str> = set.find("").iter().flat_map(|group| &group.letters).map(|(letter, _)| *letter).collect();
            assert!(all.len() > 1000);
            assert_eq!(all.iter().collect::<std::collections::HashSet<_>>().len(), all.len());
        }
    }

    #[test]
    fn windows_can_draw_every_symbol() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let painter = Painter::new(40, &SYMBOLS).unwrap();
        let missing = painter.paint("\u{10FFFF}").unwrap().px;
        let groups = SYMBOLS.find("");
        let bad: Vec<&str> = groups.iter().flat_map(|group| &group.letters).map(|(letter, _)| *letter).filter(|letter| {
            let picture = painter.paint(letter).unwrap().px;
            picture == missing || picture.iter().all(|pixel| *pixel == 0)
        }).collect();
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn they_have_colours() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let heart = Painter::new(40, &EMOJI).and_then(|painter| painter.paint("\u{2764}\u{FE0F}")).unwrap();
        let middle = heart.px[20 * 40 + 20];
        assert!(middle >> 24 == 255 && middle >> 16 & 255 > 2 * (middle >> 8 & 255), "{middle:08X}");
        assert_eq!(heart.px[0], 0);
    }
}
