//! Square pictures in other sizes.

use crate::canvas::Sprite;

/// Resizes to `size` without cropping anything.
pub fn fill_square(s: &Sprite, size: usize) -> Sprite {
    resample(s, s.size as f32 / 2.0, s.size as f32 / 2.0, s.size as f32, size)
}

/// Crops empty borders and resizes to `size`, so every icon looks equally large.
pub fn normalise(s: &Sprite, size: usize) -> Sprite {
    let Some((x0, y0, x1, y1)) = bounds(s, (0, 0, s.size, s.size)) else {
        return Sprite::new(size, vec![0; size * size]);
    };
    let extent = (x1 - x0).max(y1 - y0) as f32;
    let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
    resample(s, cx, cy, extent, size)
}

/// What can be seen inside `area`, both as left, top, right and bottom.
pub fn bounds(s: &Sprite, area: (usize, usize, usize, usize)) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (s.size, s.size, 0, 0);
    for y in area.1..area.3 {
        for x in area.0..area.2 {
            if s.px[y * s.size + x] >> 24 > 24 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    (x1 > x0).then_some((x0, y0, x1, y1))
}

/// Scales the square of side `extent` around `cx`, `cy` to `size` pixels.
pub fn resample(s: &Sprite, cx: f32, cy: f32, extent: f32, size: usize) -> Sprite {
    let ratio = extent / size as f32;
    let samples = (ratio.ceil() as usize * 2).clamp(2, 8);
    let mut px = Vec::with_capacity(size * size);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0f32; 4];
            for i in 0..samples * samples {
                let (sx, sy) = ((i % samples) as f32 + 0.5, (i / samples) as f32 + 0.5);
                let u = cx + ((x as f32 + sx / samples as f32) - size as f32 / 2.0) * ratio - 0.5;
                let v = cy + ((y as f32 + sy / samples as f32) - size as f32 / 2.0) * ratio - 0.5;
                add_sample(s, u, v, &mut sum);
            }
            let n = (samples * samples) as f32;
            px.push(sum.iter().rev().fold(0, |p, c| p << 8 | (c / n + 0.5) as u32));
        }
    }
    Sprite::new(size, px)
}

fn add_sample(s: &Sprite, u: f32, v: f32, sum: &mut [f32; 4]) {
    let (ui, vi) = (u.floor(), v.floor());
    let (fu, fv) = (u - ui, v - vi);
    for (dx, dy, weight) in
        [(0, 0, (1.0 - fu) * (1.0 - fv)), (1, 0, fu * (1.0 - fv)), (0, 1, (1.0 - fu) * fv), (1, 1, fu * fv)]
    {
        let (x, y) = (ui as i32 + dx, vi as i32 + dy);
        if x < 0 || y < 0 || x >= s.size as i32 || y >= s.size as i32 {
            continue;
        }
        let p = s.px[y as usize * s.size + x as usize];
        for (channel, total) in sum.iter_mut().enumerate() {
            *total += (p >> (channel * 8) & 255) as f32 * weight;
        }
    }
}
