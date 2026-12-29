//! Cursor path history, and its conversion into evenly spaced blur stamps.

use std::collections::VecDeque;

/// A jump both longer and faster than this is a warp (a game or window manager
/// moving the cursor), not a hand movement, so it must not draw a streak.
const WARP_DISTANCE: f32 = 400.0;
const WARP_SPEED: f64 = 100_000.0;
const MAX_LEAD_DISTANCE: f32 = 200.0;
pub const MAX_STAMPS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub t: f64,
}

impl Point {
    fn distance(&self, other: &Point) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

/// One copy of the cursor image; matches the HLSL `float4` instance layout.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    pub x: f32,
    pub y: f32,
    pub weight: f32,
    pub pad: f32,
}

#[derive(Default)]
pub struct Trail {
    points: VecDeque<Point>,
}

impl Trail {
    pub fn clear(&mut self) {
        self.points.clear();
    }

    pub fn last(&self) -> Option<Point> {
        self.points.back().copied()
    }

    /// The cursor rested at its last position until `t`.
    pub fn rest_until(&mut self, t: f64) {
        if let Some(last) = self.points.back_mut() {
            last.t = last.t.max(t);
        }
    }

    pub fn push(&mut self, x: f32, y: f32, t: f64, window: f64) {
        let point = Point { x, y, t };
        if let Some(last) = self.last() {
            let distance = point.distance(&last);
            let speed = distance as f64 / (t - last.t).max(1e-4);
            if distance > WARP_DISTANCE && speed > WARP_SPEED {
                self.clear();
            }
        }
        self.points.push_back(point);
        while self.points.len() > 2 && self.points[1].t < t - window {
            self.points.pop_front();
        }
    }

    pub fn is_still(&self) -> bool {
        self.points.iter().zip(self.points.iter().skip(1)).all(|(a, b)| a.distance(b) == 0.0)
    }

    /// Where the hardware cursor will be once this frame reaches the screen.
    /// Scaled down while slowing, so the trail does not shoot past a stop.
    fn predicted_head(&self, lead: f64) -> Option<Point> {
        let n = self.points.len();
        let last = self.last()?;
        let rest = Point { t: last.t + lead, ..last };
        if n < 3 {
            return Some(rest);
        }
        let velocity = |a: Point, b: Point| {
            let dt = (b.t - a.t).max(1e-4) as f32;
            ((b.x - a.x) / dt, (b.y - a.y) / dt)
        };
        let now = velocity(self.points[n - 2], last);
        let before = velocity(self.points[n - 3], self.points[n - 2]);
        let (speed, speed_before) = (now.0.hypot(now.1), before.0.hypot(before.1));
        if speed == 0.0 || now.0 * before.0 + now.1 * before.1 <= 0.0 {
            return Some(rest);
        }
        let reach = speed * (speed / speed_before).min(1.0) * lead as f32;
        let scale = reach.min(MAX_LEAD_DISTANCE) / speed;
        Some(Point { x: last.x + now.0 * scale, y: last.y + now.1 * scale, ..rest })
    }

    /// Fills `out` with stamps about a pixel apart, so the result is a smear
    /// instead of separate ghost cursors. Weight follows distance travelled, which
    /// keeps the trail equally visible at any speed and absent on tiny movements.
    pub fn stamps(&self, window: f64, lead: f64, cursor_width: f32, out: &mut Vec<Stamp>) {
        out.clear();
        let Some(head) = self.predicted_head(lead) else { return };
        let mut path: Vec<Point> = self.points.iter().copied().collect();
        path.push(head);

        let total: f32 = path.windows(2).map(|p| p[0].distance(&p[1])).sum();
        let spacing = (total / (MAX_STAMPS - path.len()) as f32).max(1.0);

        let slope = |i: usize| {
            let (a, b) = (path[i.saturating_sub(1)], path[(i + 1).min(path.len() - 1)]);
            let dt = (b.t - a.t).max(1e-4) as f32;
            ((b.x - a.x) / dt, (b.y - a.y) / dt)
        };
        for i in 0..path.len() - 1 {
            let (a, b) = (path[i], path[i + 1]);
            let length = a.distance(&b);
            if length == 0.0 {
                continue;
            }
            let (sa, sb) = (slope(i), slope(i + 1));
            let dt = (b.t - a.t) as f32;
            let count = (length / spacing).ceil() as usize;
            for k in 0..count {
                let u = (k as f32 + 0.5) / count as f32;
                let age = head.t - (a.t + (b.t - a.t) * u as f64);
                let life = 1.0 - (age / window) as f32;
                if life <= 0.0 {
                    continue;
                }
                let (u2, u3) = (u * u, u * u * u);
                let (h00, h10) = (2.0 * u3 - 3.0 * u2 + 1.0, u3 - 2.0 * u2 + u);
                let (h01, h11) = (3.0 * u2 - 2.0 * u3, u3 - u2);
                out.push(Stamp {
                    x: h00 * a.x + h10 * dt * sa.0 + h01 * b.x + h11 * dt * sb.0,
                    y: h00 * a.y + h10 * dt * sa.1 + h01 * b.y + h11 * dt * sb.1,
                    weight: length / count as f32 / cursor_width * life * life.sqrt(),
                    pad: 0.0,
                });
            }
        }
        out.truncate(MAX_STAMPS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 180.0;
    const WINDOW: f64 = 0.07;

    fn line(speed: f32, frames: usize) -> Trail {
        let mut trail = Trail::default();
        for i in 0..frames {
            let t = i as f64 * FRAME;
            trail.push(speed * t as f32, 0.0, t, WINDOW);
        }
        trail
    }

    fn stamps(trail: &Trail, lead: f64) -> Vec<Stamp> {
        let mut out = Vec::new();
        trail.stamps(WINDOW, lead, 12.0, &mut out);
        out
    }

    #[test]
    fn fast_motion_has_no_gaps() {
        let out = stamps(&line(15_000.0, 40), 2.0 * FRAME);
        assert!(out.len() > 500);
        assert!(out.windows(2).all(|s| (s[1].x - s[0].x).hypot(s[1].y - s[0].y) < 1.6));
    }

    #[test]
    fn head_reaches_the_real_cursor() {
        let trail = line(6_000.0, 40);
        let expected = trail.last().unwrap().x + 6_000.0 * 2.0 * FRAME as f32;
        let out = stamps(&trail, 2.0 * FRAME);
        assert!((out.last().unwrap().x - expected).abs() < 2.0);
    }

    #[test]
    fn stopping_does_not_overshoot() {
        let mut trail = line(6_000.0, 40);
        let last = trail.last().unwrap();
        trail.push(last.x, 0.0, last.t + FRAME, WINDOW);
        let furthest = stamps(&trail, 2.0 * FRAME).iter().map(|s| s.x).fold(0.0, f32::max);
        assert!(furthest <= last.x + 8.0, "{furthest} vs {}", last.x);
    }

    #[test]
    fn warp_draws_nothing() {
        let mut trail = line(500.0, 10);
        trail.push(2_000.0, 900.0, 10.0 * FRAME, WINDOW);
        assert!(stamps(&trail, FRAME).is_empty());
    }

    #[test]
    fn slow_frame_is_not_a_warp() {
        let mut trail = line(500.0, 10);
        let t = trail.last().unwrap().t;
        trail.push(600.0, 0.0, t + 0.06, WINDOW);
        assert!(!stamps(&trail, FRAME).is_empty());
    }

    #[test]
    fn resting_cursor_leaves_no_trail() {
        let mut trail = line(3_000.0, 20);
        let last = trail.last().unwrap();
        for i in 1..20 {
            trail.push(last.x, 0.0, last.t + i as f64 * FRAME, WINDOW);
        }
        assert!(trail.is_still());
        assert!(stamps(&trail, FRAME).is_empty());
    }

    #[test]
    fn stamp_count_stays_in_the_buffer() {
        let mut trail = Trail::default();
        for i in 0..200 {
            let t = i as f64 * FRAME;
            trail.push(if i % 2 == 0 { 0.0 } else { 390.0 }, 0.0, t, 1.0);
        }
        let mut out = Vec::new();
        trail.stamps(1.0, FRAME, 12.0, &mut out);
        assert!(out.len() <= MAX_STAMPS);
    }
}
