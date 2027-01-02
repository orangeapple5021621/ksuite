//! Pictures from the clipboard and onto it.

use crate::files::{self, Found};
use windows::Win32::Foundation::HWND;

/// Best first: nothing is lost in a PNG.
const KINDS: [&str; 7] = ["image/png", "image/webp", "image/bmp", "image/tiff", "image/jpeg", "image/gif", "image/x-bmp"];
const FILES: &str = "text/uri-list";

pub fn has_picture() -> bool {
    kit::window::on_clipboard().iter().any(|kind| kind == FILES || KINDS.contains(&kind.as_str()))
}

/// How large the picture on the clipboard is.
pub fn size() -> Option<(usize, usize)> {
    kit::pictures::size(&kit::window::paste_first(&KINDS)?)
}

/// The picture on the clipboard, or that in the first file there.
pub fn paste(_: HWND) -> Option<Found> {
    let from_file = || {
        let list = kit::window::paste_first(&[FILES])?;
        let path = kit::uri::to_paths(&String::from_utf8_lossy(&list)).into_iter().next()?;
        let picture = files::open(&path).ok()?;
        let (w, h) = (picture.state.w, picture.state.h);
        Some(Found { w, h, px: picture.state.merged(picture.whole()), dpi: picture.dpi })
    };
    kit::window::paste_first(&KINDS).and_then(|bytes| files::decode(&bytes).ok()).or_else(from_file)
}

pub fn copy(_: HWND, w: usize, h: usize, px: &[u32]) -> bool {
    let Ok(png) = files::png(w, h, px, 96.0) else { return false };
    kit::window::copy_as(vec![("image/png", png)]);
    true
}
