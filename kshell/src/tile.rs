//! Icons for what has no good one of its own, in the shape of the suite's icons.

use crate::roll::ICON;
use kit::{rgb, theme, Align, Canvas, Rect, Sprite, Style, Text};
#[cfg(windows)]
use std::path::{Path, PathBuf};

const WHOLE: Rect = Rect { x: 0.0, y: 0.0, w: ICON as f32, h: ICON as f32 };
const ROUND: f32 = ICON as f32 / 4.0;

/// A white sign of Windows' icon font.
pub fn sign(glyph: &str, text: &mut Text) -> Sprite {
    written(glyph, Style::icon(ICON as f32 * 0.5), text)
}

/// The first letter of a name.
pub fn letter(name: &str, text: &mut Text) -> Sprite {
    let first = name.chars().find(|c| c.is_alphanumeric()).map_or("?".into(), |c| c.to_uppercase().to_string());
    written(&first, Style::ui(ICON as f32 * 0.54, 600), text)
}

fn written(what: &str, style: Style, text: &mut Text) -> Sprite {
    drawn(|c| {
        c.fill(WHOLE, ROUND, rgb(0x1D1D1F));
        text.draw(c, what, style, WHOLE.centre(), Align::Centre, theme::WHITE);
    })
}

/// The cover that Steam keeps of a game, or None if `path` is no game of Steam.
#[cfg(windows)]
pub fn cover(path: &str) -> Option<Sprite> {
    let number = path.strip_prefix("steam://rungameid/")?;
    let steam = kit::registry::text(kit::registry::USER, r"Software\Valve\Steam", "SteamPath")?;
    let picture = find(&Path::new(&steam).join(r"appcache\librarycache").join(number))?;
    let picture = kit::icon::thumbnail(&picture.to_string_lossy().replace('/', "\\"), 256)?;
    Some(drawn(|c| c.cover(&picture, WHOLE, ROUND, 1.0)))
}

/// Newer games keep their pictures one folder further down.
#[cfg(windows)]
fn find(folder: &Path) -> Option<PathBuf> {
    let inside: Vec<PathBuf> = std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).collect();
    let is_cover = |path: &&PathBuf| path.file_stem().is_some_and(|name| name == "library_600x900" || name == "library_capsule");
    inside.iter().find(is_cover).cloned().or_else(|| inside.iter().filter(|path| path.is_dir()).find_map(|path| find(path)))
}

fn drawn(draw: impl FnOnce(&mut Canvas)) -> Sprite {
    let mut canvas = Canvas::exact(ICON as i32, ICON as i32);
    draw(&mut canvas);
    Sprite::new(ICON, canvas.pixels().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_has_round_corners_and_something_on_it() {
        let mut text = Text::new();
        for tile in [sign("\u{E7F4}", &mut text), letter("(x) 7", &mut text)] {
            assert_eq!((tile.px.len(), tile.px[0] >> 24), (ICON * ICON, 0));
            assert!(tile.px.iter().any(|p| *p == 0xFFFF_FFFF), "the sign is missing");
        }
        #[cfg(windows)]
        assert!(cover("C:\\Windows").is_none());
    }
}
