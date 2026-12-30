//! Chooses the 256 colours that a picture of a GIF may have. Plain areas keep exactly the colour they had.

use std::collections::HashMap;

const MOST: usize = 256;
/// So many of the most frequent colours are kept as they are.
const EXACT: usize = 96;

type Part = [u8; 3];

/// The colours, and for every pixel which of them it has.
pub fn few(px: &[u32]) -> (Vec<u32>, Vec<u8>) {
    let mut counts: HashMap<u32, u32> = HashMap::new();
    for run in px.chunk_by(|a, b| a == b) {
        *counts.entry(run[0] & 0xFF_FFFF).or_default() += run.len() as u32;
    }
    let mut all: Vec<(u32, u32)> = counts.into_iter().collect();
    all.sort_unstable_by_key(|(colour, count)| (std::cmp::Reverse(*count), *colour));
    let colours: Vec<u32> = if all.len() <= MOST {
        all.iter().map(|(colour, _)| *colour).collect()
    } else {
        let (exact, rest) = all.split_at(EXACT);
        exact.iter().map(|(colour, _)| *colour).chain(spread(rest, MOST - EXACT)).collect()
    };
    let parts: Vec<Part> = colours.iter().map(|colour| part(*colour)).collect();
    let near: HashMap<u32, u8> = all.iter().enumerate().map(|(i, (colour, _))| (*colour, if all.len() <= MOST || i < EXACT { i as u8 } else { nearest(&parts, part(*colour)) })).collect();
    let mut which = Vec::with_capacity(px.len());
    for run in px.chunk_by(|a, b| a == b) {
        which.resize(which.len() + run.len(), near[&(run[0] & 0xFF_FFFF)]);
    }
    (colours, which)
}

fn part(colour: u32) -> Part {
    [(colour >> 16) as u8, (colour >> 8) as u8, colour as u8]
}

fn nearest(parts: &[Part], [r, g, b]: Part) -> u8 {
    let far = |p: &Part| {
        let [x, y, z] = [r.abs_diff(p[0]) as u32, g.abs_diff(p[1]) as u32, b.abs_diff(p[2]) as u32];
        // The eye sees differences in green best, and in blue worst.
        3 * x * x + 6 * y * y + z * z
    };
    parts.iter().enumerate().min_by_key(|(_, p)| far(p)).map_or(0, |(i, _)| i as u8)
}

/// Splits the colours into groups that are alike, and takes the middle of each.
fn spread(colours: &[(u32, u32)], most: usize) -> Vec<u32> {
    let mut groups = vec![colours.iter().map(|(colour, count)| (part(*colour), *count)).collect::<Vec<_>>()];
    while groups.len() < most {
        // The one whose widest side matters most.
        let worth = |group: &Vec<(Part, u32)>| {
            let (side, wide) = widest(group);
            (wide as u64 * (group.iter().map(|(_, count)| *count as u64).sum::<u64>() as f64).sqrt() as u64, side)
        };
        let Some((i, (value, side))) = groups.iter().map(worth).enumerate().max_by_key(|(_, (value, _))| *value) else { break };
        if value == 0 {
            break;
        }
        let mut group = groups.swap_remove(i);
        group.sort_unstable_by_key(|(part, _)| part[side]);
        let middle = (group[0].0[side] as u32 + group[group.len() - 1].0[side] as u32) / 2;
        let cut = group.partition_point(|(part, _)| part[side] as u32 <= middle).clamp(1, group.len() - 1);
        let upper = group.split_off(cut);
        groups.extend([group, upper]);
    }
    groups.iter().filter(|group| !group.is_empty()).map(|group| {
        let all = group.iter().map(|(_, count)| *count as u64).sum::<u64>().max(1);
        (0..3).fold(0, |colour, side| colour << 8 | ((group.iter().map(|(part, count)| part[side] as u64 * *count as u64).sum::<u64>() + all / 2) / all) as u32)
    }).collect()
}

fn widest(group: &[(Part, u32)]) -> (usize, u32) {
    let wide = |side: usize| {
        let (low, high) = group.iter().fold((255u8, 0u8), |(low, high), (part, _)| (low.min(part[side]), high.max(part[side])));
        high.saturating_sub(low) as u32
    };
    (0..3).map(|side| (side, wide(side))).max_by_key(|(_, wide)| *wide).unwrap_or((0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn few_colours_stay_as_they_are() {
        let px = [0xFFF9_F9F9, 0xFFF9_F9F9, 0xFF12_3456, 0xFFF9_F9F9];
        let (colours, which) = few(&px);
        assert_eq!((colours, which), (vec![0xF9_F9F9, 0x12_3456], vec![0, 0, 1, 0]));
    }

    #[test]
    fn many_colours_come_close_and_plain_areas_stay_exact() {
        let mut px = vec![0xFFF9_F9F9; 5000];
        px.extend((0..20_000u32).map(|i| 0xFF00_0000 | (i % 200) << 16 | (i / 200 * 2) << 8 | 90));
        let (colours, which) = few(&px);
        assert!(colours.len() <= MOST && colours.len() > 200, "{}", colours.len());
        assert_eq!(colours[which[0] as usize], 0xF9_F9F9);
        let far = |(p, i): (&u32, &u8)| part(*p).iter().zip(part(colours[*i as usize])).map(|(a, b)| a.abs_diff(b)).max().unwrap();
        let worst = px.iter().zip(&which).map(far).max().unwrap();
        assert!(worst <= 16, "{worst}");
    }

    #[test]
    fn an_empty_picture_is_no_problem() {
        assert_eq!(few(&[]), (Vec::new(), Vec::new()));
    }
}
