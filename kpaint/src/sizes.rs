//! Pictures in another size, and turned.

use crate::area;
use crate::blend::{dry, join, scale, split, wet};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Way {
    #[default]
    Best,
    Smooth,
    Sharp,
}

impl Way {
    pub const ALL: [(Self, &str); 3] = [(Self::Best, "Best quality"), (Self::Smooth, "Smooth"), (Self::Sharp, "Hard pixels")];

    fn reach(self) -> f32 {
        match self {
            Self::Best => 3.0,
            Self::Smooth => 1.0,
            Self::Sharp => 0.5,
        }
    }

    fn weight(self, x: f32) -> f32 {
        let x = x.abs();
        match self {
            Self::Sharp => (x <= 0.5) as u8 as f32,
            Self::Smooth => (1.0 - x).max(0.0),
            Self::Best if x < 1e-4 => 1.0,
            Self::Best if x >= 3.0 => 0.0,
            Self::Best => {
                let a = x * std::f32::consts::PI;
                3.0 * a.sin() * (a / 3.0).sin() / (a * a)
            }
        }
    }
}

/// The colour between four pixels, multiplied with its alpha.
pub fn between(at: impl Fn(i32, i32) -> u32, x: f32, y: f32) -> u32 {
    let (fx, fy) = (((x - x.floor()) * 255.0) as u32, ((y - y.floor()) * 255.0) as u32);
    let (x, y) = (x.floor() as i32, y.floor() as i32);
    let level = |y| scale(wet(at(x, y)), 255 - fx) + scale(wet(at(x + 1, y)), fx);
    scale(level(y), 255 - fy) + scale(level(y + 1), fy)
}

/// For every new place: the first old one it is made of, and how much of each.
fn weights(old: usize, new: usize, way: Way) -> Vec<(usize, Vec<f32>)> {
    let ratio = old as f32 / new as f32;
    if way == Way::Sharp {
        return (0..new).map(|i| (((i as f32 + 0.5) * ratio) as usize, vec![1.0])).map(|(at, one)| (at.min(old - 1), one)).collect();
    }
    let wide = ratio.max(1.0);
    let one = |i: usize| {
        let middle = (i as f32 + 0.5) * ratio - 0.5;
        let reach = way.reach() * wide;
        let (from, to) = ((middle - reach).ceil() as i32, (middle + reach).floor() as i32);
        let first = from.clamp(0, old as i32 - 1);
        let mut all = vec![0.0; (to.clamp(0, old as i32 - 1) - first + 1) as usize];
        // Beyond the edge the last pixel goes on.
        (from..=to).for_each(|at| all[(at.clamp(0, old as i32 - 1) - first) as usize] += way.weight((at as f32 - middle) / wide));
        let sum: f32 = all.iter().sum();
        all.iter_mut().for_each(|part| *part /= sum);
        (first as usize, all)
    };
    (0..new).map(one).collect()
}

pub fn resize(px: &[u32], (w, h): (usize, usize), (new_w, new_h): (usize, usize), way: Way) -> Vec<u32> {
    if (w, h) == (new_w, new_h) {
        return px.to_vec();
    }
    let (across, down) = (weights(w, new_w, way), weights(h, new_h, way));
    if way == Way::Sharp {
        let mut out = vec![0; new_w * new_h];
        area::rows(&mut out, new_w, |y, row| {
            let from = &px[down[y].0 * w..][..w];
            row.iter_mut().zip(&across).for_each(|(p, (at, _))| *p = from[*at]);
        });
        return out;
    }
    let add = |sum: &mut [f32; 4], p: [f32; 4], part: f32| sum.iter_mut().zip(p).for_each(|(sum, p)| *sum += p * part);
    let mut wide = vec![[0f32; 4]; new_w * h];
    area::rows(&mut wide, new_w, |y, row| {
        let from: Vec<[f32; 4]> = px[y * w..][..w].iter().map(|p| split(wet(*p)).map(|c| c as f32)).collect();
        for (sum, (first, parts)) in row.iter_mut().zip(&across) {
            from[*first..].iter().zip(parts).for_each(|(p, part)| add(sum, *p, *part));
        }
    });
    let mut out = vec![0; new_w * new_h];
    area::rows(&mut out, new_w, |y, row| {
        let (first, parts) = &down[y];
        let mut sums = vec![[0f32; 4]; new_w];
        for (at, part) in parts.iter().enumerate() {
            let from = &wide[(first + at) * new_w..][..new_w];
            sums.iter_mut().zip(from).for_each(|(sum, p)| add(sum, *p, *part));
        }
        for (p, sum) in row.iter_mut().zip(sums) {
            let a = (sum[3] + 0.5).clamp(0.0, 255.0) as u32;
            let c = |i: usize| (sum[i] + 0.5).clamp(0.0, a as f32) as u32;
            *p = dry(join([c(0), c(1), c(2), a]));
        }
    });
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flip {
    Across,
    Down,
    Right,
    Left,
    Half,
}

impl Flip {
    pub fn size(self, (w, h): (usize, usize)) -> (usize, usize) {
        if matches!(self, Self::Right | Self::Left) { (h, w) } else { (w, h) }
    }
}

pub fn flip(px: &[u32], (w, h): (usize, usize), way: Flip) -> Vec<u32> {
    let (new_w, new_h) = way.size((w, h));
    let mut out = vec![0; px.len()];
    area::rows(&mut out, new_w.max(1), |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            let (sx, sy) = match way {
                Flip::Across => (w - 1 - x, y),
                Flip::Down => (x, h - 1 - y),
                Flip::Half => (w - 1 - x, h - 1 - y),
                Flip::Right => (y, new_w - 1 - x),
                Flip::Left => (new_h - 1 - y, x),
            };
            *p = px[sy * w + sx];
        }
    });
    out
}

/// Turned by any angle; with `fit` just large enough that no empty corner is left.
pub fn straighten(px: &[u32], (w, h): (usize, usize), degrees: f32, fit: bool) -> Vec<u32> {
    let angle = degrees.to_radians();
    let (sin, cos) = angle.sin_cos();
    let (wide, tall) = (w as f32, h as f32);
    let grow = if fit { cos.abs() + sin.abs() * (wide / tall).max(tall / wide) } else { 1.0 };
    let at = |x: i32, y: i32| {
        let inside = x >= -1 && y >= -1 && x <= w as i32 && y <= h as i32;
        if inside && fit || (x >= 0 && y >= 0 && x < w as i32 && y < h as i32) { px[y.clamp(0, h as i32 - 1) as usize * w + x.clamp(0, w as i32 - 1) as usize] } else { 0 }
    };
    let mut out = vec![0; px.len()];
    area::rows(&mut out, w, |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            let (dx, dy) = ((x as f32 + 0.5 - wide / 2.0) / grow, (y as f32 + 0.5 - tall / 2.0) / grow);
            let (sx, sy) = (dx * cos + dy * sin + wide / 2.0 - 0.5, dy * cos - dx * sin + tall / 2.0 - 0.5);
            *p = dry(between(at, sx, sy));
        }
    });
    out
}

/// Half as large in both directions, multiplied with alpha: four pixels become one.
pub fn halve(px: &[u32], w: usize, y: usize, from: usize, out: &mut [u32]) {
    let h = px.len() / w;
    let (upper, lower) = (&px[y * 2 * w..][..w], &px[(y * 2 + 1).min(h - 1) * w..][..w]);
    for (at, p) in out.iter_mut().enumerate() {
        let (a, b) = ((from + at) * 2, ((from + at) * 2 + 1).min(w - 1));
        let four = [upper[a], upper[b], lower[a], lower[b]];
        let even: u32 = four.iter().map(|p| p & 0x00FF_00FF).sum::<u32>() + 0x0002_0002;
        let odd: u32 = four.iter().map(|p| p >> 8 & 0x00FF_00FF).sum::<u32>() + 0x0002_0002;
        *p = even >> 2 & 0x00FF_00FF | (odd >> 2 & 0x00FF_00FF) << 8;
    }
}

/// A small picture of a large one, for lists. The result is multiplied with its alpha.
pub fn thumb(at: impl Fn(i32, i32) -> u32, (w, h): (usize, usize), most: usize) -> (usize, usize, Vec<u32>) {
    let ratio = (w.max(h) as f32 / most as f32).max(0.01);
    let (tw, th) = (((w as f32 / ratio) as usize).max(1), ((h as f32 / ratio) as usize).max(1));
    const FINE: usize = 3;
    let mut out = vec![0; tw * th];
    for (i, p) in out.iter_mut().enumerate() {
        let (x, y) = (i % tw, i / tw);
        let mut sum = [0u32; 4];
        for step in 0..FINE * FINE {
            let (dx, dy) = (((step % FINE) as f32 + 0.5) / FINE as f32, ((step / FINE) as f32 + 0.5) / FINE as f32);
            let c = split(wet(at(((x as f32 + dx) * ratio) as i32, ((y as f32 + dy) * ratio) as i32)));
            sum.iter_mut().zip(c).for_each(|(sum, c)| *sum += c);
        }
        *p = join(sum.map(|sum| sum / (FINE * FINE) as u32));
    }
    (tw, th, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_keep_colours_and_edges() {
        let (w, h) = (64, 48);
        let even = vec![0xFF33_66AA; w * h];
        for (way, name) in Way::ALL {
            for size in [(32, 24), (100, 200), (1, 1), (63, 47)] {
                assert!(resize(&even, (w, h), size, way).iter().all(|p| *p == 0xFF33_66AA), "{name} {size:?}");
            }
        }
        let halves: Vec<u32> = (0..w * h).map(|i| if i % w < w / 2 { 0xFF00_0000 } else { 0xFFFF_FFFF }).collect();
        let large = resize(&halves, (w, h), (128, 96), Way::Best);
        assert_eq!((large[10 * 128 + 50], large[10 * 128 + 80]), (0xFF00_0000, 0xFFFF_FFFF));
        let sharp = resize(&halves, (w, h), (128, 96), Way::Sharp);
        assert_eq!((sharp[63], sharp[64]), (0xFF00_0000, 0xFFFF_FFFF));
        // Transparent white must not make the edge brighter.
        let glass: Vec<u32> = (0..w * h).map(|i| if i % w < w / 2 { 0xFFFF_0000 } else { 0x00FF_FFFF }).collect();
        assert!(resize(&glass, (w, h), (16, 12), Way::Smooth).iter().all(|p| p >> 24 == 0 || p & 0xFFFF == 0));
    }

    #[test]
    fn turning_four_times_is_nothing() {
        let (w, h) = (5, 3);
        let px: Vec<u32> = (0..15).collect();
        let mut turned = (px.clone(), (w, h));
        for _ in 0..4 {
            turned = (flip(&turned.0, turned.1, Flip::Right), Flip::Right.size(turned.1));
        }
        assert_eq!(turned.0, px);
        assert_eq!(flip(&px, (w, h), Flip::Right)[..3], [10, 5, 0]);
        assert_eq!(flip(&flip(&px, (w, h), Flip::Right), (h, w), Flip::Left), px);
        assert_eq!(flip(&px, (w, h), Flip::Half), px.iter().rev().copied().collect::<Vec<_>>());
        assert_eq!(flip(&px, (w, h), Flip::Across)[..5], [4, 3, 2, 1, 0]);
    }

    #[test]
    fn straightening_leaves_no_empty_corner() {
        let px = vec![0xFF11_2233; 90 * 60];
        assert!(straighten(&px, (90, 60), 12.0, true).iter().all(|p| *p == 0xFF11_2233));
        assert!(straighten(&px, (90, 60), 12.0, false)[0] >> 24 < 20);
        assert_eq!(straighten(&px, (90, 60), 0.0, true), px);
    }
}
