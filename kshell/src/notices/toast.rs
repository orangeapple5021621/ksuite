//! What a notification says and does.

#[cfg(windows)]
use crate::host::slate::Line;
use std::path::PathBuf;

/// What a click does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Tells the app, with the words that it wrote down for this.
    App(String),
    #[cfg(windows)]
    Open(String),
    /// Tells a program that said it with its icon in the background.
    #[cfg(windows)]
    Program(Line),
    /// Just closes the card.
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sound {
    None,
    /// One of the sounds of the system, by its name there.
    Named(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub title: String,
    pub text: String,
    /// The small print, such as the website that a browser speaks for.
    pub source: String,
    pub logo: Option<PathBuf>,
    pub round_logo: bool,
    pub picture: Option<PathBuf>,
    /// How far something is, from 0 to 1, and what is said about it.
    pub progress: Option<(Option<f32>, String)>,
    pub click: Act,
    pub buttons: Vec<(String, Act)>,
    pub sound: Sound,
    /// Stays for 25 seconds, or until somebody does something about it.
    pub is_long: bool,
    pub waits: bool,
}

impl Toast {
    pub fn empty() -> Self {
        Self {
            title: String::new(),
            text: String::new(),
            source: String::new(),
            logo: None,
            round_logo: false,
            picture: None,
            progress: None,
            click: Act::Close,
            buttons: Vec::new(),
            sound: Sound::None,
            is_long: false,
            waits: false,
        }
    }
}
