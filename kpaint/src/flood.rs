//! Finds the pixels whose colour is close to one: for the magic wand, the bucket and replacing colours.

use crate::area::{self, Area};
use crate::blend::{split, wet};
use crate::mask::Mask;

/// How different two colours are, up to 1. What is transparent has no colour.
pub fn apart(a: u32, b: u32) -> f32 {
    let (a, b) = (split(wet(a)), split(wet(b)));
    let sum: u32 = a.iter().zip(b).map(|(a, b)| a.abs_diff(b).pow(2)).sum();
    (sum as f32 / 4.0).sqrt() / 255.0
}

/// Everything close to `colour`. The edge is soft where a colour is just beyond `reach`.
fn close(px: &[u32], colour: u32, reach: f32, soft: bool) -> Vec<u8> {
    const EDGE: f32 = 0.06;
    let mut out = vec![0; px.len()];
    area::rows(&mut out, 4096.min(px.len().max(1)), |at, row| {
        let mut last = (colour.wrapping_add(1), 0);
        for (a, p) in row.iter_mut().zip(&px[at * 4096..]) {
            if last.0 != *p {
                let way = apart(*p, colour);
                let much = if way <= reach { 1.0 } else if soft { 1.0 - (way - reach) / EDGE } else { 0.0 };
                last = (*p, (much * 255.0).max(0.0) as u8);
            }
            *a = last.1;
        }
    });
    out
}

/// What belongs to the colour at `x`, `y` in a picture of `whole`. `joined` only takes what is connected to it,
/// without leaving `inside`.
pub fn find(px: &[u32], whole: Area, inside: Option<&Mask>, (x, y): (i32, i32), reach: f32, joined: bool, soft: bool) -> Mask {
    if !whole.has(x, y) {
        return Mask::default();
    }
    let (w, h) = (whole.w(), whole.h());
    let start = (y - whole.y0) as usize * w + (x - whole.x0) as usize;
    let mut near = close(px, px[start], reach, soft);
    if let Some(inside) = inside {
        area::rows(&mut near, w, |row, line| {
            line.iter_mut().zip(whole.x0..).for_each(|(near, x)| *near = (*near).min(inside.at(x, whole.y0 + row as i32)));
        });
    }
    if !joined {
        return Mask { area: whole, a: near }.trimmed();
    }
    let mut out = vec![0u8; near.len()];
    let mut seeds = vec![start];
    while let Some(seed) = seeds.pop() {
        if out[seed] != 0 {
            continue;
        }
        let row = seed / w * w;
        let from = (row..seed).rev().take_while(|at| near[*at] == 255 && out[*at] == 0).last().unwrap_or(seed);
        let to = (seed..row + w).take_while(|at| near[*at] == 255 && out[*at] == 0).last().unwrap_or(seed);
        out[from..=to].fill(255);
        for beside in [row.checked_sub(w), Some(row + w).filter(|row| *row < w * h)].into_iter().flatten() {
            let mut was = false;
            for at in beside + from - row..=beside + to - row {
                let is = near[at] == 255 && out[at] == 0;
                if is && !was {
                    seeds.push(at);
                }
                was = is;
            }
        }
    }
    if soft {
        // The soft pixels right beside what was found belong to its edge.
        let inside = out.clone();
        area::rows(&mut out, w, |y, row| {
            for (x, a) in row.iter_mut().enumerate().filter(|(_, a)| **a == 0) {
                let at = y * w + x;
                let touches = (x > 0 && inside[at - 1] == 255) || (x + 1 < w && inside[at + 1] == 255) || (y > 0 && inside[at - w] == 255) || (y + 1 < h && inside[at + w] == 255);
                if touches {
                    *a = near[at];
                }
            }
        });
    }
    Mask { area: whole, a: out }.trimmed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flood_stops_at_other_colours() {
        let whole = Area::of(60, 50);
        let mut px = vec![0xFFFF_FFFF; 60 * 50];
        // A wall with a gap, and a separate white room.
        (0..50).filter(|y| *y != 25).for_each(|y| px[y * 60 + 20] = 0xFF00_0000);
        (0..50).for_each(|y| px[y * 60 + 40] = 0xFF00_0000);
        let one = find(&px, whole, None, (5, 5), 0.1, true, false);
        assert_eq!(one.a.iter().filter(|a| **a > 0).count(), 40 * 50 - 49);
        assert_eq!((one.at(20, 25), one.at(20, 24), one.at(41, 5)), (255, 0, 0));
        let all = find(&px, whole, None, (5, 5), 0.1, false, false);
        assert_eq!((all.at(41, 5), all.at(40, 5)), (255, 0));
        assert_eq!(find(&px, whole, None, (5, 5), 1.0, true, false), Mask::full(whole));
        assert!(find(&px, whole, None, (-1, 5), 1.0, true, false).area.is_empty());
    }

    #[test]
    fn a_flood_is_fast() {
        let (w, h) = (3840, 2160);
        let px: Vec<u32> = (0..w * h).map(|i| if i % 97 == 0 && (i / w) % 3 != 0 { 0xFF00_0000 } else { 0xFFFF_FFFF }).collect();
        let start = std::time::Instant::now();
        let found = find(&px, Area::of(w, h), None, (1, 0), 0.2, true, true);
        println!("flood of a 4K picture: {:?}", start.elapsed());
        assert!(found.at(w as i32 - 1, h as i32 - 1) > 0);
    }
}
