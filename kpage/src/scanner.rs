//! Scanners, and what is asked of them.

pub use crate::native::scanner::{all, in_words, is_end, offline, Scanner};
use std::path::PathBuf;

pub const USUAL_DOTS: [i32; 8] = [75, 100, 150, 200, 300, 400, 600, 1200];

#[derive(Clone, PartialEq, Debug)]
pub struct Known {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Source {
    #[default]
    Glass,
    Feeder,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Colour {
    #[default]
    Colour,
    Grey,
    Black,
}

/// One place that pages are read from. Sizes are in inches.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Bed {
    pub size: (f32, f32),
    pub dots: Vec<i32>,
    pub colours: Vec<Colour>,
    pub both_sides: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Abilities {
    pub glass: Option<Bed>,
    pub feeder: Option<Bed>,
}

impl Abilities {
    pub fn bed(&self, source: Source) -> Option<&Bed> {
        match source {
            Source::Glass => self.glass.as_ref(),
            Source::Feeder => self.feeder.as_ref(),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Choices {
    pub source: Source,
    pub both_sides: bool,
    pub colour: Colour,
    pub dots: i32,
    /// Left, top, width and height in inches. All of it without this.
    pub area: Option<[f32; 4]>,
}

pub enum Heard {
    /// The page that is being read, and how much of it is there.
    Part(usize, f32),
    Page(PathBuf),
}
