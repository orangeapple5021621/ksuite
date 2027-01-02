//! A picture that lies on the clipboard.

use crate::picture::is_picture;
use kit::window::{on_clipboard, paste_first, FILES};

/// As programs hand them over.
const PICTURES: [&str; 6] = ["image/png", "image/jpeg", "image/bmp", "image/tiff", "image/webp", "image/gif"];

/// A picture that was copied, if no text was copied with it.
pub fn picture() -> Option<Vec<u8>> {
    if let Some(files) = paste_first(&[FILES]) {
        let files = kit::uri::to_paths(&String::from_utf8_lossy(&files));
        return files.iter().find(|file| is_picture(file)).and_then(|file| std::fs::read(file).ok());
    }
    let has_text = on_clipboard().iter().any(|kind| kind.starts_with("text/plain") || super::page::RICH.contains(&kind.as_str()));
    if has_text { None } else { paste_first(&PICTURES) }
}
