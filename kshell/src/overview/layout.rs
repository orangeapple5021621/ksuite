//! Where every window goes when they are all spread out.

use kit::Rect;

/// Room between two windows, and below each for its title.
const GAP: f32 = 34.0;
pub const TITLE: f32 = 40.0;
/// Even a lone window shrinks a little, so it is clear that this is a picture of it.
const LARGEST: f32 = 0.82;
/// Small windows shrink less than large ones, down to where this is their longer side.
const SMALL: f32 = 760.0;

/// Spreads the windows over the area in rows, each as close to where it came from as that allows.
pub fn arrange(windows: &[Rect], area: Rect) -> Vec<Rect> {
    let sizes: Vec<(f32, f32)> = windows.iter().map(|window| {
        let grow = (SMALL / window.w.max(window.h)).clamp(1.0, 1.7);
        (window.w * grow, window.h * grow)
    }).collect();
    let mut best = (0.0, Vec::new());
    for count in 1..=windows.len() {
        let rows = rows(windows, count);
        let scale = fit(&rows, &sizes, area);
        if scale > best.0 * 1.02 {
            best = (scale, rows);
        }
    }
    let (scale, rows) = best;
    // What looks larger than life is shown in its own size.
    let shown = |i: usize| {
        let scale = scale.min(LARGEST * windows[i].w / sizes[i].0);
        (sizes[i].0 * scale, sizes[i].1 * scale)
    };
    let tall = |row: &[usize]| row.iter().map(|i| shown(*i).1).fold(0.0, f32::max);
    let all: f32 = rows.iter().map(|row| tall(row) + TITLE).sum::<f32>() + GAP * (rows.len().max(1) - 1) as f32;
    let mut places = vec![Rect::default(); windows.len()];
    let mut y = area.y + (area.h - all) / 2.0;
    for row in &rows {
        let wide: f32 = row.iter().map(|i| shown(*i).0).sum::<f32>() + GAP * (row.len() - 1) as f32;
        let mut x = area.x + (area.w - wide) / 2.0;
        for i in row {
            let (w, h) = shown(*i);
            places[*i] = Rect::new(x.round(), (y + (tall(row) - h) / 2.0).round(), w.round(), h.round());
            x += w + GAP;
        }
        y += tall(row) + TITLE + GAP;
    }
    places
}

/// How wide the title of each may be without touching those beside it.
pub fn title_widths(places: &[Rect]) -> Vec<f32> {
    let nearest = |place: &Rect| {
        let (x, y) = place.centre();
        let beside = places.iter().map(Rect::centre).filter(|other| (other.1 - y).abs() < TITLE / 2.0 && other.0 != x);
        beside.map(|other| (other.0 - x).abs()).fold(f32::MAX, f32::min)
    };
    places.iter().map(|place| place.w.clamp(180.0, 420.0).min(nearest(place) - 8.0)).collect()
}

/// Deals the windows out from top to bottom, and each row from left to right.
fn rows(windows: &[Rect], count: usize) -> Vec<Vec<usize>> {
    let middle = |i: &usize| windows[*i].centre();
    let mut order: Vec<usize> = (0..windows.len()).collect();
    order.sort_by(|a, b| middle(a).1.total_cmp(&middle(b).1));
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let (from, to) = (i * order.len() / count, (i + 1) * order.len() / count);
        let mut row = order[from..to].to_vec();
        row.sort_by(|a, b| middle(a).0.total_cmp(&middle(b).0));
        rows.push(row);
    }
    rows
}

/// The largest scale at which these rows still fit.
fn fit(rows: &[Vec<usize>], sizes: &[(f32, f32)], area: Rect) -> f32 {
    let across = |row: &Vec<usize>| (area.w - GAP * (row.len() - 1) as f32) / row.iter().map(|i| sizes[*i].0).sum::<f32>();
    let tall: f32 = rows.iter().map(|row| row.iter().map(|i| sizes[*i].1).fold(0.0, f32::max)).sum();
    let room = area.h - TITLE * rows.len() as f32 - GAP * (rows.len() - 1) as f32;
    rows.iter().map(across).fold(room / tall, f32::min).max(0.02)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

/// The next window in a direction. What lies straight ahead beats what is closer but off to the side.
pub fn next(places: &[Rect], from: usize, way: Way) -> Option<usize> {
    let (x, y) = places.get(from)?.centre();
    let far = |place: &Rect| {
        let (dx, dy) = (place.centre().0 - x, place.centre().1 - y);
        let (ahead, aside) = match way {
            Way::Left => (-dx, dy),
            Way::Right => (dx, dy),
            Way::Up => (-dy, dx),
            Way::Down => (dy, dx),
        };
        (ahead > 8.0 && ahead * 3.0 > aside.abs()).then(|| ahead + aside.abs() * 2.0)
    };
    let found = places.iter().enumerate().filter_map(|(i, place)| Some((i, far(place)?)));
    found.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(count: usize, seed: u64) -> Vec<Rect> {
        let mut state = seed;
        let mut dice = |from: f32, to: f32| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            from + (to - from) * ((state >> 40) as f32 / (1u64 << 24) as f32)
        };
        (0..count).map(|_| Rect::new(dice(0.0, 1400.0), dice(0.0, 700.0), dice(180.0, 2560.0), dice(120.0, 1400.0))).collect()
    }

    #[test]
    fn titles_never_touch() {
        let windows: Vec<Rect> = (0..9).map(|i| Rect::new(i as f32 * 30.0, (i % 3) as f32 * 40.0, 320.0 + i as f32 * 70.0, 560.0)).collect();
        for area in [Rect::new(0.0, 0.0, 512.0, 732.0), Rect::new(0.0, 0.0, 1920.0, 1040.0)] {
            let places = arrange(&windows, area);
            let titles: Vec<Rect> = places.iter().zip(title_widths(&places)).map(|(place, wide)| Rect::new(place.centre().0 - wide / 2.0, place.bottom(), wide, TITLE)).collect();
            for (i, one) in titles.iter().enumerate() {
                assert!(one.w > 40.0, "{one:?}");
                assert!(titles[i + 1..].iter().all(|other| one.right() <= other.x || other.right() <= one.x || one.bottom() <= other.y || other.bottom() <= one.y), "{titles:?}");
            }
        }
    }

    #[test]
    fn nothing_overlaps_or_leaves_the_screen() {
        for area in [Rect::new(40.0, 80.0, 2480.0, 1300.0), Rect::new(2600.0, 60.0, 1000.0, 1800.0)] {
            for count in 1..=40 {
                let windows = sample(count, count as u64 * 77 + 5);
                let places = arrange(&windows, area);
                for (i, place) in places.iter().enumerate() {
                    assert!(place.x >= area.x - 1.0 && place.right() <= area.right() + 1.0, "{i} of {count}: {place:?} in {area:?}");
                    assert!(place.y >= area.y - 1.0 && place.bottom() + TITLE <= area.bottom() + 1.0, "{i} of {count}: {place:?} in {area:?}");
                    assert!((place.w / place.h / (windows[i].w / windows[i].h) - 1.0).abs() < 0.1, "{i} of {count} is squeezed");
                    assert!(place.w <= windows[i].w * LARGEST + 1.0);
                    let apart = |other: &Rect| other.x >= place.right() || other.right() <= place.x || other.y >= place.bottom() + TITLE || other.bottom() + TITLE <= place.y;
                    assert!(places[..i].iter().all(apart), "{i} of {count} overlaps");
                }
            }
        }
    }

    #[test]
    fn windows_side_by_side_stay_that_way() {
        let windows = [Rect::new(1280.0, 0.0, 1280.0, 1400.0), Rect::new(0.0, 0.0, 1280.0, 1400.0)];
        let places = arrange(&windows, Rect::new(40.0, 40.0, 2480.0, 1360.0));
        assert!(places[0].x > places[1].right() && places[0].y == places[1].y);
        assert_eq!((next(&places, 0, Way::Left), next(&places, 0, Way::Right)), (Some(1), None));
        assert_eq!((next(&places, 1, Way::Right), next(&places, 1, Way::Up)), (Some(0), None));
        assert!(arrange(&[], Rect::new(0.0, 0.0, 100.0, 100.0)).is_empty() && next(&[], 0, Way::Up).is_none());
    }
}
