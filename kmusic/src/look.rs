//! Everything that can be set about Spotify's look: one table that the file, the window and the page go by.

use kit::theme;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Lowest, highest, step and unit.
    Number(f32, f32, f32, &'static str),
    Switch,
    Choice(&'static [&'static str]),
    /// Nothing means that the look decides.
    Colour,
    Font,
    /// A picture, a GIF, a film, or a folder with several of them.
    Picture,
    File,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Colours,
    Background,
    Panels,
    Letters,
    Motion,
    Clean,
}

pub struct Field {
    pub group: Group,
    pub name: &'static str,
    pub kind: Kind,
    pub usual: &'static str,
    /// Another setting, and the values of it with which this one means anything.
    pub needs: Option<(&'static str, &'static [&'static str])>,
    pub note: &'static str,
}

const fn field(group: Group, name: &'static str, kind: Kind, usual: &'static str, note: &'static str) -> Field {
    Field { group, name, kind, usual, needs: None, note }
}

const fn only(group: Group, name: &'static str, kind: Kind, usual: &'static str, of: &'static str, with: &'static [&'static str], note: &'static str) -> Field {
    Field { group, name, kind, usual, needs: Some((of, with)), note }
}

use Group::*;
use Kind::*;

const PICTURES: &[&str] = &["my own", "the cover"];
const ANY: &[&str] = &["my own", "the cover", "two colours"];

pub const FIELDS: &[Field] = &[
    field(Colours, "tone", Choice(&["like the suite", "light", "dark", "as Spotify made it"]), "like the suite", ""),
    field(Colours, "accent", Colour, "", "Buttons, progress and what is chosen"),
    field(Colours, "accent from the cover", Switch, "no", "Follows the song that plays"),
    field(Colours, "page", Colour, "", "Behind everything"),
    field(Colours, "panels", Colour, "", ""),
    field(Colours, "letters", Colour, "", ""),
    field(Colours, "quiet letters", Colour, "", "Artists, times and hints"),
    field(Background, "behind", Choice(&["nothing", "my own", "the cover", "two colours"]), "nothing", ""),
    only(Background, "picture", Picture, "", "behind", &["my own"], "A picture, a GIF, an MP4 or WebM film, or a folder with several"),
    only(Background, "next picture", Number(0.0, 120.0, 1.0, "min"), "10", "behind", &["my own"], "For a folder"),
    only(Background, "fit", Choice(&["fill", "whole", "stretch", "tile"]), "fill", "behind", &["my own"], ""),
    only(Background, "speed", Number(25.0, 200.0, 5.0, "%"), "100", "behind", &["my own"], "For films"),
    only(Background, "first colour", Colour, "", "behind", &["two colours"], ""),
    only(Background, "second colour", Colour, "", "behind", &["two colours"], ""),
    only(Background, "direction", Number(0.0, 360.0, 15.0, "\u{B0}"), "135", "behind", &["two colours"], ""),
    only(Background, "blur", Number(0.0, 100.0, 2.0, "px"), "0", "behind", PICTURES, ""),
    only(Background, "brightness", Number(10.0, 150.0, 5.0, "%"), "100", "behind", ANY, ""),
    only(Background, "colourfulness", Number(0.0, 200.0, 5.0, "%"), "100", "behind", ANY, ""),
    only(Background, "drift", Switch, "no", "behind", PICTURES, "Moves slowly, like a living wallpaper"),
    only(Background, "rest in the background", Switch, "yes", "behind", ANY, "Nothing moves while Spotify isn't seen"),
    field(Panels, "solid", Number(0.0, 100.0, 5.0, "%"), "100", "Less lets the background through"),
    field(Panels, "frosted", Number(0.0, 60.0, 2.0, "px"), "0", "Blurs what is behind the panels"),
    field(Panels, "rounding", Number(0.0, 32.0, 1.0, "px"), "14", ""),
    field(Panels, "gap", Number(0.0, 24.0, 1.0, "px"), "8", ""),
    field(Panels, "edges", Choice(&["none", "thin", "strong", "dashed"]), "thin", ""),
    field(Panels, "player", Choice(&["at the edge", "floating"]), "at the edge", ""),
    field(Panels, "covers", Choice(&["rounded", "square", "round"]), "rounded", ""),
    field(Letters, "font", Font, "", ""),
    field(Letters, "size", Number(80.0, 140.0, 5.0, "%"), "100", ""),
    field(Letters, "lyrics", Number(70.0, 200.0, 5.0, "%"), "100", ""),
    field(Letters, "thick", Switch, "no", ""),
    field(Motion, "motion", Choice(&["springy", "calm", "none"]), "springy", ""),
    field(Motion, "turning cover", Switch, "no", "The cover of the song turns like a record while it plays"),
    field(Motion, "soft lyrics", Switch, "yes", "Lines that aren't sung right now blur a little"),
    field(Clean, "hide offers", Switch, "yes", "Premium buttons, banners and sponsored cards. Spoken adverts belong to a free account and stay"),
    field(Clean, "hide friends", Switch, "no", ""),
    field(Clean, "hide legal links", Switch, "yes", ""),
    field(Clean, "hide podcasts", Switch, "no", "Their row on the start page and in the library"),
    field(Clean, "hide song films", Switch, "no", "The short films in place of the cover"),
    field(Clean, "own styles", File, "", "A CSS file of yours, on top of everything"),
];

pub const PAGES: [(Group, &str, &str); 6] = [
    (Colours, "\u{E790}", "Colours"),
    (Background, "\u{E8B9}", "Background"),
    (Panels, "\u{E8A9}", "Panels"),
    (Letters, "\u{E8D2}", "Letters"),
    (Motion, "\u{E945}", "Motion"),
    (Clean, "\u{E74D}", "Tidy up"),
];

/// Looks to begin with, each with what it changes.
pub const READY: [(&str, &[(&str, &str)]); 8] = [
    ("Suite", &[]),
    ("Night", &[("tone", "dark")]),
    ("Glass", &[("tone", "dark"), ("behind", "the cover"), ("blur", "60"), ("brightness", "60"), ("colourfulness", "140"), ("drift", "yes"), ("solid", "35"), ("frosted", "30"), ("rounding", "18"), ("player", "floating"), ("accent from the cover", "yes")]),
    ("Morning", &[("tone", "light"), ("behind", "two colours"), ("first colour", "FFD9B8"), ("second colour", "C9D8FF"), ("solid", "60"), ("frosted", "24"), ("rounding", "20"), ("player", "floating")]),
    ("Record", &[("tone", "dark"), ("page", "120D0A"), ("panels", "1C1511"), ("accent", "E8A860"), ("covers", "round"), ("turning cover", "yes")]),
    ("Terminal", &[("tone", "dark"), ("page", "0A0A0A"), ("panels", "0A0A0A"), ("accent", "FFFFFF"), ("font", "Cascadia Mono"), ("edges", "dashed"), ("rounding", "4"), ("gap", "14"), ("covers", "square"), ("motion", "calm")]),
    ("Paper", &[("tone", "light"), ("page", "EFE9DD"), ("panels", "FBF7EE"), ("letters", "3A3128"), ("quiet letters", "85796A"), ("accent", "B4542C"), ("font", "Georgia"), ("rounding", "6")]),
    ("Spotify", &[("tone", "as Spotify made it"), ("rounding", "8"), ("edges", "none"), ("motion", "none"), ("hide legal links", "no"), ("soft lyrics", "no"), ("hide offers", "no")]),
];

pub fn about(name: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|field| field.name == name)
}

/// What was chosen. Everything else is as usual.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Look(Map<String, Value>);

impl Look {
    pub fn of(changes: &[(&str, &str)]) -> Self {
        let mut look = Self::default();
        changes.iter().for_each(|(name, value)| look.set(name, value));
        look
    }

    /// Leaves out what isn't a setting, or isn't possible.
    pub fn read(text: &str) -> Self {
        let all: Map<String, Value> = serde_json::from_str(text).unwrap_or_default();
        let mut look = Self::default();
        all.iter().filter_map(|(name, value)| Some((name, value.as_str()?))).for_each(|(name, value)| look.set(name, value));
        look
    }

    pub fn text(&self) -> String {
        serde_json::to_string_pretty(&self.0).unwrap_or_default()
    }

    pub fn get(&self, name: &str) -> &str {
        self.0.get(name).and_then(Value::as_str).or_else(|| about(name).map(|field| field.usual)).unwrap_or_default()
    }

    pub fn number(&self, name: &str) -> f32 {
        self.get(name).parse().unwrap_or(0.0)
    }

    pub fn is(&self, name: &str) -> bool {
        self.get(name) == "yes"
    }

    pub fn colour(&self, name: &str) -> Option<u32> {
        colour(self.get(name))
    }

    pub fn is_own(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub fn set(&mut self, name: &str, value: &str) {
        let Some(field) = about(name).filter(|field| fits(field.kind, value)) else { return };
        if value == field.usual {
            self.0.remove(name);
        } else {
            self.0.insert(name.into(), value.into());
        }
    }

    /// Whether a setting does anything with the others as they are.
    pub fn matters(&self, field: &Field) -> bool {
        field.needs.is_none_or(|(of, with)| with.contains(&self.get(of)))
    }

    pub fn is_dark(&self) -> bool {
        match self.get("tone") {
            "light" => false,
            "like the suite" => theme::is_dark(),
            _ => true,
        }
    }

    pub fn is_original(&self) -> bool {
        self.get("tone") == "as Spotify made it"
    }
}

fn fits(kind: Kind, value: &str) -> bool {
    match kind {
        Number(low, high, ..) => value.parse::<f32>().is_ok_and(|number| (low..=high).contains(&number)),
        Switch => ["yes", "no"].contains(&value),
        Choice(all) => all.contains(&value),
        Colour => value.is_empty() || colour(value).is_some(),
        // These end up within quotes.
        Font => value.len() < 80 && !value.contains(['"', '\\', ';', '{', '}', '<', '\n']),
        Picture | File => !value.contains(['"', '\n']),
    }
}

pub fn colour(text: &str) -> Option<u32> {
    (text.len() == 6).then(|| u32::from_str_radix(text, 16).ok()).flatten()
}

fn folder() -> PathBuf {
    kit::settings::folder().join("music")
}

pub fn load() -> Look {
    Look::read(&std::fs::read_to_string(folder().join("look.json")).unwrap_or_default())
}

pub fn save(look: &Look) {
    let _ = std::fs::create_dir_all(folder());
    let _ = std::fs::write(folder().join("look.json"), look.text());
}

fn looks() -> PathBuf {
    folder().join("looks")
}

/// Looks that were kept, by name.
pub fn kept() -> Vec<(String, Look)> {
    let mut all: Vec<_> = std::fs::read_dir(looks()).into_iter().flatten().flatten().map(|file| file.path()).filter(|path| path.extension().is_some_and(|kind| kind == "json")).filter_map(|path| Some((path.file_stem()?.to_string_lossy().into_owned(), Look::read(&std::fs::read_to_string(&path).ok()?)))).collect();
    all.sort_by_key(|(name, _)| name.to_lowercase());
    all
}

fn file_of(name: &str) -> PathBuf {
    let name: String = name.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    looks().join(format!("{}.json", name.trim().trim_end_matches('.')))
}

pub fn keep(name: &str, look: &Look) {
    let _ = std::fs::create_dir_all(looks());
    let _ = std::fs::write(file_of(name), look.text());
}

pub fn drop(name: &str) {
    let _ = std::fs::remove_file(file_of(name));
}

pub const FILMS: [&str; 4] = ["mp4", "webm", "m4v", "mov"];
pub const STILLS: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "svg"];

pub fn is_picture(file: &Path) -> bool {
    file.extension().map(|kind| kind.to_string_lossy().to_lowercase()).is_some_and(|kind| FILMS.contains(&kind.as_str()) || STILLS.contains(&kind.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_possible_is_kept() {
        let look = Look::read(r#"{"solid":"40","blur":"900","accent":"red","tone":"dark","nothing":"x","font":"a\"b","rounding":"14","picture":"C:\\a.gif"}"#);
        assert_eq!((look.get("solid"), look.get("blur"), look.get("accent"), look.get("tone"), look.get("font")), ("40", "0", "", "dark", ""));
        assert!(!look.is_own("rounding") && !look.is_own("nothing") && look.get("picture") == r"C:\a.gif");
        assert_eq!(Look::read(&look.text()), look);
        assert_eq!(Look::read("broken"), Look::default());
    }

    #[test]
    fn the_table_makes_sense() {
        for field in FIELDS {
            assert!(fits(field.kind, field.usual), "{}", field.name);
            assert_eq!(FIELDS.iter().filter(|other| other.name == field.name).count(), 1);
            if let Some((of, with)) = field.needs {
                assert!(matches!(about(of).unwrap().kind, Choice(all) if with.iter().all(|value| all.contains(value))));
            }
        }
        for (name, changes) in READY {
            assert_eq!(Look::of(changes).0.len(), changes.iter().filter(|(field, value)| about(field).unwrap().usual != *value).count(), "{name} sets something that doesn't exist");
        }
    }
}
