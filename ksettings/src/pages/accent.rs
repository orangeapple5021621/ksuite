//! The highlight colour of Windows and of programs that follow it.

use kit::registry::{number, set_bytes, set_number, set_text, USER};
use windows::core::w;

const FRAMES: &str = r"Software\Microsoft\Windows\DWM";
const PALETTE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
/// How much of white or black goes into the seven shades, from the lightest to the darkest.
const SHADES: [f32; 7] = [0.65, 0.42, 0.2, 0.0, -0.2, -0.4, -0.6];
/// What Windows uses for the few places that must differ from the colour.
const OTHER: [u8; 4] = [0xF7, 0x63, 0x0C, 0];

pub fn now() -> u32 {
    turned(number(USER, FRAMES, "AccentColor").unwrap_or(0xFFD7_7800)) & 0xFF_FFFF
}

pub fn set(colour: u32) {
    let shades = SHADES.map(|by| shade(colour, by));
    set_bytes(PALETTE, "AccentPalette", &palette(&shades));
    set_number(PALETTE, "AccentColorMenu", 0xFF00_0000 | turned(colour));
    set_number(PALETTE, "StartColorMenu", 0xFF00_0000 | turned(shades[4]));
    set_number(FRAMES, "AccentColor", 0xFF00_0000 | turned(colour));
    ["ColorizationColor", "ColorizationAfterglow"].iter().for_each(|name| set_number(FRAMES, name, 0xC400_0000 | colour));
    // Otherwise Windows takes the next one from the wallpaper again.
    set_text(r"Control Panel\Desktop", "AutoColorization", "0");
    crate::announce(w!("ImmersiveColorSet"));
}

/// Red and blue change places.
fn turned(colour: u32) -> u32 {
    colour & 0xFF00_FF00 | (colour & 0xFF) << 16 | colour >> 16 & 0xFF
}

fn shade(colour: u32, by: f32) -> u32 {
    let to = if by > 0.0 { 255.0 } else { 0.0 };
    [16, 8, 0].iter().fold(0, |all, at| {
        let part = (colour >> at & 0xFF) as f32;
        all << 8 | (part + (to - part) * by.abs()).round() as u32
    })
}

fn palette(shades: &[u32; 7]) -> Vec<u8> {
    let bytes = shades.iter().flat_map(|shade| {
        let [_, red, green, blue] = shade.to_be_bytes();
        [red, green, blue, 0]
    });
    bytes.chain(OTHER).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_gets_lighter_and_darker() {
        assert_eq!((turned(0xFF12_3456), shade(0x0078D7, 0.0), shade(0x000000, 0.5), shade(0xFFFFFF, -0.5)), (0xFF56_3412, 0x0078D7, 0x808080, 0x808080));
        let palette = palette(&SHADES.map(|by| shade(0x0078D7, by)));
        assert_eq!((palette.len(), &palette[12..16]), (32, &[0, 0x78, 0xD7, 0][..]));
        assert!(palette[0] > palette[4] && palette[17] > palette[21]);
    }

    #[test]
    #[ignore = "changes the colour of this PC"]
    fn windows_takes_the_colour() {
        use windows::UI::ViewManagement::{UIColorType, UISettings};
        let was = now();
        set(0x2BA84A);
        std::thread::sleep(std::time::Duration::from_secs(2));
        let seen = UISettings::new().unwrap().GetColorValue(UIColorType::Accent).unwrap();
        set(was);
        assert_eq!((seen.R, seen.G, seen.B, now()), (0x2B, 0xA8, 0x4A, was));
    }
}
