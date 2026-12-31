//! Pictures out of Windows' own files, in the highlight colour. They are read from the PC, so none of them ships with the suite.

use crate::canvas::Sprite;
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

/// Gives everything that has a colour the hue of this one. White, black and metal stay as they are.
pub fn recolour(picture: &mut Sprite, colour: u32) {
    /// How bright Windows' blue is, which most of its pictures are made of.
    const USUAL: f32 = 0.62;
    /// From here on something counts as coloured.
    const COLOURED: f32 = 0.09;
    let [light, a, b] = seen(channels(colour));
    let strength = a.hypot(b).max(0.001);
    for p in picture.px.iter_mut().filter(|p| **p >> 24 != 0) {
        let alpha = (*p >> 24) as f32 / 255.0;
        let [l, x, y] = seen(channels(*p).map(|c| (c / alpha).min(1.0)));
        let own = x.hypot(y);
        let part = (own / COLOURED).min(1.0);
        let l = l + part * (light - USUAL) * (1.0 - (2.0 * l.clamp(0.0, 1.0) - 1.0).powi(2));
        let much = (own * 1.15).min(strength * 1.05) * (part * 1.2).min(1.0) / strength;
        let [r, g, b] = shown([l, a * much, b * much]).map(|c| (c * alpha * 255.0 + 0.5) as u32);
        *p = *p & 0xFF00_0000 | r << 16 | g << 8 | b;
    }
}

fn channels(p: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| (p >> shift & 255) as f32 / 255.0)
}

/// Lightness and two axes of colour as eyes see them (Oklab), where a hue can be exchanged without anything getting
/// darker or paler.
fn seen(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
    let l = (0.412_221_5 * r + 0.536_332_5 * g + 0.051_446 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_397 * b).cbrt();
    let s = (0.088_302_5 * r + 0.281_718_8 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_3 * l + 0.793_617_8 * m - 0.004_072 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904 * l + 0.782_771_8 * m - 0.808_675_8 * s,
    ]
}

fn shown([light, a, b]: [f32; 3]) -> [f32; 3] {
    let l = (light + 0.396_337_8 * a + 0.215_803_8 * b).powi(3);
    let m = (light - 0.105_561_3 * a - 0.063_854_2 * b).powi(3);
    let s = (light - 0.089_484_2 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_9 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
    .map(|c| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned(p: u32, colour: u32) -> u32 {
        let mut one = Sprite::new(1, vec![p]);
        recolour(&mut one, colour);
        one.px[0]
    }

    fn is_near(a: u32, b: u32) -> bool {
        [24, 16, 8, 0].iter().all(|shift| (a >> shift & 255).abs_diff(b >> shift & 255) <= 2)
    }

    #[test]
    fn only_what_has_a_colour_changes() {
        for grey in [0xFFFF_FFFF, 0xFF00_0000, 0xFF80_8080, 0x8040_4040] {
            assert!(is_near(turned(grey, 0xFF7A1F), grey), "{grey:x} became {:x}", turned(grey, 0xFF7A1F));
        }
        assert_eq!(turned(0, 0xFF7A1F), 0);
        let [r, g, b] = channels(turned(0xFF1C_7CD5, 0xFF7A1F));
        assert!(r > g && g > b && r > 0.8, "blue became {r} {g} {b}");
        let [r, g, b] = channels(turned(0x800E_3E6A, 0xFF7A1F));
        assert!(r > g && g > b && r <= 0.51, "half of it stays below its alpha: {r} {g} {b}");
    }

    #[test]
    fn colours_survive_the_way_there_and_back() {
        for colour in [0xFF7A1F, 0x3E8ED0, 0x20A05A, 0xE5478B, 0x000000, 0xFFFFFF] {
            let back = shown(seen(channels(colour))).map(|c| (c * 255.0 + 0.5) as u32);
            assert!(is_near(back[0] << 16 | back[1] << 8 | back[2], colour), "{colour:x}");
        }
    }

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
