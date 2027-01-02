//! What a page is made of. The pages describe themselves with these, and the view draws them.

use crate::pages::art::Art;
use crate::pages::Page;
use std::sync::Arc;

/// What the user did to a row.
#[derive(Clone, PartialEq, Debug)]
pub enum Change {
    Press,
    On(bool),
    /// 0 to 1.
    Level(f32),
    Pick(usize),
    Text(String),
}

pub type Act = Arc<dyn Fn(Change) + Send + Sync>;

#[derive(Clone)]
pub enum Control {
    Value(String),
    Switch(bool),
    /// A slider from 0 to 1, and how to write its value.
    Level(f32, fn(f32) -> String),
    Pick { options: Vec<String>, chosen: usize },
    Colours { options: Vec<u32>, chosen: usize },
    /// Words to type. A hidden one shows dots.
    Field { text: String, hint: &'static str, hidden: bool },
    /// How full something is, with a note next to it.
    Meter(f32, String),
    Button(&'static str),
    /// A button that asks once more before it acts.
    Careful(&'static str),
    /// Leads somewhere else.
    Link,
    /// Shows more below itself, or does so already.
    Fold(bool),
    /// Several ways on, for a card.
    Ways(Vec<&'static str>),
    Chart(Chart),
}

/// Squares that show whether a screen has its colours right.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Chart {
    /// Lines of black and white around a grey that is as bright as both together.
    Middle,
    Dark,
    Light,
    Grey,
}

/// How the rows of a group lie.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Shape {
    /// One below the other.
    #[default]
    Rows,
    /// Side by side, each with a picture.
    Tiles,
    /// Large ones with several ways on.
    Cards,
    /// Side by side, each with a picture above its words.
    Charts,
}

#[derive(Clone)]
pub struct Row {
    pub glyph: &'static str,
    /// The program or file whose icon is shown instead of the glyph.
    pub icon: Option<String>,
    /// The picture of Windows that a tile shows instead of either.
    pub art: Option<Art>,
    pub title: String,
    pub note: String,
    pub control: Control,
    pub act: Option<Act>,
}

impl Row {
    fn new(glyph: &'static str, title: impl Into<String>, control: Control, act: Option<Act>) -> Self {
        Self { glyph, icon: None, art: None, title: title.into(), note: String::new(), control, act }
    }

    pub fn value(glyph: &'static str, title: impl Into<String>, value: impl Into<String>) -> Self {
        Self::new(glyph, title, Control::Value(value.into()), None)
    }

    pub fn meter(glyph: &'static str, title: impl Into<String>, full: f32, value: impl Into<String>) -> Self {
        Self::new(glyph, title, Control::Meter(full, value.into()), None)
    }

    pub fn switch(glyph: &'static str, title: impl Into<String>, on: bool, act: impl Fn(bool) + Send + Sync + 'static) -> Self {
        let act = move |change| if let Change::On(on) = change { act(on) };
        Self::new(glyph, title, Control::Switch(on), Some(Arc::new(act)))
    }

    pub fn level(glyph: &'static str, title: impl Into<String>, at: f32, shown: fn(f32) -> String, act: impl Fn(f32) + Send + Sync + 'static) -> Self {
        let act = move |change| if let Change::Level(at) = change { act(at) };
        Self::new(glyph, title, Control::Level(at.clamp(0.0, 1.0), shown), Some(Arc::new(act)))
    }

    pub fn pick(glyph: &'static str, title: impl Into<String>, options: Vec<String>, chosen: usize, act: impl Fn(usize) + Send + Sync + 'static) -> Self {
        let act = move |change| if let Change::Pick(i) = change { act(i) };
        Self::new(glyph, title, Control::Pick { options, chosen }, Some(Arc::new(act)))
    }

    pub fn colours(glyph: &'static str, title: impl Into<String>, options: Vec<u32>, chosen: usize, act: impl Fn(usize) + Send + Sync + 'static) -> Self {
        let act = move |change| if let Change::Pick(i) = change { act(i) };
        Self::new(glyph, title, Control::Colours { options, chosen }, Some(Arc::new(act)))
    }

    /// `hint` says what to type while the field is empty.
    pub fn field(glyph: &'static str, title: impl Into<String>, text: impl Into<String>, hint: &'static str, act: impl Fn(&str) + Send + Sync + 'static) -> Self {
        let act = move |change| if let Change::Text(text) = change { act(&text) };
        Self::new(glyph, title, Control::Field { text: text.into(), hint, hidden: false }, Some(Arc::new(act)))
    }

    /// A field for a password.
    pub fn secret(glyph: &'static str, title: impl Into<String>, hint: &'static str, act: impl Fn(&str) + Send + Sync + 'static) -> Self {
        let field = Self::field(glyph, title, "", hint, act);
        Self { control: Control::Field { text: String::new(), hint, hidden: true }, ..field }
    }

    pub fn careful(glyph: &'static str, title: impl Into<String>, label: &'static str, act: impl Fn() + Send + Sync + 'static) -> Self {
        Self::new(glyph, title, Control::Careful(label), Some(Arc::new(move |_| act())))
    }

    pub fn button(glyph: &'static str, title: impl Into<String>, label: &'static str, act: impl Fn() + Send + Sync + 'static) -> Self {
        Self::new(glyph, title, Control::Button(label), Some(Arc::new(move |_| act())))
    }

    pub fn fold(glyph: &'static str, title: impl Into<String>, is_open: bool, act: impl Fn() + Send + Sync + 'static) -> Self {
        Self::new(glyph, title, Control::Fold(is_open), Some(Arc::new(move |_| act())))
    }

    /// Leads to another page of this program.
    pub fn inside(glyph: &'static str, title: impl Into<String>, page: Page) -> Self {
        Self::new(glyph, title, Control::Link, Some(Arc::new(move |_| crate::worker::go(page))))
    }

    /// Opens something that is not part of this program.
    pub fn link(glyph: &'static str, title: impl Into<String>, target: impl Into<String>) -> Self {
        Self::program(glyph, title, target, "")
    }

    /// Starts a program and tells it something.
    pub fn program(glyph: &'static str, title: impl Into<String>, target: impl Into<String>, told: impl Into<String>) -> Self {
        let (target, told) = (target.into(), told.into());
        Self::new(glyph, title, Control::Link, Some(Arc::new(move |_| crate::open(&target, &told))))
    }

    pub fn note(self, note: impl Into<String>) -> Self {
        Self { note: note.into(), ..self }
    }

    pub fn icon(self, path: impl Into<String>) -> Self {
        Self { icon: Some(path.into()), ..self }
    }

}

/// What only the Control Panel and the tools for Windows have.
#[cfg(windows)]
impl Row {
    /// Leads to another page, where the row with this title lights up.
    pub fn lead(glyph: &'static str, title: impl Into<String>, page: Page, row: &'static str) -> Self {
        Self::new(glyph, title, Control::Link, Some(Arc::new(move |_| crate::pages::panel::go(page, row))))
    }

    /// Leads to a page itself, and to others or to single rows by its `ways`.
    pub fn card(glyph: &'static str, title: impl Into<String>, page: Page, ways: Vec<(&'static str, Page, &'static str)>) -> Self {
        let names = ways.iter().map(|(name, ..)| *name).collect();
        Self::new(glyph, title, Control::Ways(names), Some(Arc::new(move |change| match change {
            Change::Pick(i) => crate::pages::panel::go(ways[i].1, ways[i].2),
            _ => crate::worker::go(page),
        })))
    }

    pub fn chart(chart: Chart, title: impl Into<String>, note: impl Into<String>) -> Self {
        Self::new("", title, Control::Chart(chart), None).note(note)
    }

    pub fn art(self, art: Art) -> Self {
        Self { art: Some(art), ..self }
    }
}

#[derive(Clone, Default)]
pub struct Group {
    pub title: String,
    pub rows: Vec<Row>,
    pub shape: Shape,
}

impl Group {
    pub fn new(title: impl Into<String>, rows: Vec<Row>) -> Self {
        Self { title: title.into(), rows, shape: Shape::Rows }
    }

    pub fn tiles(title: impl Into<String>, rows: Vec<Row>) -> Self {
        Self { shape: Shape::Tiles, ..Self::new(title, rows) }
    }

    pub fn charts(title: impl Into<String>, rows: Vec<Row>) -> Self {
        Self { shape: Shape::Charts, ..Self::new(title, rows) }
    }

    pub fn cards(rows: Vec<Row>) -> Self {
        Self { shape: Shape::Cards, ..Self::new("", rows) }
    }
}

pub fn percent(value: f32) -> String {
    format!("{:.0}%", value * 100.0)
}

/// Where `now` is in a list of values, or the nearest one below it.
pub fn nearest(values: &[u32], now: u32) -> usize {
    values.iter().rposition(|value| *value <= now).unwrap_or(0)
}
