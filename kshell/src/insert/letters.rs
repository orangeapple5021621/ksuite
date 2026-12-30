//! The emoji, their names, and their pictures in colour.

use kit::Sprite;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

const ALL: &str = include_str!("emoji.txt");
const RECENT: usize = 18;

pub struct Group {
    pub name: &'static str,
    /// Each with the words that find it.
    pub letters: Vec<(&'static str, &'static str)>,
}

/// Those whose words begin with everything in `wanted`, or all of them.
pub fn find(wanted: &str) -> Vec<Group> {
    let wanted = wanted.to_lowercase();
    let fits = |words: &str| wanted.split_whitespace().all(|start| words.split(' ').any(|word| word.starts_with(start)));
    let mut groups: Vec<Group> = Vec::new();
    for line in ALL.lines() {
        match (line.strip_prefix("# "), line.split_once(' '), groups.last_mut()) {
            (Some(name), ..) => groups.push(Group { name, letters: Vec::new() }),
            (None, Some((letter, words)), Some(group)) if fits(words) => group.letters.push((letter, words)),
            _ => {}
        }
    }
    groups.retain(|group| !group.letters.is_empty());
    groups
}

fn file() -> PathBuf {
    kit::settings::folder().join("emoji.txt")
}

/// The last ones that were used, the newest first.
pub fn recent() -> Vec<(&'static str, &'static str)> {
    let known = |letter: &str| ALL.lines().filter(|line| !line.starts_with('#')).filter_map(|line| line.split_once(' ')).find(|(known, _)| *known == letter);
    std::fs::read_to_string(file()).unwrap_or_default().lines().filter_map(known).take(RECENT).collect()
}

pub fn remember(letter: &str) {
    let before = recent().into_iter().map(|(known, _)| known).filter(|known| *known != letter);
    let lines: Vec<&str> = std::iter::once(letter).chain(before).take(RECENT).collect();
    let _ = std::fs::write(file(), lines.join("\n"));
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
    pub fn new(side: usize) -> Result<Self> {
        unsafe {
            let pictures: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let picture = pictures.CreateBitmap(side as u32, side as u32, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateWicBitmapRenderTarget(&picture, &D2D1_RENDER_TARGET_PROPERTIES::default())?;
            let fonts: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            // An emoji is as wide as 1.37 times its size.
            let size = side as f32 / 1.4;
            let format = fonts.CreateTextFormat(w!("Segoe UI Emoji"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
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
        let first = |wanted: &str| find(wanted).into_iter().flat_map(|group| group.letters).map(|(letter, _)| letter).collect::<Vec<_>>();
        assert!(first("lol").contains(&"\u{1F602}"));
        assert!(first("thumbs up").contains(&"\u{1F44D}"));
        assert_eq!(first("red heart love"), ["\u{2764}\u{FE0F}"], "every word has to fit");
        assert!(first("Heart").len() > 10);
        assert!(first("no such thing").is_empty());
    }

    #[test]
    fn every_emoji_is_listed_once() {
        let all: Vec<&str> = find("").iter().flat_map(|group| &group.letters).map(|(letter, _)| *letter).collect();
        assert!(all.len() > 1000);
        assert_eq!(all.iter().collect::<std::collections::HashSet<_>>().len(), all.len());
    }

    #[test]
    fn they_have_colours() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let heart = Painter::new(40).and_then(|painter| painter.paint("\u{2764}\u{FE0F}")).unwrap();
        let middle = heart.px[20 * 40 + 20];
        assert!(middle >> 24 == 255 && middle >> 16 & 255 > 2 * (middle >> 8 & 255), "{middle:08X}");
        assert_eq!(heart.px[0], 0);
    }
}
