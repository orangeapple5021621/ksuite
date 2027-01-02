//! Colours the way one picks them: their place on the rainbow, their strength and their light, each from 0 to 1. And how a picture gets another.

use crate::canvas::Sprite;

pub fn hsv(hue: f32, full: f32, light: f32) -> u32 {
    let part = |n: f32| {
        let k = (n + hue * 6.0) % 6.0;
        ((light - light * full * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0 + 0.5) as u32
    };
    part(5.0) << 16 | part(3.0) << 8 | part(1.0)
}

pub fn to_hsv(color: u32) -> (f32, f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|shift| (color >> shift & 255) as f32 / 255.0);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let span = high - low;
    let hue = match () {
        _ if span == 0.0 => 0.0,
        _ if high == r => ((g - b) / span).rem_euclid(6.0),
        _ if high == g => (b - r) / span + 2.0,
        _ => (r - g) / span + 4.0,
    };
    (hue / 6.0, if high == 0.0 { 0.0 } else { span / high }, high)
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

pub(crate) fn channels(p: u32) -> [f32; 3] {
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
    fn colours_survive_the_picker() {
        for color in [0xFF7A1A, 0x000000, 0xFFFFFF, 0x123456, 0x00FF00, 0x8080FF, 0xFF00FF, 0x7F7F7F] {
            let (hue, full, light) = to_hsv(color);
            assert_eq!(hsv(hue, full, light), color, "{color:06X}");
        }
    }
}
