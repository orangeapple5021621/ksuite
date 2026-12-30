//! Colours the way one picks them: their place on the rainbow, their strength and their light, each from 0 to 1.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_picker() {
        for color in [0xFF7A1A, 0x000000, 0xFFFFFF, 0x123456, 0x00FF00, 0x8080FF, 0xFF00FF, 0x7F7F7F] {
            let (hue, full, light) = to_hsv(color);
            assert_eq!(hsv(hue, full, light), color, "{color:06X}");
        }
    }
}
