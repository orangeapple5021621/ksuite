//! The tangerine, drawn from a few round shapes so that it is sharp at any size.

type Colour = [f32; 3];

const LIGHT: Colour = [1.0, 0.690, 0.247];
const ORANGE: Colour = [1.0, 0.478, 0.102];
const DEEP: Colour = [0.910, 0.337, 0.020];
const LEAF: Colour = [0.290, 0.690, 0.310];
const LEAF_DARK: Colour = [0.129, 0.490, 0.231];

/// Below this many pixels only the outline and its two colours are left.
const SMALL: usize = 28;

fn mix(a: Colour, b: Colour, t: f32) -> Colour {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn soft(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn away(x: f32, y: f32, cx: f32, cy: f32) -> f32 {
    (x - cx).hypot(y - cy)
}

/// How far outside the fruit a point is. Like a real one it is a little wider than tall.
fn body(x: f32, y: f32) -> f32 {
    let (dx, dy) = ((x - 0.5) / 0.445, (y - 0.565) / 0.405);
    (dx.hypot(dy) - 1.0) * 0.42
}

/// The leaf, where two circles overlap: how far outside it, how far along it and on which side of its rib.
fn leaf(x: f32, y: f32) -> (f32, f32, f32) {
    let (sin, cos) = (-0.44f32).sin_cos();
    let (dx, dy) = (x - 0.655, y - 0.135);
    let (along, across) = (dx * cos + dy * sin, dy * cos - dx * sin);
    let (half, wide) = (0.185f32, 0.098f32);
    let round = (half * half + wide * wide) / (2.0 * wide);
    let off = round - wide;
    ((away(along, across, 0.0, off)).max(away(along, across, 0.0, -off)) - round, along / half, across / wide)
}

/// The short stem the leaf grows from.
fn stem(x: f32, y: f32) -> f32 {
    let (ax, ay, bx, by) = (0.497, 0.225, 0.512, 0.150);
    let t = (((x - ax) * (bx - ax) + (y - ay) * (by - ay)) / ((bx - ax).powi(2) + (by - ay).powi(2))).clamp(0.0, 1.0);
    away(x, y, ax + (bx - ax) * t, ay + (by - ay) * t) - 0.021
}

/// One picture of `size` by `size` pixels: red, green, blue and opacity, with the colours not yet multiplied by it.
pub fn draw(size: usize) -> Vec<u8> {
    let pixel = 1.0 / size as f32;
    let covers = |outside: f32| (0.5 - outside / pixel).clamp(0.0, 1.0);
    let mut picture = Vec::with_capacity(size * size * 4);
    for row in 0..size {
        for column in 0..size {
            let (x, y) = ((column as f32 + 0.5) * pixel, (row as f32 + 0.5) * pixel);
            let (mut colour, mut seen) = ([0.0; 3], 0.0);
            let mut lay = |over: Colour, cover: f32| {
                let all = cover + seen * (1.0 - cover);
                if all > 0.0 {
                    colour = mix(colour, over, cover / all);
                    seen = all;
                }
            };
            let skin = mix(mix(LIGHT, ORANGE, soft(0.05, 0.42, away(x, y, 0.36, 0.38))), DEEP, soft(0.44, 0.80, away(x, y, 0.36, 0.36)) * 0.85);
            lay(skin, covers(body(x, y)));
            if size >= SMALL {
                // The dent at the top, and the light on the skin.
                let dent = 1.0 - soft(0.02, 0.13, ((x - 0.5) / 1.5).hypot(y - 0.222));
                lay(DEEP, dent * 0.55 * covers(body(x, y)));
                let (sx, sy) = (x - 0.285, y - 0.425);
                let shine = 1.0 - soft(0.35, 1.0, ((sx * 0.80 + sy * 0.60) / 0.060).hypot((sy * 0.80 - sx * 0.60) / 0.125));
                lay([1.0, 0.95, 0.86], shine * 0.55);
            }
            lay(LEAF_DARK, covers(stem(x, y)));
            let (outside, along, side) = leaf(x, y);
            let mut green = mix(LEAF_DARK, LEAF, soft(-1.1, 0.7, along));
            if size >= SMALL {
                green = mix(green, LEAF_DARK, soft(-0.05, 0.25, side) * 0.55);
            }
            lay(green, covers(outside));
            picture.extend(colour.map(|part| (part * 255.0).round() as u8));
            picture.push((seen * 255.0).round() as u8);
        }
    }
    picture
}

/// The same fruit for web pages.
pub const SVG: &str = include_str!("fruit.svg");

#[cfg(test)]
mod tests {
    #[test]
    fn it_fills_its_square_without_touching_the_edge() {
        for size in [16, 32, 256] {
            let picture = super::draw(size);
            let seen = |x: usize, y: usize| picture[(y * size + x) * 4 + 3];
            assert_eq!(picture.len(), size * size * 4);
            assert_eq!((seen(size / 2, size / 2), seen(0, 0), seen(size - 1, size - 1)), (255, 0, 0));
            assert!((0..size).all(|i| seen(i, size - 1) < 140 && seen(0, i) < 90 && seen(size - 1, i) < 90), "{size} is cut off");
        }
    }
}
