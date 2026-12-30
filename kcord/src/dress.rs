//! Gives Discord's own app the colours of a look. Discord paints from one scale of greys and one of its blue, so
//! only these two change.

use crate::scene::THEMES;
use kit::theme::{Colours, WHITE};
use kit::{rgb, Color};

/// Leaves everything as Discord paints it.
pub const DISCORDS: usize = 0;
/// The suite's colours, light or dark like Discord itself.
pub const SUITES: usize = 1;

/// Which greys each of Discord's dark themes has for what lies on top, for the conversation, and for the sidebars. All after that are the same.
const DARK: [(&str, [u32; 3]); 3] = [("dark", [60, 64, 69]), ("darker", [73, 80, 86]), ("midnight", [88, 93, 100])];
const BRAND: [u32; 26] = [100, 130, 160, 200, 230, 260, 300, 330, 345, 360, 400, 430, 460, 500, 530, 560, 600, 630, 660, 700, 730, 760, 800, 830, 860, 900];
const BLACK: Color = rgb(0);
const INK: Color = rgb(0xF5F5F7);
/// The suite's own colours in the dark. The highlight is the one from its settings.
const SUITE: Colours = Colours { sheet: BLACK, side: rgb(0x121214), raised: rgb(0x2A2A2D), muted: rgb(0x98989F), faint: rgb(0x5E5E64), accent: BLACK };

/// Those that only suit a dark Discord come after the first two.
pub fn names() -> impl Iterator<Item = &'static str> {
    ["Discord's own", "K Suite"].into_iter().chain(own().map(|theme| theme.name))
}

fn own() -> impl Iterator<Item = &'static crate::scene::Theme> {
    THEMES.iter().filter(|theme| theme.colours().is_some())
}

/// What the page is told, in one line.
pub fn style(look: usize) -> String {
    let (own, accent) = match (look, own().nth(look.wrapping_sub(SUITES + 1)).and_then(|theme| theme.colours())) {
        (SUITES, _) => (&SUITE, kit::settings::accent()),
        (_, Some(own)) => (own, own.accent),
        (DISCORDS.., None) => return String::new(),
    };
    let quiet: String = (12..=47).map(|i| set("neutral", i, INK.towards(own.muted, part(10, i, 29)))).collect();
    let mut text = String::new();
    for (name, [top, middle, end]) in DARK {
        let ground = |i: u32| if i < middle { own.raised.towards(own.sheet, part(top, i, middle)) } else { own.sheet.towards(own.side, part(middle, i, end)) };
        text += &format!(".theme-{name}{{{quiet}{}}}", (60..=100).map(|i| set("neutral", i, ground(i))).collect::<String>());
    }
    // Discord also has light places on a dark page. They need dark writing again.
    let mut light: String = (12..=47).map(|i| set("neutral", i, rgb(0xD4D5D8).towards(rgb(0x595A60), part(12, i, 47)))).collect();
    if look == SUITES {
        light.extend((1..=7).map(|i| set("neutral", i, WHITE.towards(rgb(0xF5F5F7), part(1, i, 4)))));
    }
    text += &format!(".theme-light{{{light}}}");
    let strong = under_white(accent);
    let shade = |i: u32, middle: u32| if i < middle { strong.towards(WHITE, 0.92 * part(0, middle - i, middle)) } else { strong.towards(BLACK, 0.85 * part(middle, i, middle * 2)) };
    let blue: String = (1..=100).map(|i| set("blurple", i, shade(i, 50))).chain(BRAND.map(|i| set("brand", i, shade(i, 500)))).collect();
    let place = if look == SUITES { ".theme-dark,.theme-darker,.theme-midnight,.theme-light" } else { ".theme-dark,.theme-darker,.theme-midnight" };
    text + &format!("{place}{{{blue}}}")
}

/// How far `at` is from `from` to `to`, from 0 to 1.
fn part(from: u32, at: u32, to: u32) -> f32 {
    (at.saturating_sub(from) as f32 / to.saturating_sub(from).max(1) as f32).min(1.0)
}

/// Discord writes in white on it.
fn under_white(accent: Color) -> Color {
    (0..=10).map(|i| accent.towards(BLACK, i as f32 * 0.05)).find(|color| contrast(*color, WHITE) >= 3.0).unwrap_or(accent)
}

/// How well two colours can be told apart, from 1 to 21.
pub fn contrast(a: Color, b: Color) -> f32 {
    let light = |color: Color| {
        let part = |x: u32| {
            let x = (x & 255) as f32 / 255.0;
            if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(color.rgb >> 16) + 0.7152 * part(color.rgb >> 8) + 0.0722 * part(color.rgb)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Discord also makes see-through colours of the three numbers, and people can turn the strength of its colours down.
fn set(scale: &str, i: u32, color: Color) -> String {
    let [_, r, g, b] = color.rgb.to_be_bytes().map(|part| part as f32 / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (light, wide) = ((most + least) / 2.0, most - least);
    let strength = if wide == 0.0 { 0.0 } else { wide / (1.0 - (2.0 * light - 1.0).abs()) };
    let turn = match most {
        _ if wide == 0.0 => 0.0,
        _ if most == r => ((g - b) / wide).rem_euclid(6.0),
        _ if most == g => (b - r) / wide + 2.0,
        _ => (r - g) / wide + 4.0,
    } * 60.0;
    format!("--{scale}-{i}-hsl:{turn:.1} calc(var(--saturation-factor,1)*{:.1}%) {:.1}%;--{scale}-{i}:hsl(var(--{scale}-{i}-hsl)/1);", strength * 100.0, light * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_can_be_read_in_every_look() {
        for own in own().filter_map(|theme| theme.colours()).chain([&SUITE]) {
            for ground in [own.raised, own.sheet, own.side] {
                assert!(contrast(INK, ground) > 7.0 && contrast(own.muted, ground) > 4.5, "{:06X} on {:06X}", own.muted.rgb, ground.rgb);
            }
        }
        for accent in own().filter_map(|theme| theme.colours()).map(|own| own.accent).chain([rgb(0xFF7A1A), rgb(0xFFE600)]) {
            assert!(contrast(under_white(accent), WHITE) >= 3.0, "{:06X}", accent.rgb);
        }
    }

    #[test]
    fn a_look_only_says_what_the_page_may_hear() {
        assert_eq!(names().count(), 7);
        assert!(style(DISCORDS).is_empty() && style(99).is_empty());
        for look in SUITES..names().count() {
            let text = style(look);
            assert!(text.chars().all(|c| c.is_ascii_alphanumeric() || " -:;{}(),.%*/".contains(c)));
            assert_eq!(text.contains(".theme-midnight,.theme-light{--blurple-1-"), look == SUITES);
            assert!(text.contains("--blurple-50:") && text.contains("--brand-500-hsl:") && text.contains("--neutral-64:"));
        }
    }

    #[test]
    fn colours_stay_the_same() {
        assert_eq!(set("x", 1, rgb(0xFF0000)), "--x-1-hsl:0.0 calc(var(--saturation-factor,1)*100.0%) 50.0%;--x-1:hsl(var(--x-1-hsl)/1);");
        assert!(set("x", 1, rgb(0x162D4D)).contains("--x-1-hsl:214.9 calc(var(--saturation-factor,1)*55.6%) 19.4%"));
    }
}
