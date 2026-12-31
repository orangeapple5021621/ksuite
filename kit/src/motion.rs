//! Damped springs, the motion macOS uses for almost everything.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Clone, Copy, Default)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub to: f32,
}

impl Spring {
    pub const fn at(x: f32) -> Self {
        Self { x, v: 0.0, to: x }
    }

    /// `response` is roughly the seconds one swing takes; `damping` 1 never overshoots.
    /// Returns true while still moving.
    pub fn step(&mut self, dt: f32, response: f32, damping: f32) -> bool {
        let omega = std::f32::consts::TAU / response;
        let steps = (dt * 480.0).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as u32 {
            self.v += (omega * omega * (self.to - self.x) - 2.0 * damping * omega * self.v) * h;
            self.x += self.v * h;
        }
        // Far from zero the numbers get coarser, and tiny steps would round to nothing forever.
        let coarse = (self.to.abs() / 1000.0).max(1.0);
        let moving = (self.to - self.x).abs() > 0.002 * coarse || self.v.abs() > 0.02 * coarse;
        if !moving {
            (self.x, self.v) = (self.to, 0.0);
        }
        moving
    }

    pub fn jump(&mut self, x: f32) {
        *self = Self::at(x);
    }
}

/// A highlight that stretches as it moves: the edge that leads hurries and the other one follows.
#[derive(Clone, Copy, Default)]
pub struct Stretch {
    pub low: Spring,
    pub high: Spring,
    forwards: bool,
    near: bool,
}

impl Stretch {
    pub fn jump(&mut self, low: f32, high: f32) {
        (self.low, self.high) = (Spring::at(low), Spring::at(high));
    }

    pub fn go(&mut self, low: f32, high: f32) {
        let way = low - self.low.to;
        if way != 0.0 {
            // Over a long way the stretched shape would cover everything in between.
            (self.forwards, self.near) = (way > 0.0, way.abs() < (high - low) * 2.7);
        }
        (self.low.to, self.high.to) = (low, high);
    }

    pub fn step(&mut self, dt: f32) -> bool {
        const LEADS: f32 = 0.17;
        const FOLLOWS: f32 = 0.26;
        let (low, high) = match (self.near, self.forwards) {
            (false, _) => (0.24, 0.24),
            (true, true) => (FOLLOWS, LEADS),
            (true, false) => (LEADS, FOLLOWS),
        };
        self.low.step(dt, low, 0.86) | self.high.step(dt, high, 0.86)
    }
}

/// Scrolling that gives a little at both ends and springs back.
#[derive(Clone, Copy, Default)]
pub struct Scroll {
    at: Spring,
    give: Spring,
}

impl Scroll {
    /// How far down the view is; a little outside its range while it bounces.
    pub fn x(&self) -> f32 {
        self.at.x + self.give.x
    }

    pub fn goal(&self) -> f32 {
        self.at.to
    }

    pub fn go(&mut self, to: f32) {
        self.at.to = to;
    }

    /// Is there at once.
    pub fn arrive(&mut self) {
        self.at.jump(self.at.to);
    }

    /// Turning the wheel. What goes past the end, `most`, becomes a push against it.
    pub fn wheel(&mut self, by: f32, most: f32) {
        const GIVES: f32 = 56.0;
        let to = (self.at.to + by).clamp(0.0, most);
        let over = self.at.to + by - to;
        self.at.to = to;
        if most > 0.0 {
            let left = (1.0 - self.give.x.abs() / GIVES).max(0.0);
            self.give.v += over.clamp(-120.0, 120.0) * 12.0 * left;
        }
    }

    pub fn step(&mut self, dt: f32, most: f32) -> bool {
        self.at.to = self.at.to.clamp(0.0, most);
        self.at.step(dt, 0.22, 1.0) | self.give.step(dt, 0.38, 1.0)
    }

    /// Whether the end came closer than where the view is going. Then it has to move although nobody turned the wheel, or
    /// everything would slip away under the pointer later.
    pub fn is_past(&self, most: f32) -> bool {
        self.at.to > most
    }
}

/// Where something in a list is drawn: its middle and its size.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub side: f32,
}

/// How much there is at first of things that are too far away to glide.
const FAINT: f32 = 0.4;

/// Lets the things in a list glide to their new places when the list changes.
/// Between `step` and `moving`, `place` says where to draw each one.
#[derive(Default)]
pub struct Shuffle {
    /// Where each thing was last drawn, and how much of it was there.
    seen: HashMap<u64, (Spot, f32)>,
    from: HashMap<u64, (Spot, f32)>,
    way: Spring,
    reach: Option<f32>,
    fresh: bool,
    stirred: bool,
}

impl Shuffle {
    /// The list is about to change. `down` is how far everything was moved meanwhile.
    pub fn begin(&mut self, down: f32) {
        if self.seen.is_empty() {
            return;
        }
        self.from = std::mem::take(&mut self.seen);
        self.from.values_mut().for_each(|(spot, _)| spot.y += down);
        self.reach = None;
        self.way = Spring { x: 0.0, v: 0.0, to: 1.0 };
        (self.fresh, self.stirred) = (true, false);
    }

    /// The same, but things that end up further away than `reach` don't cross the others on
    /// their way: they are in their new places at once, faint at first.
    pub fn begin_within(&mut self, reach: f32) {
        self.begin(0.0);
        self.reach = Some(reach);
    }

    /// The same thing goes by another name now.
    pub fn rename(&mut self, old: &impl Hash, new: &impl Hash) {
        if let Some(spot) = self.from.remove(&number(old)) {
            self.from.insert(number(new), spot);
        }
    }

    /// Another list takes its place, so nothing glides.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// Where `key` was before the list changed, and how far everything is on its way, 0 to 1.
    pub fn before(&self, key: &impl Hash) -> Option<(Spot, f32)> {
        self.from.get(&number(key)).map(|(spot, _)| (*spot, self.way.x))
    }

    pub fn step(&mut self, dt: f32) {
        self.seen.clear();
        if !self.from.is_empty() && !self.fresh {
            self.way.step(dt, 0.36, 0.88);
        }
    }

    /// Where to draw `key`, whose place is `home`, and how much of it is there: newcomers fade in.
    pub fn place(&mut self, key: &impl Hash, home: Spot) -> (Spot, f32) {
        let key = number(key);
        let (from, there) = match self.from.get(&key) {
            _ if self.from.is_empty() => (home, 1.0),
            Some((from, there)) => {
                let way = (from.x - home.x).abs() + (from.y - home.y).abs();
                self.stirred |= way + (from.side - home.side).abs() > 0.5 || *there < 1.0;
                if self.reach.is_some_and(|reach| way > reach) { (home, there.min(FAINT)) } else { (*from, *there) }
            }
            None => {
                self.stirred = true;
                (home, 0.0)
            }
        };
        let mix = |from: f32, to: f32| from + (to - from) * self.way.x;
        let now = Spot { x: mix(from.x, home.x), y: mix(from.y, home.y), side: mix(from.side, home.side) };
        let there = mix(there, 1.0).clamp(0.0, 1.0);
        self.seen.insert(key, (now, there));
        (now, there)
    }

    /// Ends the frame. True while something is still on its way.
    pub fn moving(&mut self) -> bool {
        let still = self.fresh && !self.stirred && self.from.len() == self.seen.len();
        self.fresh = false;
        if still || self.way.x == self.way.to {
            self.from.clear();
        }
        !self.from.is_empty()
    }
}

fn number(key: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

/// The Dock's hover: things swell near the cursor and push their neighbours aside.
#[derive(Clone, Copy, Default)]
pub struct Magnet {
    pub x: Spring,
    pub y: Spring,
    pub near: Spring,
}

/// What the cursor does to one thing: how much closer it is (0 to 1) and where it is pushed.
#[derive(Clone, Copy, Default)]
pub struct Pull {
    pub strength: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Magnet {
    pub fn follow(&mut self, x: f32, y: f32, on: bool) {
        // Coming in from outside, start at the cursor instead of sweeping across.
        if self.near.to == 0.0 && self.near.x < 0.05 {
            (self.x, self.y) = (Spring::at(x), Spring::at(y));
        }
        (self.x.to, self.y.to) = (x, y);
        self.near.to = on as u8 as f32;
    }

    pub fn release(&mut self) {
        self.near.to = 0.0;
    }

    pub fn step(&mut self, dt: f32, damping: f32) -> bool {
        self.x.step(dt, 0.10, 1.0) | self.y.step(dt, 0.10, 1.0) | self.near.step(dt, 0.26, damping)
    }

    /// Effect on something at `x`, `y`; `push` is the furthest a neighbour moves.
    pub fn pull(&self, x: f32, y: f32, reach: f32, push: f32) -> Pull {
        let (dx, dy) = (x - self.x.x, y - self.y.x);
        let distance = dx.hypot(dy);
        if distance >= reach || self.near.x.abs() < 0.001 {
            return Pull::default();
        }
        let turn = std::f32::consts::PI * distance / reach;
        let shove = push * self.near.x * turn.sin() / distance.max(1.0);
        Pull { strength: self.near.x * (0.5 + 0.5 * turn.cos()), dx: dx * shove, dy: dy * shove }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnet_is_strongest_at_the_cursor_and_pushes_outwards() {
        let mut m = Magnet::default();
        m.follow(100.0, 20.0, true);
        while m.step(1.0 / 180.0, 0.85) {}
        assert!((m.pull(100.0, 20.0, 130.0, 8.0).strength - 1.0).abs() < 0.01);
        let (left, right) = (m.pull(60.0, 20.0, 130.0, 8.0), m.pull(140.0, 20.0, 130.0, 8.0));
        assert!(left.dx < -1.0 && right.dx > 1.0 && (left.strength - right.strength).abs() < 0.001);
        assert_eq!(m.pull(240.0, 20.0, 130.0, 8.0).strength, 0.0);
    }

    #[test]
    fn a_highlight_stretches_towards_its_goal() {
        let mut s = Stretch::default();
        s.jump(0.0, 40.0);
        s.go(50.0, 90.0);
        s.step(0.05);
        assert!(s.high.x - s.low.x > 45.0);
        while s.step(1.0 / 180.0) {}
        assert_eq!((s.low.x, s.high.x), (50.0, 90.0));
    }

    #[test]
    fn a_shorter_list_is_noticed() {
        let mut s = Scroll::default();
        s.wheel(300.0, 500.0);
        assert!(!s.is_past(300.0) && s.is_past(240.0));
        s.step(1.0 / 180.0, 240.0);
        assert!(!s.is_past(240.0));
    }

    #[test]
    fn scrolling_past_the_end_gives_and_comes_back() {
        let mut s = Scroll::default();
        s.wheel(300.0, 500.0);
        while s.step(1.0 / 180.0, 500.0) {}
        assert_eq!(s.x(), 300.0);
        let mut furthest = 0.0f32;
        for _ in 0..12 {
            s.wheel(120.0, 500.0);
            (0..6).for_each(|_| _ = s.step(1.0 / 180.0, 500.0));
            furthest = furthest.max(s.x());
        }
        assert!(furthest > 510.0 && furthest < 580.0, "gave until {furthest}");
        while s.step(1.0 / 180.0, 500.0) {}
        assert_eq!(s.x(), 500.0);
        s.wheel(-9999.0, 0.0);
        while s.step(1.0 / 180.0, 0.0) {}
        assert_eq!(s.x(), 0.0);
    }

    #[test]
    fn things_glide_to_their_new_places() {
        let row = |i: usize| Spot { x: 0.0, y: i as f32 * 40.0, side: 20.0 };
        let mut s = Shuffle::default();
        let mut draw = |order: &[&str], begin: bool| {
            if begin {
                s.begin(0.0);
            }
            s.step(1.0 / 60.0);
            let spots: Vec<(f32, f32)> = order.iter().enumerate().map(|(i, key)| s.place(key, row(i))).map(|(spot, there)| (spot.y, there)).collect();
            (spots, s.moving())
        };
        assert_eq!(draw(&["a", "b", "c"], true), (vec![(0.0, 1.0), (40.0, 1.0), (80.0, 1.0)], false), "a new list stands still");
        assert!(!draw(&["a", "b", "c"], true).1, "the same order again moves nothing");
        assert_eq!(draw(&["c", "a", "new"], true), (vec![(80.0, 1.0), (0.0, 1.0), (80.0, 0.0)], true));
        let mut last = vec![];
        for frame in 0.. {
            let (spots, moving) = draw(&["c", "a", "new"], false);
            last = spots;
            if !moving {
                assert!(frame > 8);
                break;
            }
        }
        assert_eq!(last, [(0.0, 1.0), (40.0, 1.0), (80.0, 1.0)]);
    }

    #[test]
    fn settles_on_the_target_and_stops() {
        let mut s = Spring { x: 0.0, v: 0.0, to: 1.0 };
        let mut frames = 0;
        while s.step(1.0 / 180.0, 0.3, 0.8) {
            frames += 1;
            assert!(frames < 400 && s.x < 1.1);
        }
        assert_eq!(s.x, 1.0);
    }

    #[test]
    fn stops_however_far_it_travels() {
        for to in [1.0, 900.0, 2345.6, 48_000.0, 2e6] {
            for hertz in [60.0, 144.0, 180.0, 240.0] {
                let mut s = Spring { x: 0.0, v: 0.0, to };
                assert!((0..2000).any(|_| !s.step(1.0 / hertz, 0.22, 1.0)), "still moving to {to} at {hertz} Hz");
            }
        }
    }

    #[test]
    fn survives_a_long_stall() {
        let mut s = Spring { x: 0.0, v: 0.0, to: 1.0 };
        s.step(0.5, 0.15, 0.7);
        assert!(s.x.is_finite() && s.x.abs() < 2.0);
    }

    #[test]
    fn only_short_ways_are_glided() {
        let (home, near, far) = (Spot::default(), Spot { x: 90.0, ..Spot::default() }, Spot { x: 900.0, ..Spot::default() });
        let mut shuffle = Shuffle::default();
        for key in [1, 2] {
            assert_eq!(shuffle.place(&key, home), (home, 1.0));
        }
        shuffle.begin_within(100.0);
        shuffle.step(0.01);
        assert_eq!(shuffle.place(&1, near), (home, 1.0));
        assert_eq!(shuffle.place(&2, far), (far, FAINT));
        for _ in 0..200 {
            shuffle.moving();
            shuffle.step(0.01);
            shuffle.place(&1, near);
            shuffle.place(&2, far);
        }
        assert!(!shuffle.moving());
        assert_eq!((shuffle.place(&1, near), shuffle.place(&2, far)), ((near, 1.0), (far, 1.0)));
    }
}
