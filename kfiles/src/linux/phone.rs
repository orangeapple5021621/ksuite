//! Phones are folders like all others here, as the desktop makes them some. See `drives`.

use crate::folder::Entry;
use kit::{Sprite, Win};
use std::io::{ErrorKind, Result};
use std::path::{Path, PathBuf};

/// What happens where something of the same name is.
pub enum Meets {
    Replaces,
}

pub fn is(_: &Path) -> bool {
    false
}

pub fn takes_files(_: &Path) -> bool {
    false
}

pub fn names() -> Vec<(String, PathBuf)> {
    Vec::new()
}

pub fn look() {}

pub fn read(_: &Path, _: &mut dyn FnMut(&[Entry]) -> bool) -> Result<Vec<Entry>> {
    Err(ErrorKind::NotFound.into())
}

pub fn preview(_: &Path, _: i32) -> Option<Sprite> {
    None
}

pub fn fetch(_: &[PathBuf], _: &Path, _: Meets) -> Option<Vec<PathBuf>> {
    None
}

pub fn bring_over(_: &[PathBuf]) -> Option<PathBuf> {
    None
}

pub fn open(_: Win, _: PathBuf) {}

pub fn delete(_: &[PathBuf]) -> bool {
    false
}

pub fn rename(_: &Path, _: &str) {}

pub fn new_folder(_: &Path) -> Result<PathBuf> {
    Err(ErrorKind::NotFound.into())
}

pub fn has_copied() -> bool {
    false
}

pub fn copy(_: Win, _: &[PathBuf]) {}
