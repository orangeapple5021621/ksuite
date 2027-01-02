//! Pictures out of Windows' own files, in the highlight colour. They are read from the PC, so none of them ships with the suite.

use crate::canvas::Sprite;
use crate::hue::{channels, recolour};
use crate::{icon, scale, theme};
use std::path::PathBuf;

/// The file of a picture, and its number in there.
pub type Art = (&'static str, u16);

/// White lines on grey, which get a body.
pub const CALCULATOR: Art = ("calc.exe", 0);

/// Before the name that a picture has on a `Shelf`.
pub const MARK: &str = "art:";

/// The name of a picture on a `Shelf`, for a square of `side`. It changes with the highlight colour.
pub fn name((file, number): Art, side: f32) -> String {
    let colour = theme::accent().premultiply(1.0) & 0x00FF_FFFF;
    format!("{MARK}{colour:06x}:{side}:{number}:{file}")
}

/// The picture with this name, as large as the largest screen needs it.
pub fn load(name: &str) -> Option<Sprite> {
    let mut parts = name.strip_prefix(MARK)?.splitn(4, ':');
    let colour = u32::from_str_radix(parts.next()?, 16).ok()?;
    let side: f32 = parts.next()?.parse().ok()?;
    let (number, file) = (parts.next()?.parse().ok()?, parts.next()?);
    drawn((file, number), (side * scale::largest()).round() as i32, colour)
}

/// A picture in another colour than its own.
pub fn drawn((file, number): (&str, u16), size: i32, colour: u32) -> Option<Sprite> {
    let picture = |size| places(file).iter().find_map(|path| icon::in_file(path.to_str()?, number, size));
    if (file, number) == CALCULATOR {
        return Some(icon::normalise(&embody(&picture(256)?, colour), size as usize));
    }
    let mut picture = picture(size)?;
    recolour(&mut picture, colour);
    Some(picture)
}

/// Windows keeps most of its pictures apart from the programs they belong to, and the suite keeps the programs it stands in for.
fn places(file: &str) -> [PathBuf; 4] {
    let folder = |name: &str, usual: &str| PathBuf::from(std::env::var_os(name).unwrap_or(usual.into()));
    let windows = folder("SystemRoot", r"C:\Windows");
    let kept = folder("ProgramFiles", r"C:\Program Files").join(r"K Suite\Removed\WINDOWS\System32");
    [windows.join(format!(r"SystemResources\{file}.mun")), kept.join(file), windows.join("System32").join(file), windows.join(file)]
}

/// Makes a coloured thing out of white lines on a dark square: what lies around them leaves, their outline becomes the body,
/// and the lines in there stay white.
fn embody(lines: &Sprite, colour: u32) -> Sprite {
    let side = lines.size;
    let light = |p: u32| channels(p)[1];
    let ground = light(lines.px[0]);
    let line: Vec<f32> = lines.px.iter().map(|p| ((light(*p) - ground) / (1.0 - ground)).clamp(0.0, 1.0)).collect();
    let around = |at: usize| {
        let (x, y) = (at % side, at / side);
        [(x > 0).then(|| at - 1), (x + 1 < side).then(|| at + 1), (y > 0).then(|| at - side), (y + 1 < side).then(|| at + side)].into_iter().flatten()
    };
    let spread = |mut open: Vec<usize>, is_line: bool| {
        let mut reached = vec![false; side * side];
        while let Some(at) = open.pop() {
            if !reached[at] && (line[at] >= 0.5) == is_line {
                reached[at] = true;
                open.extend(around(at));
            }
        }
        reached
    };
    let outside = spread(vec![0], false);
    let outline = spread((0..side * side).filter(|at| outside[*at]).flat_map(around).collect(), true);
    let px = (0..side * side).map(|at| {
        let (alpha, white) = match (outside[at], outline[at]) {
            (true, _) => (line[at], 0.0),
            (_, true) => (1.0, 0.0),
            _ => (1.0, line[at]),
        };
        // Lit from above, like Windows' other pictures.
        let shade = 1.08 - 0.22 * (at / side) as f32 / side as f32;
        let [r, g, b] = channels(colour).map(|c| (((c * shade).min(1.0) * (1.0 - white) + white) * alpha * 255.0 + 0.5) as u32);
        ((alpha * 255.0 + 0.5) as u32) << 24 | r << 16 | g << 8 | b
    });
    Sprite::new(side, px.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_become_a_thing() {
        // A frame of five by five with a dot in its middle.
        let picture = ["       ", " ##### ", " #   # ", " # # # ", " #   # ", " ##### ", "       "].concat();
        let lines = Sprite::new(7, picture.chars().map(|c| if c == '#' { 0xFFFF_FFFF } else { 0xFF46_4646 }).collect());
        let thing = embody(&lines, 0xFF7A1F);
        let at = |x: usize, y: usize| thing.px[y * 7 + x];
        assert!(at(0, 0) == 0 && at(6, 3) == 0);
        assert!(at(3, 3) == 0xFFFF_FFFF && at(1, 1) != 0xFFFF_FFFF && at(1, 1) >> 24 == 255);
        assert!(at(2, 2) >> 24 == 255 && at(2, 2) != 0xFFFF_FFFF);
    }

    #[test]
    fn names_lead_to_pictures() {
        let picture = load(&name(("imageres.dll", 78), 32.0)).expect("the shield is in every Windows");
        assert_eq!(picture.size, (32.0 * scale::largest()).round() as usize);
        assert!(load(&name(("imageres.dll", 9999), 32.0)).is_none() && load("art:nonsense").is_none());
    }

    #[test]
    fn every_page_and_item_has_one() {
        let pages = crate::pages::PAGES.iter().map(|page| (page.name, page.art));
        let all = crate::panel::items().map(|item| (item.name, item.art)).chain(pages);
        let missing: Vec<&str> = all.filter(|(_, art)| load(&name(*art, 32.0)).is_none()).map(|(name, _)| name).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
