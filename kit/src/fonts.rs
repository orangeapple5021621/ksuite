//! Fonts in files: looking at one that is not installed, and installing it for this user.

use crate::registry::{forget, set_text, text, values, USER};
use std::path::{Path, PathBuf};
use windows::core::{w, Interface, Result, BOOL, HSTRING};
use windows::Win32::Foundation::{E_FAIL, LPARAM, WPARAM};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::{AddFontResourceW, RemoveFontResourceW};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, HWND_BROADCAST, WM_FONTCHANGE};

const LIST: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Fonts";

/// One style of a family: `Bold Italic`
#[derive(Clone, PartialEq, Debug)]
pub struct Face {
    pub name: String,
    pub weight: u16,
    /// From 1, very narrow, over 5, as usual, to 9.
    pub stretch: u8,
    pub is_slanted: bool,
}

/// What a file says about its font.
#[derive(Clone, Default)]
pub struct About {
    pub version: String,
    pub maker: String,
    pub rights: String,
}

pub struct Borrowed {
    pub family: String,
    pub faces: Vec<Face>,
    pub about: About,
    pub(crate) collection: IDWriteFontCollection,
}

fn words(texts: &IDWriteLocalizedStrings) -> Result<String> {
    unsafe {
        let (mut index, mut exists) = (0, BOOL(0));
        let _ = texts.FindLocaleName(w!("en-us"), &mut index, &mut exists);
        let index = if exists.as_bool() { index } else { 0 };
        let mut text = vec![0; texts.GetStringLength(index)? as usize + 1];
        texts.GetString(index, &mut text)?;
        Ok(String::from_utf16_lossy(&text[..text.len() - 1]))
    }
}

impl Borrowed {
    /// Reads the fonts of a file, of which the first family counts.
    pub fn from(file: &Path) -> Result<Self> {
        unsafe {
            let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let all: IDWriteFontSetBuilder1 = factory.CreateFontSetBuilder()?;
            all.AddFontFile(&factory.CreateFontFileReference(&HSTRING::from(file), None)?)?;
            let collection = factory.CreateFontCollectionFromFontSet(&all.CreateFontSet()?)?;
            let family = collection.GetFontFamily(0)?;
            let fonts: Vec<IDWriteFont3> = (0..family.GetFontCount()).filter_map(|i| family.GetFont(i).ok()).collect();
            // What the renderer makes bold or slanted by itself is not in the file.
            let real: Vec<&IDWriteFont3> = fonts.iter().filter(|font| font.GetSimulations() == DWRITE_FONT_SIMULATIONS_NONE).collect();
            let faces = real.iter().map(|font| Face { name: font.GetFaceNames().and_then(|names| words(&names)).unwrap_or_default(), weight: font.GetWeight().0 as u16, stretch: font.GetStretch().0 as u8, is_slanted: font.GetStyle() != DWRITE_FONT_STYLE_NORMAL }).collect();
            let first = real.first().ok_or(windows::core::Error::from(E_FAIL))?;
            let told = |what| {
                let (mut texts, mut exists) = (None, BOOL(0));
                first.GetInformationalStrings(what, &mut texts, &mut exists).ok()?;
                words(&texts?).ok()
            };
            let maker = told(DWRITE_INFORMATIONAL_STRING_DESIGNER).or_else(|| told(DWRITE_INFORMATIONAL_STRING_MANUFACTURER)).unwrap_or_default();
            let about = About { version: told(DWRITE_INFORMATIONAL_STRING_VERSION_STRINGS).unwrap_or_default(), maker, rights: told(DWRITE_INFORMATIONAL_STRING_COPYRIGHT_NOTICE).unwrap_or_default() };
            Ok(Self { family: words(&family.GetFamilyNames()?)?, faces, about, collection: collection.cast()? })
        }
    }

    /// Its family, and the style if it only has one: `Arial Bold`
    pub fn name(&self) -> String {
        match &self.faces[..] {
            [face] if face.name != "Regular" => format!("{} {}", self.family, face.name),
            _ => self.family.clone(),
        }
    }

    /// What it is asked for by, in the programs that borrow it.
    pub(crate) fn own_name(&self) -> String {
        self.family.clone()
    }

    /// The name that Windows lists it with.
    fn title(&self, file: &Path) -> String {
        let kind = if file.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("otf")) { "OpenType" } else { "TrueType" };
        format!("{} ({kind})", self.name())
    }
}

/// Where Windows keeps the fonts of one user.
pub fn folder() -> PathBuf {
    let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Fonts");
    let _ = std::fs::create_dir_all(&folder);
    folder
}

/// Who has a font.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Installed {
    No,
    /// This user, who can take it away again.
    Here,
    /// Everybody on this PC.
    Everywhere,
}

/// Whether a file with this name is among the fonts already.
pub fn installed(file: &Path) -> Installed {
    let Some(name) = file.file_name() else { return Installed::No };
    if PathBuf::from(std::env::var_os("windir").unwrap_or_default()).join("Fonts").join(name).exists() {
        Installed::Everywhere
    } else if folder().join(name).exists() {
        Installed::Here
    } else {
        Installed::No
    }
}

/// Adds a font for this user, which needs no administrator.
pub fn install(file: &Path) -> std::io::Result<()> {
    let title = match crate::dots::title(&crate::dots::read(file)) {
        Some(small) => small,
        None => Borrowed::from(file)?.title(file),
    };
    let name = file.file_name().ok_or(std::io::ErrorKind::InvalidInput)?;
    let kept = folder().join(name);
    if kept != file {
        std::fs::copy(file, &kept)?;
    }
    if unsafe { AddFontResourceW(&HSTRING::from(kept.as_os_str())) } == 0 {
        std::fs::remove_file(kept)?;
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    set_text(LIST, &title, &kept.to_string_lossy());
    let _ = unsafe { PostMessageW(Some(HWND_BROADCAST), WM_FONTCHANGE, WPARAM(0), LPARAM(0)) };
    Ok(())
}

/// Takes away again what `install` added.
pub fn remove(file: &Path) -> std::io::Result<()> {
    let kept = folder().join(file.file_name().ok_or(std::io::ErrorKind::InvalidInput)?);
    let path = HSTRING::from(kept.as_os_str());
    while unsafe { RemoveFontResourceW(&path) }.as_bool() {}
    let own = kept.to_string_lossy();
    let is_it = |name: &String| text(USER, LIST, name).is_some_and(|path| path.eq_ignore_ascii_case(&own));
    values(USER, LIST).into_iter().filter(is_it).for_each(|name| forget(LIST, &name));
    let _ = unsafe { PostMessageW(Some(HWND_BROADCAST), WM_FONTCHANGE, WPARAM(0), LPARAM(0)) };
    std::fs::remove_file(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Canvas, Color, Style, Text};

    fn windows_font(name: &str) -> PathBuf {
        PathBuf::from(std::env::var_os("windir").unwrap()).join("Fonts").join(name)
    }

    #[test]
    fn a_file_tells_what_it_holds() {
        let font = Borrowed::from(&windows_font("arialbi.ttf")).unwrap();
        assert_eq!((font.family.as_str(), font.faces.len()), ("Arial", 1));
        assert_eq!(font.faces[0], Face { name: "Bold Italic".into(), weight: 700, stretch: 5, is_slanted: true });
        assert!(font.about.version.contains('.') && !font.about.rights.is_empty());
        assert_eq!(font.title(Path::new("x.otf")), "Arial Bold Italic (OpenType)");
        assert!(Borrowed::from(Path::new("C:/not there.ttf")).is_err() && installed(Path::new("D:/x/arial.ttf")) == Installed::Everywhere);
    }

    #[test]
    fn letters_come_from_the_file() {
        // Webdings has signs where others have letters, so the same text looks different.
        let draw = |text: &mut Text, style| {
            let mut canvas = Canvas::new(200, 60);
            text.draw(&mut canvas, "abc", style, (10.0, 30.0), crate::Align::Left, Color { rgb: 0, a: 255 });
            canvas.pixels().to_vec()
        };
        let mut text = Text::new();
        let family = text.borrow(&Borrowed::from(&windows_font("consola.ttf")).unwrap());
        let borrowed = draw(&mut text, Style::family(family, 30.0));
        assert_eq!(borrowed, draw(&mut Text::new(), Style::family("Consolas", 30.0)));
        assert_ne!(borrowed, draw(&mut Text::new(), Style::family("Segoe UI", 30.0)));
    }
}
