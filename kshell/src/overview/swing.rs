//! Motion that is known in advance, so the graphics card can play it without any program running along.

use std::time::Instant;

/// A spring on its way from where it was to where it should be.
#[derive(Clone, Copy, Debug)]
pub struct Swing {
    from: f32,
    speed: f32,
    pub to: f32,
    start: Instant,
    feel: Feel,
}

/// Roughly the seconds one swing takes, and how much it holds back: close to 1 it hardly overshoots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel(pub f32, pub f32);

impl Swing {
    pub fn at(x: f32) -> Self {
        Self { from: x, speed: 0.0, to: x, start: Instant::now(), feel: Feel(0.3, 0.9) }
    }

    /// Turns towards `to` without a jolt, whatever it is doing at that moment.
    pub fn go(&mut self, to: f32, feel: Feel, now: Instant) {
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        let (from, speed) = (self.after(t), (self.after(t + 0.001) - self.after(t)) / 0.001);
        *self = Self { from, speed, to, start: now, feel };
    }

    /// Where it is so many seconds after it has turned.
    pub fn after(&self, t: f32) -> f32 {
        let Feel(response, damping) = self.feel;
        let pull = std::f32::consts::TAU / response.max(0.001);
        let (slow, turn) = (damping * pull, pull * (1.0 - damping * damping).max(1e-4).sqrt());
        let far = self.from - self.to;
        self.to + (-slow * t).exp() * (far * (turn * t).cos() + (self.speed + slow * far) / turn * (turn * t).sin())
    }

    /// The seconds until nobody can see it move any more.
    pub fn long(&self) -> f32 {
        let Feel(response, damping) = self.feel;
        let far = (self.from - self.to).abs() + self.speed.abs() * response;
        if far < 1e-6 { 0.0 } else { (far * 500.0).max(1.0).ln().max(1.0) * response / (std::f32::consts::TAU * damping) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn it_arrives_and_turns_around_without_a_jolt() {
        let start = Instant::now();
        let mut swing = Swing { start, ..Swing::at(100.0) };
        swing.go(500.0, Feel(0.36, 0.86), start);
        assert_eq!(swing.after(0.0), 100.0);
        assert!((swing.after(swing.long()) - 500.0).abs() < 0.1, "{} after {} s", swing.after(swing.long()), swing.long());
        assert!(swing.long() < 1.0);
        let most = (0..100).map(|i| swing.after(i as f32 / 100.0)).fold(0.0, f32::max);
        assert!(most > 500.0 && most < 512.0, "overshoots to {most}");

        let (middle, step) = (0.08, 0.001);
        let before = (swing.after(middle), (swing.after(middle) - swing.after(middle - step)) / step);
        swing.go(100.0, Feel(0.3, 0.9), start + Duration::from_secs_f32(middle));
        let after = (swing.after(0.0), (swing.after(step) - swing.after(0.0)) / step);
        assert!((before.0 - after.0).abs() < 0.1 && (before.1 - after.1).abs() < before.1.abs() * 0.06, "{before:?} {after:?}");
        assert_eq!(Swing::at(5.0).long(), 0.0);
    }
}
