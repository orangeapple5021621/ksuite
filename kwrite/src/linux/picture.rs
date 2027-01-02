//! Reads the pictures that come into a document.

use crate::model::INCH;
use kit::pictures::{self, Kind};

/// How large a picture is on paper, and the picture as PNG if `turns`.
pub fn look_at(bytes: &[u8], turns: bool) -> Option<(Option<Vec<u8>>, (i32, i32))> {
    let flat = pictures::read(bytes)?;
    let dots = if flat.dpi >= 30.0 { flat.dpi } else { pictures::USUAL_DPI };
    let long = |pixels: usize| (pixels as f32 / dots * INCH as f32).round() as i32;
    let size = (long(flat.w), long(flat.h));
    if !turns {
        return Some((None, size));
    }
    let is_clear = flat.px.iter().any(|px| px >> 24 < 255);
    Some((Some(pictures::write(Kind::Png, (flat.w, flat.h), &flat.px, is_clear, flat.dpi)?), size))
}
