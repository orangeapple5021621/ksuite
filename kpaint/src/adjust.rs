//! Adjustments: every pixel gets a new colour, without looking at the others.

use crate::blend::{from_hsv, light, split, to_hsv};
use crate::effect::{between, byte, ease, slide, tint, with_colours, Effect, Group::Adjust, Job, Knob, Start};
use crate::path::Point;

const fn adjust(name: &'static str, glyph: &'static str, knobs: &'static [Knob], run: fn(&Job) -> Vec<u32>) -> Effect {
    Effect { name, group: Adjust, glyph, knobs, around: 0, run }
}

pub const ALL: &[Effect] = &[
    adjust("Auto level", "\u{E9D9}", &[], auto),
    adjust("Black and white", "\u{E793}", &[], |job| job.each(|p| with_colours(p, [light(p); 3]))),
    adjust("Brightness and contrast", "\u{E706}", &[slide("Brightness", -100.0, 100.0, 0.0, ""), slide("Contrast", -100.0, 100.0, 0.0, "")], brightness),
    adjust(
        "Color balance",
        "\u{E790}",
        &[slide("Cyan to red", -100.0, 100.0, 0.0, ""), slide("Magenta to green", -100.0, 100.0, 0.0, ""), slide("Yellow to blue", -100.0, 100.0, 0.0, ""), Knob::Switch { name: "Keep the brightness", start: true }],
        balance,
    ),
    adjust("Curves", "\u{E9D2}", &[Knob::Curves], |job| job.tables(&tables(&job.values.curves))),
    adjust("Exposure", "\u{E7B3}", &[slide("Exposure", -4.0, 4.0, 0.0, " EV"), slide("Gamma", 0.2, 4.0, 1.0, "")], |job| {
        let (gain, gamma) = (job.n(0).exp2(), 1.0 / job.n(1));
        job.table(|x| curved((straight(x) * gain).min(1.0)).powf(gamma))
    }),
    adjust("Gradient map", "\u{E91B}", &[Knob::Colour { name: "Dark parts", start: Start::Front }, Knob::Colour { name: "Bright parts", start: Start::Back }, slide("Strength", 0.0, 100.0, 100.0, " %")], |job| {
        let (dark, bright, strength) = (job.colour(0), job.colour(1), job.n(2) / 100.0);
        job.each(|p| tint(p, tint(dark, bright, light(p) / 255.0), strength))
    }),
    adjust(
        "Highlights and shadows",
        "\u{E708}",
        &[slide("Shadows", -100.0, 100.0, 0.0, ""), slide("Highlights", -100.0, 100.0, 0.0, ""), slide("Clarity", -100.0, 100.0, 0.0, "")],
        shadows,
    ),
    adjust("Hue and saturation", "\u{E771}", &[slide("Hue", -180.0, 180.0, 0.0, "°"), slide("Saturation", 0.0, 200.0, 100.0, " %"), slide("Lightness", -100.0, 100.0, 0.0, "")], hue),
    adjust("Invert colors", "\u{E7A1}", &[], |job| job.each(|p| p ^ 0xFF_FFFF)),
    adjust("Invert transparency", "\u{F5EF}", &[], |job| job.every(|x, y| job.at(x, y) ^ 0xFF00_0000)),
    adjust("Levels", "\u{E9E9}", &[Knob::Levels], |job| {
        let [low, gamma, high, least, most] = [0, 1, 2, 3, 4].map(|at| job.n(at));
        job.table(|x| {
            let t = ((x * 255.0 - low) / (high - low).max(1.0)).clamp(0.0, 1.0);
            between(least, most, t.powf(1.0 / gamma.max(0.01))) / 255.0
        })
    }),
    adjust("Posterize", "\u{E80A}", &[slide("Colors of each channel", 2.0, 32.0, 6.0, "")], |job| {
        let steps = job.n(0).round() - 1.0;
        job.table(|x| (x * steps).round() / steps)
    }),
    adjust("Sepia", "\u{E722}", &[slide("Strength", 0.0, 100.0, 100.0, " %")], |job| {
        let strength = job.n(0) / 100.0;
        job.each(|p| {
            let y = light(p);
            tint(p, with_colours(p, [y * 0.76, y * 0.98, y * 1.16]), strength)
        })
    }),
    adjust("Temperature and tint", "\u{E9CA}", &[slide("Temperature", -100.0, 100.0, 0.0, ""), slide("Tint", -100.0, 100.0, 0.0, "")], |job| {
        let (warm, tint) = (job.n(0) / 100.0, job.n(1) / 100.0);
        let gains = [1.0 - warm * 0.45, 1.0 - tint * 0.35 + warm * 0.05, 1.0 + warm * 0.35];
        let whole = gains[0] * 0.114 + gains[1] * 0.587 + gains[2] * 0.299;
        job.tables(&gains.map(|gain| std::array::from_fn(|at| byte(at as f32 * gain / whole) as u8)))
    }),
    adjust("Threshold", "\u{F19D}", &[slide("Threshold", 1.0, 255.0, 128.0, "")], |job| job.each(|p| with_colours(p, [if light(p) >= job.n(0) - 0.5 { 255.0 } else { 0.0 }; 3]))),
    adjust("Vibrance", "\u{E945}", &[slide("Vibrance", -100.0, 100.0, 0.0, "")], |job| {
        let much = job.n(0) / 100.0;
        job.each(|p| {
            let c = colours(p);
            let y = light(p);
            let strong = (c.iter().fold(0f32, |a, b| a.max(*b)) - c.iter().fold(255f32, |a, b| a.min(*b))) / 255.0;
            // Strong colours stay nearly as they are.
            with_colours(p, c.map(|c| y + (c - y) * (1.0 + much * if much > 0.0 { 1.5 * (1.0 - strong) } else { 1.0 })))
        })
    }),
];

fn colours(p: u32) -> [f32; 3] {
    let [b, g, r, _] = split(p);
    [b as f32, g as f32, r as f32]
}

/// From a value on the screen to the amount of light, and back.
fn straight(x: f32) -> f32 {
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

fn curved(x: f32) -> f32 {
    if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}

/// How often each brightness and each colour comes, in the order blue, green, red, brightness.
pub fn counts(px: &[u32]) -> [[u32; 256]; 4] {
    let mut all = [[0; 256]; 4];
    let step = (px.len() / 1_000_000).max(1);
    for p in px.iter().step_by(step).filter(|p| **p >> 24 != 0) {
        let [b, g, r, _] = split(*p);
        [b, g, r, light(*p) as u32].iter().zip(&mut all).for_each(|(c, all)| all[*c as usize] += 1);
    }
    all
}

/// The darkest and the brightest that matter; the last few in a hundred may be cut off.
pub fn ends(counts: &[u32; 256]) -> (f32, f32) {
    let few = counts.iter().sum::<u32>() / 250;
    let end = |mut all: Box<dyn Iterator<Item = (usize, &u32)> + '_>| {
        let mut sum = 0;
        all.find(|(_, count)| {
            sum += **count;
            sum > few
        })
        .map(|(at, _)| at as f32)
    };
    let low = end(Box::new(counts.iter().enumerate())).unwrap_or(0.0);
    let high = end(Box::new(counts.iter().enumerate().rev())).unwrap_or(255.0);
    if high - low < 2.0 { (0.0, 255.0) } else { (low, high) }
}

fn auto(job: &Job) -> Vec<u32> {
    let counts = counts(job.px);
    let table = |at: usize| {
        let (low, high) = ends(&counts[at]);
        std::array::from_fn(|c| byte((c as f32 - low) / (high - low) * 255.0) as u8)
    };
    job.tables(&[table(0), table(1), table(2)])
}

fn brightness(job: &Job) -> Vec<u32> {
    let (more, contrast) = (job.n(0) / 100.0, job.n(1) / 100.0);
    let steep = if contrast < 0.0 { 1.0 + contrast } else { 1.0 / (1.0 - contrast * 0.98) };
    // A bend instead of a shift: white and black stay what they are for longer.
    let bend = (-more * 1.3).exp2();
    job.table(|x| (x.powf(bend) - 0.5) * steep + 0.5 + more * 0.12)
}

fn balance(job: &Job) -> Vec<u32> {
    let more = [job.n(2), job.n(1), job.n(0)].map(|x| x * 0.8);
    let keep = job.on(3);
    job.each(|p| {
        let old = light(p);
        // Most in the middle, less at both ends.
        let much = 1.0 - ((old / 255.0 - 0.5) * 1.6).powi(2);
        let c = colours(p);
        let new = [0, 1, 2].map(|at| c[at] + more[at] * much);
        let off = if keep { new[0] * 0.114 + new[1] * 0.587 + new[2] * 0.299 - old } else { 0.0 };
        with_colours(p, new.map(|c| c - off))
    })
}

fn shadows(job: &Job) -> Vec<u32> {
    let [dark, bright, clear] = [0, 1, 2].map(|at| job.n(at) / 100.0);
    job.each(|p| {
        let y = light(p) / 255.0;
        let lift = dark * 0.45 * (1.0 - ease(0.0, 0.6, y)) * (y + 0.12).min(1.0) * 1.6 + bright * 0.45 * ease(0.4, 1.0, y) * (1.1 - y).min(1.0) * 1.6;
        let new = (y + lift).clamp(0.0, 1.0);
        let new = new + clear * 0.35 * (new - 0.5) * (1.0 - (2.0 * new - 1.0).abs()) * 2.0;
        let gain = if y > 0.004 { new / y } else { 1.0 };
        with_colours(p, colours(p).map(|c| c * gain.min(4.0) + if y <= 0.004 { new * 255.0 } else { 0.0 }))
    })
}

fn hue(job: &Job) -> Vec<u32> {
    let (turn, much, more) = (job.n(0) / 60.0, job.n(1) / 100.0, job.n(2) / 100.0);
    job.each(|p| {
        let turned = if turn == 0.0 {
            p
        } else {
            let [h, s, v] = to_hsv(p);
            from_hsv([h + turn, s, v])
        };
        let y = light(turned);
        let c = colours(turned).map(|c| y + (c - y) * much);
        with_colours(p, c.map(|c| if more > 0.0 { between(c, 255.0, more) } else { c * (1.0 + more) }))
    })
}

/// A smooth line through points that never swings beyond them.
pub fn through(points: &[Point], x: f32) -> f32 {
    let last = points.len() - 1;
    if x <= points[0].0 || last == 0 {
        return points[0].1;
    }
    if x >= points[last].0 {
        return points[last].1;
    }
    let at = points.windows(2).position(|pair| x < pair[1].0).unwrap_or(last - 1);
    let step = |at: usize| (points[at + 1].1 - points[at].1) / (points[at + 1].0 - points[at].0).max(1e-5);
    let slope = |at: usize| match at {
        0 => step(0),
        at if at == last => step(last - 1),
        at if step(at - 1) * step(at) <= 0.0 => 0.0,
        at => {
            let (a, b) = (points[at].0 - points[at - 1].0, points[at + 1].0 - points[at].0);
            let (p, q) = (2.0 * b + a, b + 2.0 * a);
            (p + q) / (p / step(at - 1) + q / step(at))
        }
    };
    let (a, b) = (points[at], points[at + 1]);
    let wide = b.0 - a.0;
    let t = (x - a.0) / wide.max(1e-5);
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * a.1 + (t3 - 2.0 * t2 + t) * wide * slope(at) + (3.0 * t2 - 2.0 * t3) * b.1 + (t3 - t2) * wide * slope(at + 1)
}

/// The first line goes for everything, after those of the single colours.
fn tables(curves: &[Vec<Point>; 4]) -> [[u8; 256]; 3] {
    [3, 2, 1].map(|own| std::array::from_fn(|c| byte(through(&curves[0], through(&curves[own], c as f32 / 255.0).clamp(0.0, 1.0)) * 255.0) as u8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::try_out;

    #[test]
    fn a_curve_goes_through_its_points_and_no_further() {
        let points = [(0.0, 0.0), (0.2, 0.6), (0.5, 0.6), (1.0, 1.0)];
        assert!(points.iter().all(|(x, y)| (through(&points, *x) - y).abs() < 1e-4));
        assert!((0..=100).all(|x| (0.0..=1.0001).contains(&through(&points, x as f32 / 100.0))));
        assert!((20..=50).all(|x| (through(&points, x as f32 / 100.0) - 0.6).abs() < 1e-4));
        assert!((0..=100).all(|x| (through(&[(0.0, 0.0), (1.0, 1.0)], x as f32 / 100.0) - x as f32 / 100.0).abs() < 1e-4));
    }

    #[test]
    fn auto_level_uses_the_whole_range() {
        let px: Vec<u32> = (0..256 * 4).map(|i| 0xFF00_0000 | (80 + i % 256 / 4) * 0x01_0101).collect();
        let out = try_out("Auto level", &px, 256, |_| ());
        assert_eq!((out[0], out[255]), (0xFF00_0000, 0xFFFF_FFFF));
    }
}
