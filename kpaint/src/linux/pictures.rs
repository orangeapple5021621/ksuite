//! Reading and writing the usual kinds of pictures where the system does not.

use crate::blend::lay;
use crate::files::{fit, Found, Kind};
use kit::pictures::{self, Flat};
use std::path::Path;

impl From<Flat> for Found {
    fn from(flat: Flat) -> Self {
        Self { w: flat.w, h: flat.h, px: flat.px, dpi: flat.dpi }
    }
}

pub fn read(bytes: &[u8]) -> Option<Found> {
    pictures::read(bytes).filter(|flat| fit(flat.w, flat.h).is_ok()).map(Found::from)
}

pub fn write(kind: Kind, size: (usize, usize), px: &[u32], solid: bool, dpi: f32) -> Result<Vec<u8>, &'static str> {
    let kind = match kind {
        Kind::Png => pictures::Kind::Png,
        Kind::Bmp => pictures::Kind::Bmp,
        Kind::Tiff => pictures::Kind::Tiff,
        Kind::Jpeg(quality) => pictures::Kind::Jpeg(quality),
    };
    let on_white = || px.iter().map(|p| lay(0xFFFF_FFFF, *p)).collect::<Vec<u32>>();
    let written = if solid { pictures::write(kind, size, &on_white(), false, dpi) } else { pictures::write(kind, size, px, true, dpi) };
    written.ok_or("it is too large for this kind of file")
}

/// A GIF of one picture. `places` says for each pixel which of the colours it has.
pub fn write_gif(size: (usize, usize), places: &[u8], colours: &[u32], clear: Option<u8>) -> Result<Vec<u8>, &'static str> {
    pictures::write_gif(size, places, colours, clear).ok_or("it is too large for this kind of file")
}

pub fn replace(new: &Path, old: &Path) -> std::io::Result<()> {
    // Who may open the old file stays as it was.
    if let Ok(about) = std::fs::metadata(old) {
        let _ = std::fs::set_permissions(new, about.permissions());
    }
    std::fs::rename(new, old)
}
