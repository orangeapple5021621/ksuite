//! What the window shows of programs, wherever that comes from.

use crate::native::offer::Offer;

/// A program and what this PC would get.
#[derive(Clone)]
pub struct About {
    pub offer: Offer,
    /// Where it comes from, or why it is not for this PC.
    pub from: Result<Source, String>,
}

#[derive(Clone, Default)]
pub struct Source {
    pub site: String,
    /// What else has to be installed with it.
    pub needs: Vec<String>,
    /// What starts it in a terminal.
    pub commands: Vec<String>,
}

/// Programs for the first page that are for the same thing.
pub struct Group {
    pub name: &'static str,
    pub cards: Vec<Card>,
}

pub struct Card {
    pub id: String,
    pub name: String,
    pub words: &'static str,
    /// For `Shelf`.
    pub icon: String,
}
