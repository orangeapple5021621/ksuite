//! Colours that change from one place to another.

use crate::path::Point;
use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Form {
    #[default]
    Linear,
    Mirrored,
    Diamond,
    Radial,
    Conical,
    Spiral,
}

impl Form {
    pub const ALL: [(Self, &str); 6] =
        [(Self::Linear, "Linear"), (Self::Mirrored, "Mirrored"), (Self::Diamond, "Diamond"), (Self::Radial, "Radial"), (Self::Conical, "Conical"), (Self::Spiral, "Spiral")];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Beyond {
    #[default]
    Stay,
    Repeat,
    Mirror,
}

impl Beyond {
    pub const ALL: [(Self, &str); 3] = [(Self::Stay, "Stay"), (Self::Repeat, "Repeat"), (Self::Mirror, "Back and forth")];
}

/// How far the colours have changed at a place, up to 1, for a gradient from `a` to `b`.
pub fn at(form: Form, beyond: Beyond, a: Point, b: Point, (x, y): Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = (dx * dx + dy * dy).max(1e-6);
    let (px, py) = (x - a.0, y - a.1);
    let along = (px * dx + py * dy) / long;
    let beside = (px * dy - py * dx) / long;
    let turn = || ((py.atan2(px) - dy.atan2(dx)) / TAU).rem_euclid(1.0);
    let t = match form {
        Form::Linear => along,
        Form::Mirrored => along.abs(),
        Form::Diamond => along.abs().max(beside.abs()),
        Form::Radial => ((px * px + py * py) / long).sqrt(),
        Form::Conical => 1.0 - (turn() * 2.0 - 1.0).abs(),
        Form::Spiral => ((px * px + py * py) / long).sqrt() - turn(),
    };
    match beyond {
        Beyond::Stay => t.clamp(0.0, 1.0),
        Beyond::Repeat => t.rem_euclid(1.0),
        Beyond::Mirror => 1.0 - (t.rem_euclid(2.0) - 1.0).abs(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradients_begin_and_end_where_they_are_told() {
        let (a, b) = ((10.0, 10.0), (110.0, 10.0));
        let middle = |form| at(form, Beyond::Stay, a, b, (60.0, 10.0));
        assert_eq!([Form::Linear, Form::Mirrored, Form::Diamond, Form::Radial].map(middle), [0.5; 4]);
        assert_eq!(at(Form::Linear, Beyond::Stay, a, b, (-50.0, 90.0)), 0.0);
        assert_eq!(at(Form::Mirrored, Beyond::Stay, a, b, (-40.0, 90.0)), 0.5);
        assert!((at(Form::Conical, Beyond::Stay, a, b, (-40.0, 10.0)) - 1.0).abs() < 1e-5);
        assert_eq!(at(Form::Linear, Beyond::Repeat, a, b, (135.0, 10.0)), 0.25);
        assert_eq!(at(Form::Linear, Beyond::Mirror, a, b, (135.0, 10.0)), 0.75);
        assert_eq!(at(Form::Radial, Beyond::Stay, a, b, (10.0, 60.0)), 0.5);
        for (form, _) in Form::ALL {
            for (beyond, _) in Beyond::ALL {
                assert!((-40..160).all(|x| (0.0..=1.0).contains(&at(form, beyond, a, b, (x as f32, 33.0)))), "{form:?} {beyond:?}");
                assert!((0.0..=1.0).contains(&at(form, beyond, a, a, (3.0, 4.0))));
            }
        }
    }
}
