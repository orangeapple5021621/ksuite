//! Outlines made of points, turned into masks with smooth edges.

use crate::area::{self, Area};
use crate::mask::Mask;
use std::f32::consts::{PI, TAU};

pub type Point = (f32, f32);

/// How finely every row of pixels is looked at.
const FINE: usize = 8;

/// Closed outlines. Where they lie over each other the same way round, both together count once.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Path(pub Vec<Vec<Point>>);

/// Turns, sizes and moves points: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Turn {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Turn {
    pub const NONE: Self = Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    pub fn shift(x: f32, y: f32) -> Self {
        Self { e: x, f: y, ..Self::NONE }
    }

    /// Around `middle`, first sized and then turned by `angle`.
    pub fn about(middle: Point, (sx, sy): Point, angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        let (a, b, c, d) = (cos * sx, sin * sx, -sin * sy, cos * sy);
        Self { a, b, c, d, e: middle.0 - a * middle.0 - c * middle.1, f: middle.1 - b * middle.0 - d * middle.1 }
    }

    pub fn apply(&self, (x, y): Point) -> Point {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    /// First this one, then `next`.
    pub fn then(&self, next: &Self) -> Self {
        let (a, b) = (next.a * self.a + next.c * self.b, next.b * self.a + next.d * self.b);
        let (c, d) = (next.a * self.c + next.c * self.d, next.b * self.c + next.d * self.d);
        let (e, f) = next.apply((self.e, self.f));
        Self { a, b, c, d, e, f }
    }

    /// The way back, if there is one.
    pub fn back(&self) -> Option<Self> {
        let size = self.a * self.d - self.b * self.c;
        if size.abs() < 1e-6 {
            return None;
        }
        let (a, b, c, d) = (self.d / size, -self.b / size, -self.c / size, self.a / size);
        Some(Self { a, b, c, d, e: -(a * self.e + c * self.f), f: -(b * self.e + d * self.f) })
    }
}

/// A piece of a circle, from `from` to `to`, fine enough for its size.
fn arc((x, y): Point, (rx, ry): Point, from: f32, to: f32) -> impl Iterator<Item = Point> {
    let steps = ((to - from).abs() * (rx.max(ry).max(1.0) * 4.0).sqrt() * 1.5).ceil().max(2.0) as usize;
    (0..=steps).map(move |i| {
        let (sin, cos) = (from + (to - from) * i as f32 / steps as f32).sin_cos();
        (x + rx * cos, y + ry * sin)
    })
}

pub fn curve(from: Point, a: Point, b: Point, to: Point) -> impl Iterator<Item = Point> {
    let long = way(from, a) + way(a, b) + way(b, to);
    let steps = (long.sqrt() * 2.0).ceil().clamp(4.0, 200.0) as usize;
    (1..=steps).map(move |i| {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let (p, q, r, s) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        (p * from.0 + q * a.0 + r * b.0 + s * to.0, p * from.1 + q * a.1 + r * b.1 + s * to.1)
    })
}

pub fn way(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The size of an outline; less than nothing if it goes the other way round.
fn size(points: &[Point]) -> f32 {
    let next = points.iter().cycle().skip(1);
    points.iter().zip(next).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f32>() / 2.0
}

impl Path {
    pub fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self(vec![vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]])
    }

    pub fn round(x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) -> Self {
        let r = radius.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        if r < 0.05 {
            return Self::rect(x0, y0, x1, y1);
        }
        let corners = [((x1 - r, y0 + r), -PI / 2.0), ((x1 - r, y1 - r), 0.0), ((x0 + r, y1 - r), PI / 2.0), ((x0 + r, y0 + r), PI)];
        Self(vec![corners.into_iter().flat_map(|(middle, from)| arc(middle, (r, r), from, from + PI / 2.0)).collect()])
    }

    pub fn ellipse(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        let middle = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        Self(vec![arc(middle, ((x1 - x0) / 2.0, (y1 - y0) / 2.0), 0.0, TAU).collect()])
    }

    pub fn turned(&self, turn: &Turn) -> Self {
        Self(self.0.iter().map(|points| points.iter().map(|point| turn.apply(*point)).collect()).collect())
    }

    pub fn points(&self) -> impl Iterator<Item = Point> + '_ {
        self.0.iter().flatten().copied()
    }

    /// All outlines the same way round, so that together they never cancel each other out.
    fn all_one_way(mut self) -> Self {
        self.0.iter_mut().filter(|points| size(points) < 0.0).for_each(|points| points.reverse());
        self
    }

    /// The pixels inside, as far as they are in `whole`. `crisp` has no half pixels.
    pub fn fill(&self, whole: Area, crisp: bool) -> Mask {
        let area = Area::around(self.points(), 0.0).and(whole);
        if area.is_empty() {
            return Mask::default();
        }
        let sides: Vec<(Point, Point, i32)> = (self.0.iter())
            .flat_map(|points| points.iter().zip(points.iter().cycle().skip(1)))
            .filter(|(a, b)| a.1 != b.1)
            .map(|(a, b)| if a.1 < b.1 { (*a, *b, 1) } else { (*b, *a, -1) })
            .collect();
        // Every row only looks at the sides that reach it.
        let mut near: Vec<Vec<u32>> = vec![Vec::new(); area.h()];
        for (at, (a, b, _)) in sides.iter().enumerate() {
            let from = (a.1.floor() as i32).max(area.y0);
            let to = (b.1.ceil() as i32).min(area.y1);
            (from..to).for_each(|y| near[(y - area.y0) as usize].push(at as u32));
        }
        let mut mask = Mask::new(area);
        let (left, wide, fine) = (area.x0 as f32, area.w() as f32, if crisp { 1 } else { FINE });
        area::rows(&mut mask.a, area.w(), |at, row| {
            let mut sums = vec![0f32; row.len() + 1];
            let mut hits: Vec<(f32, i32)> = Vec::new();
            for step in 0..fine {
                let y = area.y0 as f32 + at as f32 + (step as f32 + 0.5) / fine as f32;
                hits.clear();
                hits.extend(near[at].iter().map(|side| &sides[*side as usize]).filter(|(a, b, _)| a.1 <= y && y < b.1).map(|(a, b, way)| {
                    let x = a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1) - left;
                    (if crisp { (x - 0.5).ceil() } else { x }.clamp(0.0, wide), *way)
                }));
                hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let (mut turns, mut from) = (0, 0.0);
                for (x, way) in &hits {
                    let was_in = turns != 0;
                    turns += way;
                    let is_in = turns != 0;
                    match (was_in, is_in) {
                        (false, true) => from = *x,
                        (true, false) => add_span(&mut sums, from, *x, 1.0 / fine as f32),
                        _ => {}
                    }
                }
            }
            let mut sum = 0.0;
            for (a, more) in row.iter_mut().zip(&sums) {
                sum += more;
                *a = (sum * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
        });
        mask
    }
}

/// Adds a span to sums of differences: after adding them up from the left, every pixel has its share.
fn add_span(sums: &mut [f32], from: f32, to: f32, much: f32) {
    let mut edge = |x: f32, much: f32| {
        let at = (x as usize).min(sums.len() - 1);
        let part = x - at as f32;
        sums[at] += much * (1.0 - part);
        if let Some(next) = sums.get_mut(at + 1) {
            *next += much * part;
        }
    };
    edge(from, much);
    edge(to, -much);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum End {
    #[default]
    Round,
    Flat,
    Arrow,
    Open,
    Dot,
}

impl End {
    pub const ALL: [(Self, &str); 5] = [(Self::Round, "Round"), (Self::Flat, "Flat"), (Self::Arrow, "Arrow"), (Self::Open, "Open arrow"), (Self::Dot, "Dot")];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Dash {
    #[default]
    None,
    Dash,
    Dot,
    DashDot,
}

impl Dash {
    pub const ALL: [(Self, &str); 4] = [(Self::None, "Solid"), (Self::Dash, "Dashes"), (Self::Dot, "Dots"), (Self::DashDot, "Dash and dot")];

    /// Lengths that are drawn and left out by turns, for a line one pixel wide.
    fn pattern(self) -> &'static [f32] {
        match self {
            Self::None => &[],
            Self::Dash => &[3.0, 2.0],
            Self::Dot => &[1.0, 1.5],
            Self::DashDot => &[3.0, 1.5, 1.0, 1.5],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pen {
    pub wide: f32,
    pub dash: Dash,
    pub ends: [End; 2],
    /// Corners stay sharp instead of round.
    pub sharp: bool,
}

/// A line along `points`, as an outline that can be filled.
pub fn line(points: &[Point], closed: bool, pen: &Pen) -> Path {
    let mut points: Vec<Point> = points.to_vec();
    points.dedup_by(|a, b| way(*a, *b) < 0.01);
    if closed && points.len() > 2 && way(points[0], points[points.len() - 1]) >= 0.01 {
        points.push(points[0]);
    }
    let half = pen.wide / 2.0;
    if points.len() < 2 {
        let Some((x, y)) = points.first().copied() else { return Path::default() };
        return Path::ellipse(x - half, y - half, x + half, y + half);
    }
    let mut all = Vec::new();
    if !closed {
        // An arrow is as long as it is wide, and the line ends inside of it.
        let last = points.len() - 1;
        let (head, tail) = (pen.ends[1], pen.ends[0]);
        let (first, final_) = (points[0], points[last]);
        points[last] = tip(&mut all, points[last - 1], final_, head, pen.wide);
        points[0] = tip(&mut all, points[1], first, tail, pen.wide);
    }
    let pattern: Vec<f32> = pen.dash.pattern().iter().map(|long| long * pen.wide.max(1.0)).collect();
    if pattern.is_empty() {
        let flat = [pen.ends[0] != End::Round, pen.ends[1] != End::Round];
        thick(&mut all, &points, closed, half, pen.sharp, flat);
    } else {
        cut(&points, &pattern).iter().for_each(|piece| thick(&mut all, piece, false, half, pen.sharp, [true, true]));
    }
    Path(all).all_one_way()
}

/// Adds what is at the end of a line and returns where the line itself has to stop.
fn tip(all: &mut Vec<Vec<Point>>, from: Point, to: Point, end: End, wide: f32) -> Point {
    let long = way(from, to).max(0.001);
    let (x, y) = ((to.0 - from.0) / long, (to.1 - from.1) / long);
    let at = |along: f32, beside: f32| (to.0 + x * along - y * beside, to.1 + y * along + x * beside);
    let size = (wide * 3.0).max(wide + 5.0);
    match end {
        End::Round | End::Flat => to,
        End::Dot => {
            all.push(arc(to, (size / 2.0, size / 2.0), 0.0, TAU).collect());
            to
        }
        End::Arrow => {
            all.push(vec![at(0.0, 0.0), at(-size, size * 0.5), at(-size * 0.8, 0.0), at(-size, -size * 0.5)]);
            at(-(size * 0.8).min(long), 0.0)
        }
        End::Open => {
            thick(all, &[at(-size * 0.75, size * 0.6), at(0.0, 0.0), at(-size * 0.75, -size * 0.6)], false, wide / 2.0, true, [false, false]);
            at(-(wide * 0.6).min(long), 0.0)
        }
    }
}

fn thick(all: &mut Vec<Vec<Point>>, points: &[Point], closed: bool, half: f32, sharp: bool, flat: [bool; 2]) {
    let count = points.len();
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let long = way(a, b).max(0.001);
        let (x, y) = (-(b.1 - a.1) / long * half, (b.0 - a.0) / long * half);
        all.push(vec![(a.0 + x, a.1 + y), (b.0 + x, b.1 + y), (b.0 - x, b.1 - y), (a.0 - x, a.1 - y)]);
    }
    let dot = |(x, y): Point| arc((x, y), (half, half), 0.0, TAU).collect::<Vec<_>>();
    for at in 0..count {
        let (before, after) = match (at, closed) {
            (0, true) => (points[count - 2], points[1]),
            (0, false) => {
                if !flat[0] {
                    all.push(dot(points[0]));
                }
                continue;
            }
            _ if at == count - 1 && closed => continue,
            _ if at == count - 1 => {
                if !flat[1] {
                    all.push(dot(points[at]));
                }
                continue;
            }
            _ => (points[at - 1], points[at + 1]),
        };
        match corner(before, points[at], after, half).filter(|_| sharp) {
            Some(corner) => all.push(corner),
            None if half > 0.6 => all.push(dot(points[at])),
            None => {}
        }
    }
}

/// The sharp point where two thick lines meet, unless it would be very long.
fn corner(before: Point, at: Point, after: Point, half: f32) -> Option<Vec<Point>> {
    let unit = |a: Point, b: Point| {
        let long = way(a, b).max(0.001);
        ((b.0 - a.0) / long, (b.1 - a.1) / long)
    };
    let (u, v) = (unit(before, at), unit(at, after));
    let turn = u.0 * v.1 - u.1 * v.0;
    let along = u.0 * v.0 + u.1 * v.1;
    const LONGEST: f32 = -0.92;
    if along < LONGEST {
        return None;
    }
    let side = if turn > 0.0 { half } else { -half };
    let (p, q) = ((at.0 + u.1 * side, at.1 - u.0 * side), (at.0 + v.1 * side, at.1 - v.0 * side));
    let reach = side / (1.0 + along);
    let peak = (at.0 + (u.1 + v.1) * reach, at.1 - (u.0 + v.0) * reach);
    Some(vec![at, p, peak, q])
}

/// The pieces of a line that are drawn, for a pattern of lengths.
fn cut(points: &[Point], pattern: &[f32]) -> Vec<Vec<Point>> {
    let (mut pieces, mut piece, mut at, mut left) = (Vec::new(), vec![points[0]], 0, pattern[0]);
    for pair in points.windows(2) {
        let (mut a, b) = (pair[0], pair[1]);
        loop {
            let long = way(a, b);
            if long <= left {
                left -= long;
                if at % 2 == 0 {
                    piece.push(b);
                }
                break;
            }
            let part = left / long;
            a = (a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part);
            if at % 2 == 0 {
                piece.push(a);
                pieces.push(std::mem::take(&mut piece));
            } else {
                piece = vec![a];
            }
            at += 1;
            left = pattern[at % pattern.len()];
        }
    }
    if piece.len() > 1 {
        pieces.push(piece);
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Area = Area::new(0, 0, 200, 200);

    fn inked(mask: &Mask) -> f32 {
        mask.a.iter().map(|a| *a as f32 / 255.0).sum()
    }

    #[test]
    fn shapes_are_as_large_as_they_should_be() {
        assert_eq!(Path::rect(10.0, 10.0, 20.0, 30.0).fill(WHOLE, false), Mask::full(Area::new(10, 10, 20, 30)));
        let half = Path::rect(10.5, 10.25, 20.0, 30.0).fill(WHOLE, false);
        assert!((inked(&half) - 9.5 * 19.75).abs() < 0.5, "{}", inked(&half));
        assert_eq!(half.at(10, 15), 128);
        let circle = Path::ellipse(20.0, 20.0, 120.0, 120.0).fill(WHOLE, false);
        assert!((inked(&circle) - PI * 2500.0).abs() < 12.0, "{}", inked(&circle));
        let crisp = Path::ellipse(20.0, 20.0, 120.0, 120.0).fill(WHOLE, true);
        assert!(crisp.a.iter().all(|a| *a == 0 || *a == 255));
        assert!((inked(&crisp) - PI * 2500.0).abs() < 40.0);
        assert!(Path::rect(-50.0, -50.0, -10.0, -10.0).fill(WHOLE, false).area.is_empty());
        let cut = Path::rect(-50.0, 190.0, 10.0, 500.0).fill(WHOLE, false);
        assert_eq!((cut.area, cut.at(0, 199)), (Area::new(0, 190, 10, 200), 255));
    }

    #[test]
    fn what_overlaps_counts_once() {
        let both = Path([Path::rect(10.0, 10.0, 30.0, 30.0).0, Path::rect(20.0, 20.0, 40.0, 40.0).0].concat());
        assert_eq!(inked(&both.fill(WHOLE, false)), 700.0);
    }

    #[test]
    fn lines_have_their_width_and_their_ends() {
        let pen = Pen { wide: 6.0, dash: Dash::None, ends: [End::Flat; 2], sharp: false };
        let flat = line(&[(20.0, 50.0), (120.0, 50.0)], false, &pen).fill(WHOLE, false);
        assert!((inked(&flat) - 600.0).abs() < 1.0, "{}", inked(&flat));
        let round = line(&[(20.0, 50.0), (120.0, 50.0)], false, &Pen { ends: [End::Round; 2], ..pen }).fill(WHOLE, false);
        assert!((inked(&round) - 600.0 - PI * 9.0).abs() < 1.5, "{}", inked(&round));
        let dashes = line(&[(20.0, 50.0), (120.0, 50.0)], false, &Pen { dash: Dash::Dash, ..pen }).fill(WHOLE, false);
        assert!((inked(&dashes) - 6.0 * 64.0).abs() < 30.0, "{}", inked(&dashes));
        let arrow = line(&[(20.0, 50.0), (120.0, 50.0)], false, &Pen { ends: [End::Flat, End::Arrow], ..pen }).fill(WHOLE, false);
        assert!(arrow.at(104, 55) > 200 && arrow.at(60, 55) == 0 && arrow.at(121, 50) == 0);
    }

    #[test]
    fn a_frame_has_sharp_corners() {
        let pen = Pen { wide: 10.0, dash: Dash::None, ends: [End::Flat; 2], sharp: true };
        let square = [(50.0, 50.0), (150.0, 50.0), (150.0, 150.0), (50.0, 150.0)];
        for points in [square.to_vec(), square.iter().rev().copied().collect()] {
            let frame = line(&points, true, &pen).fill(WHOLE, false);
            assert!((inked(&frame) - (110.0 * 110.0 - 90.0 * 90.0)).abs() < 2.0, "{}", inked(&frame));
            assert_eq!((frame.at(45, 45), frame.at(154, 154), frame.at(100, 100)), (255, 255, 0));
        }
    }

    #[test]
    fn turns_go_back() {
        let turn = Turn::about((30.0, 40.0), (2.0, 0.5), 0.7).then(&Turn::shift(5.0, -3.0));
        let (x, y) = turn.back().unwrap().apply(turn.apply((12.0, 34.0)));
        assert!((x - 12.0).abs() < 1e-3 && (y - 34.0).abs() < 1e-3);
        assert!(Turn::about((0.0, 0.0), (0.0, 1.0), 0.0).back().is_none());
    }
}
