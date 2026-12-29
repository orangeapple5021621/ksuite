//! One stroke of a brush, from pressing the button until it is let go. How much of it covers a pixel is
//! kept apart from the picture, so a stroke never gets darker where it crosses itself.

use crate::area::Area;
use crate::path::Point;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tip {
    pub size: f32,
    /// 1 is hard, 0 fades from the middle on.
    pub hard: f32,
    /// No half pixels.
    pub crisp: bool,
}

pub struct Stroke {
    tip: Tip,
    whole: Area,
    /// One byte for every pixel of the picture; untouched parts take no memory.
    cover: Vec<u8>,
    points: Vec<Point>,
    /// All that was touched so far.
    pub area: Area,
}

impl Stroke {
    pub fn new(whole: Area, tip: Tip) -> Self {
        Self { tip, whole, cover: vec![0; whole.count()], points: Vec::new(), area: Area::default() }
    }

    pub fn at(&self, x: i32, y: i32) -> &[u8] {
        &self.cover[y as usize * self.whole.w() + x as usize..]
    }

    pub fn last(&self) -> Option<Point> {
        self.points.last().copied()
    }

    /// Goes on to `point` in a smooth curve and returns what has changed.
    pub fn go(&mut self, point: Point) -> Area {
        let point = if self.tip.crisp { (point.0.floor() + 0.5, point.1.floor() + 0.5) } else { point };
        if self.points.last() == Some(&point) {
            return Area::default();
        }
        self.points.push(point);
        let changed = match self.points[..] {
            [] => Area::default(),
            [only] => self.segment(only, only),
            [a, b] => self.segment(a, middle(a, b)),
            // Where the mouse turns back the line goes all the way there.
            [.., a, b, c] if !self.tip.crisp && (b.0 - a.0) * (c.0 - b.0) + (b.1 - a.1) * (c.1 - b.1) < 0.0 => self.segment(middle(a, b), b).with(self.segment(b, middle(b, c))),
            [.., a, b, c] if !self.tip.crisp => {
                // The mouse only says where it is now and then; curves through the middles look drawn by hand.
                let (from, to) = (middle(a, b), middle(b, c));
                let steps = (crate::path::way(from, to) / (self.tip.size * 0.25).max(1.5)).ceil().clamp(1.0, 24.0) as usize;
                let mut last = from;
                (1..=steps).fold(Area::default(), |all, i| {
                    let t = i as f32 / steps as f32;
                    let u = 1.0 - t;
                    let next = (u * u * from.0 + 2.0 * u * t * b.0 + t * t * to.0, u * u * from.1 + 2.0 * u * t * b.1 + t * t * to.1);
                    let part = self.segment(last, next);
                    last = next;
                    all.with(part)
                })
            }
            [.., b, c] => self.segment(b, c),
        };
        // A crisp line does not lag behind the mouse.
        let changed = match self.points[..] {
            [a, b] if self.tip.crisp => changed.with(self.segment(a, b)),
            _ => changed,
        };
        self.area = self.area.with(changed);
        changed
    }

    /// Draws the rest up to where the mouse is.
    pub fn end(&mut self) -> Area {
        let changed = match self.points[..] {
            [.., a, b] if !self.tip.crisp => self.segment(middle(a, b), b),
            _ => Area::default(),
        };
        self.area = self.area.with(changed);
        changed
    }

    /// A straight line from the last point, for drawing with Shift held.
    pub fn straight(&mut self, to: Point) -> Area {
        let from = self.points.last().copied().unwrap_or(to);
        self.points = vec![to];
        let changed = self.segment(from, to);
        self.area = self.area.with(changed);
        changed
    }

    fn segment(&mut self, a: Point, b: Point) -> Area {
        let Tip { size, hard, crisp } = self.tip;
        let radius = (size / 2.0).max(0.5);
        let area = Area::around([a, b], radius + 1.0).and(self.whole);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let long = dx * dx + dy * dy;
        let inner = radius * hard.clamp(0.0, 1.0);
        let wide = self.whole.w();
        for y in area.y0..area.y1 {
            let row = &mut self.cover[y as usize * wide..][area.columns()];
            let py = y as f32 + 0.5 - a.1;
            for (cover, x) in row.iter_mut().zip(area.x0..) {
                let px = x as f32 + 0.5 - a.0;
                let t = if long > 0.0 { ((px * dx + py * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
                let (ex, ey) = (px - dx * t, py - dy * t);
                let way = (ex * ex + ey * ey).sqrt();
                let much = if crisp {
                    (way < radius.max(0.501)) as u8 as f32
                } else if way <= inner - 0.5 {
                    1.0
                } else {
                    let edge = (radius - way + 0.5).clamp(0.0, 1.0);
                    let fade = ((radius + 0.5 - way) / (radius + 0.5 - inner).max(1.0)).clamp(0.0, 1.0);
                    if hard >= 1.0 { edge } else { edge * fade * fade * (3.0 - 2.0 * fade) }
                };
                *cover = (*cover).max((much * 255.0 + 0.5) as u8);
            }
        }
        area
    }
}

fn middle(a: Point, b: Point) -> Point {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Area = Area::new(0, 0, 300, 200);

    fn drawn(tip: Tip, points: &[Point]) -> Stroke {
        let mut stroke = Stroke::new(WHOLE, tip);
        points.iter().for_each(|point| _ = stroke.go(*point));
        stroke.end();
        stroke
    }

    #[test]
    fn a_stroke_covers_its_width_and_nothing_twice() {
        let tip = Tip { size: 20.0, hard: 1.0, crisp: false };
        let stroke = drawn(tip, &[(50.0, 100.0), (150.0, 100.0), (250.0, 100.0), (150.0, 100.0)]);
        assert_eq!((stroke.at(150, 100)[0], stroke.at(150, 91)[0], stroke.at(150, 88)[0], stroke.at(45, 100)[0], stroke.at(255, 100)[0]), (255, 255, 0, 255, 255));
        assert_eq!(stroke.area.y0, 88);
        let soft = drawn(Tip { hard: 0.0, ..tip }, &[(50.0, 100.0), (150.0, 100.0)]);
        let (middle, half, edge) = (soft.at(100, 100)[0], soft.at(100, 95)[0], soft.at(100, 91)[0]);
        assert!(middle > 240 && half < middle && half > 80 && edge < 40, "{middle} {half} {edge}");
    }

    #[test]
    fn a_pencil_draws_single_pixels() {
        let stroke = drawn(Tip { size: 1.0, hard: 1.0, crisp: true }, &[(10.2, 10.7), (20.4, 10.1)]);
        let row = &stroke.at(0, 10)[..30];
        assert!(row.iter().enumerate().all(|(x, a)| *a == if (10..=20).contains(&x) { 255 } else { 0 }), "{row:?}");
        assert!(stroke.at(0, 9)[..30].iter().all(|a| *a == 0));
    }

    #[test]
    fn strokes_at_the_edge_and_outside_do_no_harm() {
        let stroke = drawn(Tip { size: 40.0, hard: 0.5, crisp: false }, &[(-100.0, -100.0), (0.0, 0.0), (299.0, 199.0), (900.0, 900.0)]);
        assert!(stroke.at(0, 0)[0] > 0 && stroke.at(299, 199)[0] > 0);
    }
}
