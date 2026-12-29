//! Shapes, drawn into the rectangle that the mouse pulls open.

use crate::path::{curve, Path, Point};
use std::f32::consts::{PI, TAU};

pub struct Shape {
    pub name: &'static str,
    /// Into the square from 0 to 1. `round` is how much of a corner is cut off, from 0 to 1.
    make: fn() -> Vec<Vec<Point>>,
}

pub const ALL: &[Shape] = &[
    Shape { name: "Rectangle", make: || vec![vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]] },
    Shape { name: "Rounded rectangle", make: Vec::new },
    Shape { name: "Ellipse", make: Vec::new },
    Shape { name: "Triangle", make: || vec![vec![(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]] },
    Shape { name: "Right triangle", make: || vec![vec![(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)]] },
    Shape { name: "Diamond", make: || vec![vec![(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]] },
    Shape { name: "Trapezoid", make: || vec![vec![(0.22, 0.0), (0.78, 0.0), (1.0, 1.0), (0.0, 1.0)]] },
    Shape { name: "Parallelogram", make: || vec![vec![(0.25, 0.0), (1.0, 0.0), (0.75, 1.0), (0.0, 1.0)]] },
    Shape { name: "Pentagon", make: || vec![even(5)] },
    Shape { name: "Hexagon", make: || vec![even(6)] },
    Shape { name: "Octagon", make: || vec![even(8)] },
    Shape { name: "Star, 4 points", make: || vec![star(4, 0.40)] },
    Shape { name: "Star, 5 points", make: || vec![star(5, 0.40)] },
    Shape { name: "Star, 6 points", make: || vec![star(6, 0.577)] },
    Shape { name: "Star, 12 points", make: || vec![star(12, 0.72)] },
    Shape { name: "Arrow right", make: || vec![arrow()] },
    Shape { name: "Arrow left", make: || vec![arrow().into_iter().map(|(x, y)| (1.0 - x, y)).collect()] },
    Shape { name: "Arrow up", make: || vec![arrow().into_iter().map(|(x, y)| (y, 1.0 - x)).collect()] },
    Shape { name: "Arrow down", make: || vec![arrow().into_iter().map(|(x, y)| (y, x)).collect()] },
    Shape { name: "Double arrow", make: || vec![vec![(0.0, 0.5), (0.27, 0.0), (0.27, 0.27), (0.73, 0.27), (0.73, 0.0), (1.0, 0.5), (0.73, 1.0), (0.73, 0.73), (0.27, 0.73), (0.27, 1.0)]] },
    Shape { name: "Heart", make: || vec![heart()] },
    Shape { name: "Cloud", make: || vec![cloud()] },
    Shape { name: "Drop", make: || vec![drop()] },
    Shape { name: "Moon", make: || vec![moon()] },
    Shape { name: "Lightning", make: || vec![filling(vec![(0.62, 0.0), (0.12, 0.56), (0.44, 0.56), (0.30, 1.0), (0.88, 0.38), (0.54, 0.38)])] },
    Shape { name: "Speech bubble", make: || vec![bubble()] },
    Shape { name: "Round speech bubble", make: || vec![round_bubble()] },
    Shape { name: "Check mark", make: || vec![filling(vec![(0.0, 0.55), (0.14, 0.40), (0.37, 0.63), (0.86, 0.10), (1.0, 0.25), (0.37, 0.92)])] },
    Shape { name: "Cross", make: || vec![vec![(0.0, 0.18), (0.18, 0.0), (0.5, 0.32), (0.82, 0.0), (1.0, 0.18), (0.68, 0.5), (1.0, 0.82), (0.82, 1.0), (0.5, 0.68), (0.18, 1.0), (0.0, 0.82), (0.32, 0.5)]] },
    Shape { name: "Plus", make: || vec![vec![(0.34, 0.0), (0.66, 0.0), (0.66, 0.34), (1.0, 0.34), (1.0, 0.66), (0.66, 0.66), (0.66, 1.0), (0.34, 1.0), (0.34, 0.66), (0.0, 0.66), (0.0, 0.34), (0.34, 0.34)]] },
    Shape { name: "Ring", make: || vec![circle(0.5, false), circle(0.31, true)] },
    Shape { name: "Gear", make: || vec![gear(), circle(0.17, true)] },
];

impl Shape {
    /// The outline in a rectangle, whose corners are as round as `radius` where the shape allows it.
    pub fn path(&self, (x0, y0): Point, (x1, y1): Point, radius: f32) -> Path {
        match self.name {
            "Ellipse" => Path::ellipse(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)),
            "Rounded rectangle" => Path::round(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1), radius),
            _ => Path((self.make)().into_iter().map(|points| points.into_iter().map(|(x, y)| (x0 + x * (x1 - x0), y0 + y * (y1 - y0))).collect()).collect()),
        }
    }
}

fn on_circle(middle: Point, radius: f32, turn: f32) -> Point {
    (middle.0 + radius * turn.sin(), middle.1 - radius * turn.cos())
}

/// Pulled wide so that every side of the square is touched.
fn filling(points: Vec<Point>) -> Vec<Point> {
    let ends = |at: fn(&Point) -> f32| points.iter().map(at).fold((f32::MAX, f32::MIN), |(low, high), x| (low.min(x), high.max(x)));
    let ((x0, x1), (y0, y1)) = (ends(|p| p.0), ends(|p| p.1));
    points.iter().map(|(x, y)| ((x - x0) / (x1 - x0), (y - y0) / (y1 - y0))).collect()
}

fn even(corners: usize) -> Vec<Point> {
    let turn = if corners % 4 == 0 { PI / corners as f32 } else { 0.0 };
    filling((0..corners).map(|i| on_circle((0.5, 0.5), 0.5, turn + TAU * i as f32 / corners as f32)).collect())
}

fn star(points: usize, inner: f32) -> Vec<Point> {
    filling((0..points * 2).map(|i| on_circle((0.5, 0.5), if i % 2 == 0 { 0.5 } else { 0.5 * inner }, PI * i as f32 / points as f32)).collect())
}

fn arrow() -> Vec<Point> {
    vec![(0.0, 0.28), (0.58, 0.28), (0.58, 0.0), (1.0, 0.5), (0.58, 1.0), (0.58, 0.72), (0.0, 0.72)]
}

fn circle(radius: f32, back: bool) -> Vec<Point> {
    const STEPS: i32 = 160;
    (0..STEPS).map(|i| on_circle((0.5, 0.5), radius, TAU * (if back { -i } else { i }) as f32 / STEPS as f32)).collect()
}

fn part(middle: Point, radius: f32, from: f32, to: f32) -> impl Iterator<Item = Point> {
    const STEPS: i32 = 40;
    (0..=STEPS).map(move |i| on_circle(middle, radius, from + (to - from) * i as f32 / STEPS as f32))
}

/// Curves are worked out at a large size and then made small, as they are finer for long ways.
fn curves(start: Point, all: &[[Point; 3]]) -> Vec<Point> {
    const LARGE: f32 = 400.0;
    let up = |(x, y): Point| (x * LARGE, y * LARGE);
    let mut points = vec![up(start)];
    for [a, b, to] in all {
        points.extend(curve(points[points.len() - 1], up(*a), up(*b), up(*to)));
    }
    points.into_iter().map(|(x, y)| (x / LARGE, y / LARGE)).collect()
}

fn heart() -> Vec<Point> {
    filling(curves((0.5, 0.25), &[[(0.5, 0.10), (0.38, 0.0), (0.25, 0.0)], [(0.10, 0.0), (0.0, 0.12), (0.0, 0.28)], [(0.0, 0.55), (0.28, 0.72), (0.5, 1.0)], [(0.72, 0.72), (1.0, 0.55), (1.0, 0.28)], [(1.0, 0.12), (0.90, 0.0), (0.75, 0.0)], [(0.62, 0.0), (0.5, 0.10), (0.5, 0.25)]]))
}

/// Where two circles cross: of both points the one that is farther from `away`.
fn cross((a, r): (Point, f32), (b, q): (Point, f32), away: Point) -> Point {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = dx.hypot(dy);
    let along = (long * long + r * r - q * q) / (2.0 * long);
    let beside = (r * r - along * along).max(0.0).sqrt();
    let point = |side: f32| (a.0 + (dx * along - dy * beside * side) / long, a.1 + (dy * along + dx * beside * side) / long);
    let far = |p: Point| (p.0 - away.0).hypot(p.1 - away.1);
    if far(point(1.0)) > far(point(-1.0)) { point(1.0) } else { point(-1.0) }
}

/// The piece of a circle from one of its points to another, with the clock.
fn piece((middle, radius): (Point, f32), from: Point, to: Point) -> impl Iterator<Item = Point> {
    let turn = |p: Point| (p.0 - middle.0).atan2(middle.1 - p.1);
    let start = turn(from);
    part(middle, radius, start, start + (turn(to) - start).rem_euclid(TAU))
}

fn cloud() -> Vec<Point> {
    const HUMPS: [(Point, f32); 4] = [((0.20, 0.68), 0.20), ((0.41, 0.42), 0.27), ((0.70, 0.50), 0.20), ((0.82, 0.70), 0.18)];
    let mut points = Vec::new();
    let mut from = (0.20, 0.88);
    for (at, hump) in HUMPS.into_iter().enumerate() {
        let to = HUMPS.get(at + 1).map_or((0.82, 0.88), |next| cross(hump, *next, (0.5, 0.9)));
        points.extend(piece(hump, from, to));
        from = to;
    }
    filling(points)
}

fn drop() -> Vec<Point> {
    filling(curves((0.5, 0.0), &[[(0.55, 0.22), (0.86, 0.46), (0.86, 0.66)], [(0.86, 0.86), (0.70, 1.0), (0.5, 1.0)], [(0.30, 1.0), (0.14, 0.86), (0.14, 0.66)], [(0.14, 0.46), (0.45, 0.22), (0.5, 0.0)]]))
}

fn moon() -> Vec<Point> {
    let (outer, inner) = (((0.5, 0.5), 0.5), ((0.68, 0.40), 0.41));
    let upper = cross(outer, inner, (1.0, 1.0));
    let lower = cross(outer, inner, (0.0, 0.0));
    let mut points: Vec<Point> = piece(inner, lower, upper).collect();
    points.reverse();
    filling(piece(outer, lower, upper).chain(points).collect())
}

fn bubble() -> Vec<Point> {
    let mut points = Path::round(0.0, 0.0, 1.0, 0.76, 0.12).0.remove(0);
    // The end of the lower side is where the tip hangs.
    let at = points.iter().position(|(x, y)| *y > 0.755 && *x < 0.5).unwrap_or(points.len());
    points.splice(at..at, [(0.42, 0.76), (0.20, 1.0), (0.22, 0.76)]);
    points
}

fn round_bubble() -> Vec<Point> {
    let mut points: Vec<Point> = part((0.5, 0.42), 0.5, PI * 1.18, PI * 1.18 + TAU * 0.93).map(|(x, y)| (x, 0.42 + (y - 0.42) * 0.84)).collect();
    points.push((0.14, 1.0));
    points
}

fn gear() -> Vec<Point> {
    const TEETH: usize = 9;
    let step = TAU / TEETH as f32;
    let tooth = |i: usize| {
        let middle = i as f32 * step;
        [(0.40, -0.30), (0.50, -0.17), (0.50, 0.17), (0.40, 0.30)].map(|(radius, at)| on_circle((0.5, 0.5), radius, middle + at * step))
    };
    (0..TEETH).flat_map(tooth).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::area::Area;

    #[test]
    fn every_shape_fills_its_rectangle() {
        for shape in ALL {
            let mask = shape.path((10.0, 20.0), (110.0, 90.0), 12.0).fill(Area::of(200, 200), false).trimmed();
            let Area { x0, y0, x1, y1 } = mask.area;
            let near = [(x0, 10), (y0, 20), (x1, 110), (y1, 90)].iter().all(|(is, should)| (is - should).abs() <= 1);
            assert!(near, "{} {:?}", shape.name, mask.area);
            let share = mask.a.iter().map(|a| *a as f32).sum::<f32>() / 255.0 / 7000.0;
            assert!((0.15..=1.0).contains(&share), "{} covers {share}", shape.name);
        }
        let ring = ALL.iter().find(|shape| shape.name == "Ring").unwrap().path((0.0, 0.0), (100.0, 100.0), 0.0).fill(Area::of(100, 100), false);
        assert_eq!((ring.at(50, 50), ring.at(50, 8)), (0, 255));
    }

    /// All shapes in one picture: `SHAPES=out.png`.
    #[test]
    #[ignore]
    fn sheet() {
        let (columns, step) = (8, 110);
        let (w, h) = (columns * step, ALL.len().div_ceil(columns) * step);
        let mut picture = crate::picture::Picture::blank(w, h, 0xFFFF_FFFF);
        for (i, shape) in ALL.iter().enumerate() {
            let (x, y) = ((i % columns * step + 10) as f32, (i / columns * step + 10) as f32);
            let mask = shape.path((x, y), (x + 90.0, y + 80.0), 14.0).fill(Area::of(w, h), false);
            picture.state.plane().edit(mask.area, |x, y, row| {
                if let Some((from, a)) = mask.row(x, y, row.len()) {
                    row[from..].iter_mut().zip(a).for_each(|(p, a)| *p = crate::blend::lay(*p, 0x00FF_7A1A | (*a as u32) << 24));
                }
            });
        }
        let path = std::env::var("SHAPES").unwrap();
        crate::files::save(std::path::Path::new(&path), &picture.state, picture.whole(), &Default::default(), 96.0).unwrap();
    }
}
