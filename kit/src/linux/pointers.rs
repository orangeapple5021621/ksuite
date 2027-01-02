//! Pointers as pictures, for what a display does not draw by name.

use super::screen::Fall;

pub struct Pointers {
    theme: xcursor::CursorTheme,
    size: u32,
}

/// Its pixels are as the display wants them: the strength first, and the colours already weakened by it.
pub struct Shape {
    pub size: (i32, i32),
    /// The point that points.
    pub hot: (i32, i32),
    pub pixels: Vec<u32>,
}

impl Pointers {
    pub fn new(theme: Option<String>, size: Option<u32>) -> Self {
        const USUAL: u32 = 24;
        let theme = theme.or_else(|| std::env::var("XCURSOR_THEME").ok()).unwrap_or_else(|| "default".into());
        let size = size.or_else(|| std::env::var("XCURSOR_SIZE").ok()?.parse().ok()).unwrap_or(USUAL);
        Self { theme: xcursor::CursorTheme::load(&theme), size }
    }

    /// The first of these names that the theme has.
    pub fn find(&self, names: &[&'static str]) -> Option<(&'static str, Shape)> {
        let (name, file) = names.iter().find_map(|name| Some((*name, self.theme.load_icon(name)?)))?;
        let images = xcursor::parser::parse_xcursor(&std::fs::read(file).ok()?)?;
        let image = images.iter().min_by_key(|image| image.size.abs_diff(self.size))?;
        let pixels = image.pixels_rgba.chunks_exact(4).map(|from| u32::from_le_bytes([from[2], from[1], from[0], from[3]])).collect();
        Some((name, Shape { size: (image.width as i32, image.height as i32), hot: (image.xhot as i32, image.yhot as i32), pixels }))
    }
}

/// What sets of pointers call the one that says what letting go of something does.
pub fn names_of(fall: Fall) -> &'static [&'static str] {
    match fall {
        Fall::Nothing => &["dnd-no-drop", "no-drop", "dnd-none", "not-allowed", "left_ptr", "default"],
        Fall::Copy => &["dnd-copy", "copy", "left_ptr", "default"],
        Fall::Move => &["dnd-move", "left_ptr", "default"],
        Fall::Link => &["dnd-link", "alias", "link", "left_ptr", "default"],
    }
}
