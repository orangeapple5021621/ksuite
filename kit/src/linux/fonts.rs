//! Fonts in files: looking at one that is not installed, and installing it for this user.

use super::places;
use cosmic_text::fontdb::{Database, FaceInfo, Source, Style};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ttf_parser::name_id;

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
    pub(crate) infos: Vec<FaceInfo>,
}

impl Borrowed {
    /// Reads the fonts of a file, of which the first family counts.
    pub fn from(file: &Path) -> std::io::Result<Self> {
        let bytes = Arc::new(std::fs::read(file)?);
        let mut all = Database::new();
        all.load_font_source(Source::Binary(bytes.clone()));
        let name = |info: &FaceInfo| info.families.first().map(|(name, _)| name.clone());
        let family = all.faces().find_map(name).ok_or(std::io::ErrorKind::InvalidData)?;
        let infos: Vec<FaceInfo> = all.faces().filter(|info| name(info).as_ref() == Some(&family)).cloned().collect();
        let faces = infos.iter().map(|info| {
            let (weight, is_slanted) = (info.weight.0, info.style != Style::Normal);
            let told = told(&bytes, info.index, &[name_id::TYPOGRAPHIC_SUBFAMILY, name_id::SUBFAMILY]);
            Face { name: told.unwrap_or_else(|| called(weight, is_slanted)), weight, stretch: info.stretch as u8 + 1, is_slanted }
        }).collect();
        let first = |ids: &[u16]| told(&bytes, infos[0].index, ids).unwrap_or_default();
        let about = About { version: first(&[name_id::VERSION]), maker: first(&[name_id::DESIGNER, name_id::MANUFACTURER]), rights: first(&[name_id::COPYRIGHT_NOTICE]) };
        Ok(Self { family, faces, about, infos })
    }

    /// Its family, and the style if it only has one: `Arial Bold`
    pub fn name(&self) -> String {
        match &self.faces[..] {
            [face] if face.name != "Regular" => format!("{} {}", self.family, face.name),
            _ => self.family.clone(),
        }
    }

    /// What it is asked for by, in the programs that borrow it. Another copy may be installed.
    pub(crate) fn own_name(&self) -> String {
        format!("{}, out of a file", self.family)
    }
}

/// The first of these that a font says about itself, in English if there is a choice.
fn told(bytes: &[u8], index: u32, ids: &[u16]) -> Option<String> {
    const ENGLISH: u16 = 0x0409;
    let face = ttf_parser::Face::parse(bytes, index).ok()?;
    ids.iter().find_map(|id| {
        let all = || face.names().into_iter().filter(|name| name.name_id == *id);
        let text = |name: ttf_parser::name::Name| name.to_string().or_else(|| name.name.is_ascii().then(|| String::from_utf8_lossy(name.name).into_owned())).filter(|text| !text.trim().is_empty());
        all().filter(|name| name.language_id == ENGLISH).find_map(text).or_else(|| all().find_map(text))
    })
}

fn called(weight: u16, is_slanted: bool) -> String {
    let heavy = ["Thin", "Extra Light", "Light", "", "Medium", "Semibold", "Bold", "Extra Bold", "Black"][(weight as usize / 100).clamp(1, 9) - 1];
    match (heavy, is_slanted) {
        ("", false) => "Regular".into(),
        ("", true) => "Italic".into(),
        (heavy, true) => format!("{heavy} Italic"),
        (heavy, false) => heavy.into(),
    }
}

/// Where the fonts of one user are.
pub fn folder() -> PathBuf {
    places::own_data().join("fonts")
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
    let own = folder();
    if find(&own, name).is_some() {
        Installed::Here
    } else if places::data().iter().map(|folder| folder.join("fonts")).any(|folder| folder != own && find(&folder, name).is_some()) {
        Installed::Everywhere
    } else {
        Installed::No
    }
}

/// Distributions sort them into folders, a few levels deep.
fn find(folder: &Path, name: &std::ffi::OsStr) -> Option<PathBuf> {
    fn look(folder: &Path, name: &std::ffi::OsStr, deeper: usize) -> Option<PathBuf> {
        let mut inside = Vec::new();
        for entry in std::fs::read_dir(folder).ok()?.flatten() {
            if entry.file_name() == name {
                return Some(entry.path());
            }
            if deeper > 0 && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                inside.push(entry.path());
            }
        }
        inside.iter().find_map(|folder| look(folder, name, deeper - 1))
    }
    look(folder, name, 4)
}

/// Adds a font for this user. Programs that start from now on have it.
pub fn install(file: &Path) -> std::io::Result<()> {
    if crate::dots::read(file).is_empty() {
        Borrowed::from(file)?;
    }
    let kept = folder().join(file.file_name().ok_or(std::io::ErrorKind::InvalidInput)?);
    std::fs::create_dir_all(folder())?;
    if kept != file {
        std::fs::copy(file, kept)?;
    }
    Ok(())
}

/// Takes away again what `install` added.
pub fn remove(file: &Path) -> std::io::Result<()> {
    let kept = find(&folder(), file.file_name().ok_or(std::io::ErrorKind::InvalidInput)?).ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::remove_file(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Align, Canvas, Color, Style, Text};

    fn fonts() -> Vec<PathBuf> {
        fn all(folder: &Path, found: &mut Vec<PathBuf>) {
            for path in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
                if path.is_dir() { all(&path, found) } else if path.extension().is_some_and(|ending| ending == "ttf" || ending == "otf") { found.push(path) }
            }
        }
        let mut found = Vec::new();
        all(Path::new("/usr/share/fonts"), &mut found);
        found
    }

    #[test]
    fn a_file_tells_what_it_holds() {
        let all = fonts();
        let Some(bold) = all.iter().find(|path| path.ends_with("DejaVuSans-Bold.ttf")) else { return };
        let font = Borrowed::from(bold).unwrap();
        assert_eq!((font.family.as_str(), font.name().as_str()), ("DejaVu Sans", "DejaVu Sans Bold"));
        assert_eq!(font.faces, [Face { name: "Bold".into(), weight: 700, stretch: 5, is_slanted: false }]);
        assert!(font.about.version.contains('.') && !font.about.rights.is_empty());
        assert!(Borrowed::from(Path::new("/not there.ttf")).is_err() && installed(Path::new("/x/DejaVuSans-Bold.ttf")) == Installed::Everywhere);
    }

    #[test]
    fn letters_come_from_the_file() {
        let Some(other) = fonts().into_iter().find(|path| path.to_string_lossy().contains("Mono")) else { return };
        let draw = |text: &mut Text, style| {
            let mut canvas = Canvas::new(300, 60);
            text.draw(&mut canvas, "iii", style, (10.0, 30.0), Align::Left, Color { rgb: 0, a: 255 });
            canvas.pixels().to_vec()
        };
        let (mut text, font) = (Text::new(), Borrowed::from(&other).unwrap());
        let family = text.borrow(&font);
        let borrowed = draw(&mut text, Style::of(family, &font.faces[0], 30.0));
        assert_ne!(borrowed, draw(&mut Text::new(), Style::ui(30.0, 400)), "{}", other.display());
    }

    #[test]
    fn a_font_is_added_and_taken_away() {
        let Some(font) = fonts().into_iter().next() else { return };
        let copy = std::env::temp_dir().join(format!("ksuite test {}.ttf", std::process::id()));
        std::fs::copy(font, &copy).unwrap();
        assert_eq!(installed(&copy), Installed::No);
        install(&copy).unwrap();
        assert_eq!(installed(&copy), Installed::Here);
        remove(&copy).unwrap();
        assert_eq!(installed(&copy), Installed::No);
        std::fs::write(&copy, "no font").unwrap();
        assert!(install(&copy).is_err() && installed(&copy) == Installed::No);
        std::fs::remove_file(copy).unwrap();
    }
}
