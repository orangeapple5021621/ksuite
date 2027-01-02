//! Picture files and the clipboard of a Linux desktop.

use crate::grab::Shot;
use kit::pictures::{self, Kind, USUAL_DPI};
use kit::{uri, window};
use std::io::{Error, Result};
use std::path::Path;

/// How close to the picture a JPEG stays, out of 100.
const GOOD: u8 = 92;

/// The bytes of a picture file, a JPEG or a PNG.
pub fn encoded(shot: &Shot, jpeg: bool) -> Result<Vec<u8>> {
    let is_clear = !jpeg && shot.px.iter().any(|p| p >> 24 != 255);
    pictures::write(if jpeg { Kind::Jpeg(GOOD) } else { Kind::Png }, (shot.w as usize, shot.h as usize), &shot.px, is_clear, USUAL_DPI).ok_or_else(|| Error::other("there is nothing in it"))
}

pub fn open(path: &Path) -> Result<Shot> {
    let picture = pictures::read(&std::fs::read(path)?).ok_or_else(|| Error::other("this is no picture"))?;
    Ok(Shot { w: picture.w as i32, h: picture.h as i32, px: picture.px })
}

pub fn copy(_: &Shot, png: &[u8]) -> bool {
    window::copy_as(vec![("image/png", png.into())]);
    true
}

/// Puts a file itself there, to be pasted into a folder or a chat.
pub fn copy_file(path: &Path) -> bool {
    let link = uri::of_path(path);
    window::copy_as(vec![("text/uri-list", format!("{link}\r\n").into()), ("x-special/gnome-copied-files", format!("copy\n{link}").into())]);
    true
}

/// Opens something with the program that the desktop has for it, or with this one.
pub fn start(what: &Path, with: Option<&str>) {
    match with {
        Some(program) => _ = kit::begin(std::process::Command::new(program).arg(what)),
        None => _ = kit::open(&what.to_string_lossy()),
    }
}

/// Opens the folder of a file, with the file marked in it.
pub fn show(path: &Path) {
    let _ = kit::show_in_folder(path);
}
