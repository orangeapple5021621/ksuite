//! What a page is made of. The pages describe themselves with these, and the view draws them.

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
}

#[derive(Clone)]
pub struct Row {
    pub glyph: &'static str,
    /// The program or file whose icon is shown instead of the glyph.
    pub icon: Option<String>,
    pub title: String,
    pub note: String,
    pub control: Control,
    pub act: Option<Act>,
}

impl Row {
    fn new(glyph: &'static str, title: impl Into<String>, control: Control, act: Option<Act>) -> Self {
        Self { glyph, icon: None, title: title.into(), note: String::new(), control, act }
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
        let target = target.into();
        Self::new(glyph, title, Control::Link, Some(Arc::new(move |_| crate::open(&target, ""))))
    }

    pub fn note(self, note: impl Into<String>) -> Self {
        Self { note: note.into(), ..self }
    }

    pub fn icon(self, path: impl Into<String>) -> Self {
        Self { icon: Some(path.into()), ..self }
    }
}

#[derive(Clone, Default)]
pub struct Group {
    pub title: String,
    pub rows: Vec<Row>,
}

impl Group {
    pub fn new(title: impl Into<String>, rows: Vec<Row>) -> Self {
        Self { title: title.into(), rows }
    }
}

pub fn percent(value: f32) -> String {
    format!("{:.0}%", value * 100.0)
}

/// Where `now` is in a list of values, or the nearest one below it.
pub fn nearest(values: &[u32], now: u32) -> usize {
    values.iter().rposition(|value| *value <= now).unwrap_or(0)
}
