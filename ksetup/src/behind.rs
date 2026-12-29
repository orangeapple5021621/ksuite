//! What lies behind the window, so that its text can be read there. Nothing of it is kept but two averages.

use kit::{rgb, Canvas, Color, Win};
use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};

const BLACK: Color = rgb(0x000000);
const WHITE: Color = rgb(0xFFFFFF);
/// Every so many pixels one is looked at.
const STEP: usize = 3;

#[derive(Clone, Copy)]
pub struct Look {
    pub ink: Color,
    /// For what is less important.
    pub soft: Color,
    /// The soft edge around text.
    pub halo: Color,
}

impl Look {
    /// For a background of about this colour. `uneven` is 0 for a plain one, and 1 where only a solid edge helps.
    /// The look from `before` stays where the other one would hardly be better.
    pub fn over(behind: Color, uneven: f32, before: Option<Look>) -> Self {
        let is_dark = light(behind) < before.map_or(0.3, |look| if light(look.ink) > 0.5 { 0.34 } else { 0.26 });
        let (ink, away) = if is_dark { (WHITE, BLACK) } else { (rgb(0x1D1D1F), WHITE) };
        Self { ink, soft: ink.towards(behind, 0.24), halo: behind.towards(away, 0.4).fade(0.3 + uneven * 0.7) }
    }

    pub fn towards(self, other: Self, part: f32) -> Self {
        Self { ink: self.ink.towards(other.ink, part), soft: self.soft.towards(other.soft, part), halo: self.halo.towards(other.halo, part) }
    }
}

/// How bright a colour is to the eye, from 0 to 1.
fn light(color: Color) -> f32 {
    let part = |shift: u32| ((color.rgb >> shift & 255) as f32 / 255.0).powf(2.2);
    part(16) * 0.2126 + part(8) * 0.7152 + part(0) * 0.0722
}

/// The places of a window through which one can look: those that its picture leaves empty.
pub struct Window {
    at: (i32, i32),
    size: (i32, i32),
    empty: Vec<usize>,
}

impl Window {
    pub fn new(win: Win, own: &Canvas) -> Self {
        let ((w, h), at) = (own.real_size(), win.screen(0.0, 0.0));
        // Only the lower half has text.
        let rows = (h as usize / 2..h as usize).step_by(STEP);
        let places = rows.flat_map(|y| (0..w as usize).step_by(STEP).map(move |x| y * w as usize + x));
        Self { at: (at.x, at.y), size: (w, h), empty: places.filter(|i| own.pixels()[*i] >> 24 == 0).collect() }
    }

    /// `None` if there is too little to see. It takes some milliseconds until Windows hands the screen over.
    pub fn look(&self, before: Look) -> Option<Look> {
        let (w, h) = self.size;
        let seen = Canvas::exact(w, h);
        unsafe {
            let screen = GetDC(None);
            let copied = BitBlt(seen.dc, 0, 0, w, h, Some(screen), self.at.0, self.at.1, SRCCOPY);
            ReleaseDC(None, screen);
            copied.ok()?;
        }
        judge(self.empty.iter().map(|i| seen.pixels()[*i]), Some(before))
    }
}

/// Finds the look for pixels that are given line after line.
fn judge(pixels: impl Iterator<Item = u32>, before: Option<Look>) -> Option<Look> {
    const FEW: f32 = 200.0;
    let (mut sum, mut squares, mut count) = ([0.0f32; 3], 0.0, 0.0);
    let (mut last, mut jumps) = (None, 0.0);
    for p in pixels {
        let parts = [16, 8, 0].map(|shift| (p >> shift & 255) as f32);
        let grey = parts.iter().sum::<f32>() / 3.0;
        (0..3).for_each(|i| sum[i] += parts[i]);
        (squares, count) = (squares + grey * grey, count + 1.0);
        jumps += last.replace(grey).map_or(0.0, |last: f32| (last - grey).abs());
    }
    if count < FEW {
        return None;
    }
    let mean = sum.map(|part| part / count);
    let grey = mean.iter().sum::<f32>() / 3.0;
    // Letters and other fine things behind text disturb far more than one colour that turns into another.
    let (fine, coarse) = (jumps / count / 255.0, (squares / count - grey * grey).max(0.0).sqrt() / 127.5);
    let uneven = (fine * 14.0 + (coarse - 0.3) * 2.0).clamp(0.0, 1.0);
    Some(Look::over(rgb(mean.iter().fold(0, |rgb, part| rgb << 8 | *part as u32)), uneven, before))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_stands_out_from_every_background() {
        let contrast = |a: Color, b: Color| {
            let (a, b) = (light(a) + 0.05, light(b) + 0.05);
            a.max(b) / a.min(b)
        };
        for grey in 0..=255 {
            let behind = rgb(grey << 16 | grey << 8 | grey);
            let look = judge(std::iter::repeat_n(behind.rgb, 400), None).unwrap();
            assert!(contrast(look.ink, behind.towards(rgb(look.halo.rgb), look.halo.a as f32 / 255.0)) > 3.4, "{grey}");
        }
        // A white list with black letters in every tenth place, two halves, and a sky in the evening.
        let edge = |pixel: &dyn Fn(u32) -> u32| judge((0..2000).map(pixel), None).unwrap().halo.a;
        assert!(edge(&|i| if i % 10 == 0 { 0 } else { 0xFFFFFF }) == 255);
        assert!(edge(&|i| if i < 1000 { 0 } else { 0xFFFFFF }) == 255);
        assert!(edge(&|i| (i / 20 + 60) * 0x010101) < 120);
        assert!(judge(std::iter::repeat_n(0, 20), None).is_none());
    }

    #[test]
    #[ignore = "only looks: what is on the screens right now"]
    fn look_at_the_screens() {
        struct Nothing;
        impl kit::View for Nothing {
            fn event(&mut self, _: Win, _: kit::Event) {}
            fn frame(&mut self, _: Win, _: &mut Canvas, _: f32) -> bool {
                false
            }
        }
        kit::window::init();
        let win = Win::overlay("kit test", Default::default(), Box::new(Nothing)).unwrap();
        for (x, y) in [(40, 60), (1080, 480), (2100, 900), (3300, 400)] {
            win.place(x, y, 400, 480);
            let mut own = Canvas::exact(400, 480);
            own.clear(rgb(0).fade(0.0));
            let start = std::time::Instant::now();
            let look = Window::new(win, &own).look(Look::over(WHITE, 0.0, None)).unwrap();
            println!("{x}, {y}: ink {:06X}, edge {:06X} {}, {:?}", look.ink.rgb, look.halo.rgb, look.halo.a, start.elapsed());
        }
        win.close();
    }

    #[test]
    fn the_look_does_not_flicker_between_light_and_dark() {
        let over = |grey: u32, before| Look::over(rgb(grey * 0x010101), 0.0, before);
        let (light, dark) = (over(255, None), over(0, None));
        let differs = (0..=255).filter(|grey| over(*grey, Some(light)).ink != over(*grey, Some(dark)).ink).count();
        assert!((5..40).contains(&differs), "{differs}");
    }
}
