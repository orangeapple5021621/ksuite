//! Everything that can be set: one table that the file, the settings page and the window go by.

use crate::glyphs::Type;
use crate::schemes::{self, Scheme};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// What a setting may be.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Lowest, highest, step and unit.
    Number(f32, f32, f32, &'static str),
    Switch,
    Choice(&'static [&'static str]),
    /// Nothing means that the scheme decides.
    Colour,
    Font,
    Scheme,
    Picture,
    Shell,
    /// Free text, with a hint for when it is empty.
    Words(&'static str),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group {
    Text,
    Colours,
    Background,
    Window,
    Cursor,
    Effects,
    Working,
}

pub struct Field {
    pub group: Group,
    /// Its name in the file and on the page.
    pub name: &'static str,
    pub kind: Kind,
    pub usual: &'static str,
    /// Another setting and the values of it with which this one means anything.
    pub needs: Option<(&'static str, &'static [&'static str])>,
}

const fn field(group: Group, name: &'static str, kind: Kind, usual: &'static str) -> Field {
    Field { group, name, kind, usual, needs: None }
}

const fn only(group: Group, name: &'static str, kind: Kind, usual: &'static str, of: &'static str, with: &'static [&'static str]) -> Field {
    Field { group, name, kind, usual, needs: Some((of, with)) }
}

pub const LIKE_THE_SUITE: &str = "like the suite";
pub const COLOURS: [&str; 16] = ["black", "red", "green", "yellow", "blue", "pink", "cyan", "white", "bright black", "bright red", "bright green", "bright yellow", "bright blue", "bright pink", "bright cyan", "bright white"];
pub const PLACES: [&str; 9] = ["top left", "top", "top right", "left", "middle", "right", "bottom left", "bottom", "bottom right"];
const PICTURES: &[&str] = &["picture", "wallpaper"];
const MOVING: &[&str] = &["snow", "rain", "stars", "fireflies", "bubbles", "falling letters"];

use Group::*;
use Kind::*;

pub const FIELDS: &[Field] = &[
    field(Text, "font", Font, "Cascadia Mono"),
    field(Text, "size", Number(6.0, 40.0, 0.5, "pt"), "11"),
    field(Text, "weight", Choice(&["thin", "light", "normal", "medium", "strong", "bold"]), "normal"),
    field(Text, "line height", Number(70.0, 200.0, 5.0, "%"), "105"),
    field(Text, "letter space", Number(-3.0, 8.0, 1.0, "px"), "0"),
    field(Text, "join signs", Switch, "yes"),
    field(Text, "letter strength", Number(0.0, 100.0, 5.0, "%"), "15"),
    field(Text, "letter edges", Choice(&["soft", "sharp"]), "soft"),
    field(Text, "bold letters", Switch, "yes"),
    field(Text, "bold is brighter", Switch, "no"),
    field(Text, "slanted letters", Switch, "yes"),
    field(Colours, "colours", Scheme, LIKE_THE_SUITE),
    field(Colours, "readable", Number(1.0, 7.0, 0.5, ": 1"), "2.5"),
    field(Colours, "background", Colour, ""),
    field(Colours, "letters", Colour, ""),
    field(Colours, "selection", Colour, ""),
    field(Colours, "black", Colour, ""),
    field(Colours, "red", Colour, ""),
    field(Colours, "green", Colour, ""),
    field(Colours, "yellow", Colour, ""),
    field(Colours, "blue", Colour, ""),
    field(Colours, "pink", Colour, ""),
    field(Colours, "cyan", Colour, ""),
    field(Colours, "white", Colour, ""),
    field(Colours, "bright black", Colour, ""),
    field(Colours, "bright red", Colour, ""),
    field(Colours, "bright green", Colour, ""),
    field(Colours, "bright yellow", Colour, ""),
    field(Colours, "bright blue", Colour, ""),
    field(Colours, "bright pink", Colour, ""),
    field(Colours, "bright cyan", Colour, ""),
    field(Colours, "bright white", Colour, ""),
    field(Background, "behind", Choice(&["nothing", "picture", "wallpaper", "gradient"]), "nothing"),
    only(Background, "picture", Picture, "", "behind", &["picture"]),
    only(Background, "next picture", Number(0.0, 120.0, 1.0, "min"), "10", "behind", &["picture"]),
    only(Background, "fit", Choice(&["fill", "whole", "stretch", "tile", "real size"]), "fill", "behind", PICTURES),
    only(Background, "place", Choice(&PLACES), "middle", "behind", PICTURES),
    only(Background, "first colour", Colour, "", "behind", &["gradient"]),
    only(Background, "second colour", Colour, "", "behind", &["gradient"]),
    only(Background, "direction", Number(0.0, 360.0, 15.0, "°"), "135", "behind", &["gradient"]),
    only(Background, "strength", Number(0.0, 100.0, 5.0, "%"), "35", "behind", &["picture", "wallpaper", "gradient"]),
    only(Background, "blur", Number(0.0, 60.0, 2.0, "px"), "0", "behind", PICTURES),
    only(Background, "brightness", Number(20.0, 200.0, 5.0, "%"), "100", "behind", PICTURES),
    only(Background, "colourfulness", Number(0.0, 200.0, 5.0, "%"), "100", "behind", PICTURES),
    only(Background, "speed", Number(10.0, 300.0, 10.0, "%"), "100", "behind", &["picture"]),
    field(Background, "moving", Choice(&["nothing", "snow", "rain", "stars", "fireflies", "bubbles", "falling letters"]), "nothing"),
    only(Background, "amount", Number(10.0, 300.0, 10.0, "%"), "100", "moving", MOVING),
    only(Background, "moving speed", Number(10.0, 300.0, 10.0, "%"), "100", "moving", MOVING),
    only(Background, "moving colour", Colour, "", "moving", MOVING),
    field(Background, "rest in the background", Switch, "yes"),
    field(Window, "solid", Number(10.0, 100.0, 5.0, "%"), "100"),
    field(Window, "frosted", Switch, "no"),
    field(Window, "edge", Number(0.0, 60.0, 2.0, "px"), "14"),
    field(Window, "header", Choice(&["tall", "slim"]), "tall"),
    field(Window, "buttons", Choice(&["Windows", "Mac"]), "Windows"),
    field(Window, "scroll bar", Choice(&["when needed", "always", "never"]), "when needed"),
    field(Window, "dim other panes", Number(0.0, 70.0, 5.0, "%"), "25"),
    field(Window, "columns", Number(40.0, 300.0, 5.0, ""), "110"),
    field(Window, "rows", Number(10.0, 120.0, 1.0, ""), "30"),
    field(Window, "always on top", Switch, "no"),
    field(Cursor, "cursor", Choice(&["block", "bar", "underline", "box"]), "bar"),
    field(Cursor, "cursor colour", Colour, ""),
    only(Cursor, "cursor width", Number(1.0, 10.0, 1.0, "px"), "2", "cursor", &["bar", "underline", "box"]),
    field(Cursor, "blink", Choice(&["no", "soft", "hard"]), "soft"),
    field(Cursor, "glide", Switch, "yes"),
    field(Cursor, "tail", Switch, "no"),
    field(Effects, "screen lines", Number(0.0, 100.0, 5.0, "%"), "0"),
    field(Effects, "glow", Number(0.0, 100.0, 5.0, "%"), "0"),
    field(Effects, "dark edges", Number(0.0, 100.0, 5.0, "%"), "0"),
    field(Effects, "sparks", Number(0.0, 100.0, 5.0, "%"), "0"),
    field(Working, "shell", Shell, ""),
    field(Working, "folder", Words("Your own folder"), ""),
    field(Working, "stay in the folder", Switch, "yes"),
    field(Working, "copy at once", Switch, "no"),
    field(Working, "right click", Choice(&["menu", "paste"]), "menu"),
    field(Working, "history", Number(0.0, 100_000.0, 1000.0, "lines"), "10000"),
    field(Working, "wheel", Number(1.0, 20.0, 1.0, "lines"), "3"),
    field(Working, "bell", Choice(&["nothing", "flash", "sound"]), "flash"),
    field(Working, "ask before closing", Switch, "yes"),
    field(Working, "ask before pasting lines", Switch, "yes"),
    field(Working, "hide the pointer", Switch, "yes"),
    field(Working, "when a shell ends", Choice(&["close", "stay", "close if all went well"]), "close if all went well"),
    field(Working, "words end at", Words(",│`|:\"' ()[]{}<>"), ""),
];

pub fn about(name: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|field| field.name == name)
}

pub type Values = BTreeMap<String, String>;

/// A complete look that can be picked at once: its name and what it sets.
pub type Ready = (&'static str, &'static [(&'static str, &'static str)]);

pub const READY: [Ready; 14] = [
    ("Clean", &[]),
    ("Night", &[("colours", "Night")]),
    ("Tangerine", &[("colours", "Tangerine"), ("behind", "gradient"), ("first colour", "FF7A1A"), ("second colour", "1C120B"), ("strength", "30"), ("cursor", "block")]),
    ("Peel", &[("colours", "Peel"), ("behind", "gradient"), ("first colour", "FFC58A"), ("second colour", "FFF6EC"), ("strength", "55")]),
    ("Glass", &[("colours", "Night"), ("solid", "60"), ("frosted", "yes")]),
    ("Desktop", &[("colours", "Night"), ("behind", "wallpaper"), ("strength", "40"), ("blur", "8")]),
    ("Snowfall", &[("colours", "Snow"), ("behind", "gradient"), ("first colour", "D5E5F7"), ("second colour", "F4F7FB"), ("strength", "80"), ("moving", "snow"), ("moving colour", "9DBDE3")]),
    ("Rainy night", &[("colours", "Tokyo Night"), ("moving", "rain"), ("moving colour", "7AA2F7"), ("cursor", "underline")]),
    ("Starry", &[("colours", "Black"), ("behind", "gradient"), ("first colour", "1B1446"), ("second colour", "000000"), ("strength", "90"), ("direction", "180"), ("moving", "stars")]),
    ("Fireflies", &[("colours", "Everforest"), ("moving", "fireflies"), ("moving colour", "DBBC7F"), ("cursor", "block")]),
    ("Bubblegum", &[("colours", "Bubblegum"), ("moving", "bubbles"), ("moving colour", "F9A8CC"), ("cursor", "block")]),
    ("Falling letters", &[("colours", "Green screen"), ("moving", "falling letters"), ("moving colour", "2FB854"), ("glow", "35"), ("cursor", "block")]),
    ("Old screen", &[("colours", "Green screen"), ("screen lines", "45"), ("glow", "60"), ("dark edges", "55"), ("cursor", "block"), ("blink", "hard"), ("glide", "no")]),
    ("Amber", &[("colours", "Amber screen"), ("screen lines", "45"), ("glow", "60"), ("dark edges", "55"), ("cursor", "block"), ("blink", "hard"), ("glide", "no")]),
];

/// What a ready look decides; how someone works and which font they like stays as it is.
pub fn is_of_look(field: &Field) -> bool {
    matches!(field.group, Colours | Background | Cursor | Effects) || matches!(field.name, "solid" | "frosted")
}

/// The settings file.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Book {
    pub general: Values,
    /// What only some of the shells have, by the name of the shell.
    pub shells: Vec<(String, Values)>,
    pub keys: Values,
    pub schemes: Vec<Scheme>,
    /// Looks the user has kept.
    pub looks: Vec<(String, Values)>,
}

const HEAD: &str = "; kterm. The settings page (Ctrl + comma) writes these; what is missing here is as usual.\r\n";

impl Book {
    pub fn path() -> PathBuf {
        kit::settings::folder().join("terminal.txt")
    }

    pub fn load() -> Option<Self> {
        std::fs::read_to_string(Self::path()).ok().map(|text| Self::parse(&text))
    }

    pub fn save(&self) {
        let _ = std::fs::write(Self::path(), self.text());
    }

    pub fn parse(text: &str) -> Self {
        let mut book = Self::default();
        let mut parts: Vec<(String, Values)> = vec![(String::new(), Values::new())];
        for line in text.trim_start_matches('\u{FEFF}').lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with(';')) {
            if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                parts.push((name.trim().to_string(), Values::new()));
            } else if let (Some((name, value)), Some(part)) = (line.split_once('='), parts.last_mut()) {
                part.1.insert(name.trim().to_lowercase(), value.trim().to_string());
            }
        }
        for (name, values) in parts {
            let (kind, own) = name.split_once(' ').unwrap_or((&name, ""));
            match kind {
                "" => book.general.extend(values),
                "keys" => book.keys.extend(values),
                "shell" => book.shells.push((own.to_string(), values)),
                "look" => book.looks.push((own.to_string(), values)),
                "colours" => book.schemes.extend(scheme(own, &values)),
                _ => {}
            }
        }
        book
    }

    pub fn text(&self) -> String {
        let mut out = String::from(HEAD);
        let mut part = |name: &str, values: &Values| {
            if !name.is_empty() {
                out += &format!("\r\n[{name}]\r\n");
            }
            // In the order of the page, and what this version does not know at the end.
            let known = FIELDS.iter().filter_map(|field| values.get_key_value(field.name));
            let unknown = values.iter().filter(|(name, _)| about(name).is_none());
            known.chain(unknown).for_each(|(name, value)| out += &format!("{name} = {value}\r\n"));
        };
        part("", &self.general);
        if !self.keys.is_empty() {
            part("keys", &self.keys);
        }
        self.shells.iter().filter(|(_, values)| !values.is_empty()).for_each(|(name, values)| part(&format!("shell {name}"), values));
        self.looks.iter().for_each(|(name, values)| part(&format!("look {name}"), values));
        self.schemes.iter().for_each(|scheme| part(&format!("colours {}", scheme.name), &values_of(scheme)));
        out
    }

    fn own(&self, shell: &str) -> Option<&Values> {
        self.shells.iter().find(|(name, _)| name == shell).map(|(_, values)| values)
    }

    /// The value of a setting for a shell, or for all of them with an empty name.
    pub fn value<'a>(&'a self, shell: &str, name: &str) -> &'a str {
        let own = self.own(shell).and_then(|values| values.get(name));
        own.or_else(|| self.general.get(name)).map(String::as_str).unwrap_or_else(|| about(name).map_or("", |field| field.usual))
    }

    /// Whether a shell has a value of its own, or for all shells whether it is not as usual.
    pub fn is_own(&self, shell: &str, name: &str) -> bool {
        if shell.is_empty() { self.general.contains_key(name) } else { self.own(shell).is_some_and(|values| values.contains_key(name)) }
    }

    fn values(&mut self, shell: &str) -> &mut Values {
        if shell.is_empty() {
            return &mut self.general;
        }
        let at = self.shells.iter().position(|(name, _)| name == shell).unwrap_or_else(|| {
            self.shells.push((shell.to_string(), Values::new()));
            self.shells.len() - 1
        });
        &mut self.shells[at].1
    }

    pub fn set(&mut self, shell: &str, name: &str, value: &str) {
        let is_usual = shell.is_empty() && about(name).is_some_and(|field| field.usual == value);
        if is_usual {
            self.general.remove(name);
        } else {
            self.values(shell).insert(name.to_string(), value.to_string());
        }
    }

    pub fn forget(&mut self, shell: &str, name: &str) {
        self.values(shell).remove(name);
    }

    /// Puts a complete look on, instead of what decided the looks before.
    pub fn wear<'a>(&mut self, shell: &str, look: impl Iterator<Item = (&'a str, &'a str)>) {
        let values = self.values(shell);
        values.retain(|name, _| about(name).is_none_or(|field| !is_of_look(field)));
        if !shell.is_empty() {
            // What all shells have would show through otherwise.
            FIELDS.iter().filter(|field| is_of_look(field)).for_each(|field| _ = values.insert(field.name.into(), field.usual.into()));
        }
        for (name, value) in look {
            self.set(shell, name, value);
        }
    }

    /// What a look needs to be put on again later.
    pub fn worn(&self, shell: &str) -> Values {
        FIELDS.iter().filter(|field| is_of_look(field)).map(|field| (field, self.value(shell, field.name))).filter(|(field, value)| *value != field.usual).map(|(field, value)| (field.name.to_string(), value.to_string())).collect()
    }

    pub fn scheme(&self, name: &str) -> Scheme {
        let suite = if kit::theme::is_dark() { schemes::DARK } else { schemes::LIGHT };
        let name = if name == LIKE_THE_SUITE { suite } else { name };
        let own = self.schemes.iter().find(|scheme| scheme.name == name).cloned();
        own.or_else(|| schemes::known().into_iter().find(|scheme| scheme.name == name)).unwrap_or_else(|| schemes::known().swap_remove(0))
    }

    pub fn look(&self, shell: &str) -> Look {
        Look::new(self, shell)
    }
}

fn scheme(name: &str, values: &Values) -> Option<Scheme> {
    let color = |name: &str| schemes::hex(values.get(name)?);
    let mut colours = [0; 16];
    for (place, name) in colours.iter_mut().zip(COLOURS) {
        *place = color(name)?;
    }
    let (back, text) = (color("background")?, color("letters")?);
    Some(Scheme { name: name.to_string(), back, text, cursor: color("cursor colour").unwrap_or(text), mark: color("selection").unwrap_or(schemes::mix(back, text, 0.25)), colours })
}

fn values_of(scheme: &Scheme) -> Values {
    let rest = [("background", scheme.back), ("letters", scheme.text), ("cursor colour", scheme.cursor), ("selection", scheme.mark)];
    COLOURS.into_iter().zip(scheme.colours).chain(rest).map(|(name, color)| (name.to_string(), format!("{color:06X}"))).collect()
}

/// The settings of one shell, ready to be used.
#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    pub kind: Type,
    pub bold: bool,
    pub bold_is_brighter: bool,
    pub slanted: bool,
    pub scheme: Scheme,
    pub readable: f32,
    pub behind: Behind,
    pub moving: Option<Moving>,
    pub rests: bool,
    pub solid: f32,
    pub frosted: bool,
    pub edge: f32,
    pub header: f32,
    pub mac: bool,
    pub bar: &'static str,
    pub dim: f32,
    pub cells: (usize, usize),
    pub on_top: bool,
    pub cursor: &'static str,
    pub cursor_width: i32,
    pub blink: &'static str,
    pub glide: bool,
    pub tail: bool,
    pub lines: f32,
    pub glow: f32,
    pub vignette: f32,
    pub sparks: f32,
    pub stay: bool,
    pub copy_at_once: bool,
    pub right_pastes: bool,
    pub history: usize,
    pub wheel: f32,
    pub bell: &'static str,
    pub ask_to_close: bool,
    pub ask_to_paste: bool,
    pub hide_pointer: bool,
    pub at_end: &'static str,
    pub word_ends: String,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Behind {
    Nothing,
    Picture(Backing),
    Gradient { from: u32, to: u32, angle: f32, strength: f32 },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Backing {
    /// Nothing for the picture of the desktop.
    pub path: Option<PathBuf>,
    pub minutes: f32,
    pub fit: &'static str,
    /// Where it is, from 0 to 1 across and down.
    pub place: (f32, f32),
    pub strength: f32,
    pub blur: f32,
    pub light: f32,
    pub colour: f32,
    pub speed: f32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Moving {
    pub what: &'static str,
    pub amount: f32,
    pub speed: f32,
    pub color: u32,
}

impl Look {
    fn new(book: &Book, shell: &str) -> Self {
        let text = |name: &str| book.value(shell, name);
        let number = |name: &str| {
            let Some(Field { kind: Number(low, high, ..), usual, .. }) = about(name) else { return 0.0 };
            text(name).parse().or_else(|_| usual.parse()).unwrap_or(*low).clamp(*low, *high)
        };
        let yes = |name: &str| text(name) == "yes";
        let choice = |name: &str| -> &'static str {
            let Some(Field { kind: Choice(options), usual, .. }) = about(name) else { return "" };
            options.iter().find(|option| option.eq_ignore_ascii_case(text(name))).unwrap_or(usual)
        };
        let color = |name: &str| schemes::hex(text(name));

        let mut scheme = book.scheme(text("colours"));
        for (place, name) in [(&mut scheme.back, "background"), (&mut scheme.text, "letters"), (&mut scheme.mark, "selection"), (&mut scheme.cursor, "cursor colour")] {
            *place = color(name).unwrap_or(*place);
        }
        scheme.colours.iter_mut().zip(COLOURS).for_each(|(place, name)| *place = color(name).unwrap_or(*place));

        let weight = [200, 300, 400, 500, 600, 700][["thin", "light", "normal", "medium", "strong", "bold"].iter().position(|name| *name == choice("weight")).unwrap_or(2)];
        let place = PLACES.iter().position(|place| *place == choice("place")).unwrap_or(4);
        let behind = match choice("behind") {
            "gradient" => Behind::Gradient {
                from: color("first colour").unwrap_or(scheme.colours[4]),
                to: color("second colour").unwrap_or(scheme.colours[5]),
                angle: number("direction"),
                strength: number("strength") / 100.0,
            },
            "nothing" => Behind::Nothing,
            what => Behind::Picture(Backing {
                path: (what == "picture").then(|| PathBuf::from(text("picture"))),
                minutes: number("next picture"),
                fit: choice("fit"),
                place: ((place % 3) as f32 / 2.0, (place / 3) as f32 / 2.0),
                strength: number("strength") / 100.0,
                blur: number("blur"),
                light: number("brightness") / 100.0,
                colour: number("colourfulness") / 100.0,
                speed: number("speed") / 100.0,
            }),
        };
        let moving = Some(choice("moving")).filter(|what| *what != "nothing").map(|what| Moving {
            what,
            amount: number("amount") / 100.0,
            speed: number("moving speed") / 100.0,
            color: color("moving colour").unwrap_or(schemes::mix(scheme.back, scheme.text, 0.7)),
        });
        Self {
            kind: Type {
                family: text("font").to_string(),
                size: number("size") * 96.0 / 72.0,
                weight,
                bold: (weight + 300).min(900),
                line: number("line height") / 100.0,
                gap: number("letter space"),
                ligatures: yes("join signs"),
                sharp: choice("letter edges") == "sharp",
                strength: number("letter strength") / 100.0,
            },
            bold: yes("bold letters"),
            bold_is_brighter: yes("bold is brighter"),
            slanted: yes("slanted letters"),
            readable: number("readable"),
            behind,
            moving,
            rests: yes("rest in the background"),
            solid: number("solid") / 100.0,
            frosted: yes("frosted"),
            edge: number("edge"),
            header: if choice("header") == "slim" { 34.0 } else { 46.0 },
            mac: choice("buttons") == "Mac",
            bar: choice("scroll bar"),
            dim: number("dim other panes") / 100.0,
            cells: (number("columns") as usize, number("rows") as usize),
            on_top: yes("always on top"),
            cursor: choice("cursor"),
            cursor_width: number("cursor width") as i32,
            blink: choice("blink"),
            glide: yes("glide"),
            tail: yes("tail"),
            lines: number("screen lines") / 100.0,
            glow: number("glow") / 100.0,
            vignette: number("dark edges") / 100.0,
            sparks: number("sparks") / 100.0,
            stay: yes("stay in the folder"),
            copy_at_once: yes("copy at once"),
            right_pastes: choice("right click") == "paste",
            history: number("history") as usize,
            wheel: number("wheel"),
            bell: choice("bell"),
            ask_to_close: yes("ask before closing"),
            ask_to_paste: yes("ask before pasting lines"),
            hide_pointer: yes("hide the pointer"),
            at_end: choice("when a shell ends"),
            word_ends: Some(text("words end at")).filter(|ends| !ends.is_empty()).map_or_else(|| ",│`|:\"' ()[]{}<>\t".into(), |ends| format!("{ends} \t")),
            scheme,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_makes_sense() {
        for (i, field) in FIELDS.iter().enumerate() {
            assert!(FIELDS[..i].iter().all(|other| other.name != field.name), "{} twice", field.name);
            match field.kind {
                Number(low, high, step, _) => assert!(field.usual.parse::<f32>().is_ok_and(|usual| (low..=high).contains(&usual)) && step > 0.0, "{}", field.name),
                Switch => assert!(["yes", "no"].contains(&field.usual), "{}", field.name),
                Choice(options) => assert!(options.contains(&field.usual), "{}", field.name),
                _ => {}
            }
            if let Some((other, with)) = field.needs {
                let Some(Field { kind: Choice(options), .. }) = about(other) else { panic!("{} needs {other}", field.name) };
                assert!(with.iter().all(|value| options.contains(value)), "{}", field.name);
            }
        }
        for (name, values) in READY {
            for (setting, value) in values {
                let field = about(setting).unwrap_or_else(|| panic!("{name}: {setting}"));
                assert!(is_of_look(field), "{name}: {setting}");
                match field.kind {
                    Choice(options) => assert!(options.contains(value), "{name}: {setting}"),
                    Scheme => assert!(schemes::known().iter().any(|scheme| scheme.name == *value), "{name}: {value}"),
                    Colour => assert!(schemes::hex(value).is_some(), "{name}: {setting}"),
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn the_file_comes_back_as_it_was() {
        let mut book = Book::default();
        book.set("", "font", "0xProto Nerd Font");
        book.set("", "size", "11");
        book.set("PowerShell", "colours", "Mine");
        book.set("PowerShell", "solid", "80");
        book.keys.insert("find".into(), "Ctrl+F".into());
        book.schemes.push(Scheme { name: "Mine".into(), back: 0x101010, ..schemes::known()[4].clone() });
        book.looks.push(("Cosy".into(), Values::from([("glow".into(), "20".into())])));
        assert!(!book.is_own("", "size") && book.is_own("PowerShell", "solid"), "what is as usual is not written down");
        let again = Book::parse(&book.text());
        assert_eq!(again, book);
        assert_eq!((again.look("PowerShell").scheme.back, again.look("PowerShell").solid, again.look("cmd").solid), (0x101010, 0.8, 1.0));
        assert_eq!(again.look("PowerShell").kind.family, "0xProto Nerd Font");
    }

    #[test]
    fn nonsense_in_the_file_does_no_harm() {
        let book = Book::parse("size = huge\ncolours = none such\nbehind = PICTURE\n[shell x]\nsize = 900\n[broken\nfont\n= 3\n[colours half]\nred = 12\n");
        assert_eq!((book.look("").kind.size.round(), book.look("x").kind.size.round()), (15.0, 53.0));
        assert!(book.schemes.is_empty() && matches!(book.look("").behind, Behind::Picture(_)));
    }

    #[test]
    fn a_look_replaces_the_one_before() {
        let mut book = Book::default();
        book.set("", "font", "Consolas");
        for (name, values) in READY {
            book.wear("", values.iter().copied());
            assert_eq!(book.worn("").len(), values.len(), "{name}");
        }
        book.wear("cmd", READY[0].1.iter().copied());
        assert_eq!((book.look("cmd").lines, book.look("").lines, book.look("cmd").kind.family.as_str()), (0.0, 0.45, "Consolas"));
    }
}
