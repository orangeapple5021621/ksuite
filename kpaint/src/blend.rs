//! Colours, and how one layer lies on another.

use crate::area::{self, Area};
use crate::plane::Plane;

pub fn split(p: u32) -> [u32; 4] {
    [p & 255, p >> 8 & 255, p >> 16 & 255, p >> 24]
}

pub fn join([b, g, r, a]: [u32; 4]) -> u32 {
    a << 24 | r << 16 | g << 8 | b
}

/// `x / 255`, rounded, for products of two bytes.
pub const fn part(x: u32) -> u32 {
    (x + 128 + (x + 128 >> 8)) >> 8
}

/// Every channel times `by` of 255.
pub fn scale(p: u32, by: u32) -> u32 {
    let (even, odd) = ((p & 0x00FF_00FF) * by + 0x0080_0080, (p >> 8 & 0x00FF_00FF) * by + 0x0080_0080);
    let (even, odd) = (even + (even >> 8 & 0x00FF_00FF), odd + (odd >> 8 & 0x00FF_00FF));
    even >> 8 & 0x00FF_00FF | odd & 0xFF00_FF00
}

/// Multiplied with its alpha, the way pictures are laid over each other and shown.
pub fn wet(p: u32) -> u32 {
    let a = p >> 24;
    scale(p | 0xFF00_0000, a)
}

/// Divided by its alpha again.
pub fn dry(p: u32) -> u32 {
    let a = p >> 24;
    match a {
        255 | 0 => p,
        _ => {
            let up = |c: u32| ((c * 255 + a / 2) / a).min(255);
            let [b, g, r, _] = split(p);
            join([up(b), up(g), up(r), a])
        }
    }
}

/// `over` on top of `under`; neither is multiplied with its alpha.
pub fn lay(under: u32, over: u32) -> u32 {
    match (over >> 24, under >> 24) {
        (255, _) | (_, 0) => over,
        (0, _) => under,
        _ => dry(wet(over) + scale(wet(under), 255 - (over >> 24))),
    }
}

/// From `a` to `b`, by `at` of 255. Colours count as much as they can be seen.
pub fn mix(a: u32, b: u32, at: u32) -> u32 {
    match at {
        0 => a,
        255 => b,
        _ if (a & b) >> 24 == 255 => scale(a, 255 - at) + scale(b, at),
        _ => dry(scale(wet(a), 255 - at) + scale(wet(b), at)),
    }
}

/// How bright a colour is, up to 255.
pub fn light(p: u32) -> f32 {
    let [b, g, r, _] = split(p);
    r as f32 * 0.299 + g as f32 * 0.587 + b as f32 * 0.114
}

/// Hue up to 6, saturation and value up to 1.
pub fn to_hsv(p: u32) -> [f32; 3] {
    let [b, g, r, _] = split(p).map(|c| c as f32 / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let range = most - least;
    let hue = if range <= 0.0 {
        0.0
    } else if most == r {
        ((g - b) / range).rem_euclid(6.0)
    } else if most == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    [hue, if most > 0.0 { range / most } else { 0.0 }, most]
}

pub fn from_hsv([h, s, v]: [f32; 3]) -> u32 {
    let channel = |n: f32| {
        let k = (n + h).rem_euclid(6.0);
        let value = v - v * s * k.min(4.0 - k).clamp(0.0, 1.0);
        (value * 255.0 + 0.5) as u32
    };
    join([channel(1.0), channel(3.0), channel(5.0), 255])
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Darken,
    Burn,
    Screen,
    Lighten,
    Dodge,
    Add,
    Overlay,
    SoftLight,
    HardLight,
    Reflect,
    Glow,
    Difference,
    Negation,
    Exclusion,
    Xor,
    Hue,
    Saturation,
    Colour,
    Luminosity,
}

use Blend::*;

impl Blend {
    /// With the names that people see and those in OpenRaster files.
    pub const ALL: [(Self, &str, &str); 21] = [
        (Normal, "Normal", "svg:src-over"),
        (Multiply, "Multiply", "svg:multiply"),
        (Darken, "Darken", "svg:darken"),
        (Burn, "Color burn", "svg:color-burn"),
        (Screen, "Screen", "svg:screen"),
        (Lighten, "Lighten", "svg:lighten"),
        (Dodge, "Color dodge", "svg:color-dodge"),
        (Add, "Add", "svg:plus"),
        (Overlay, "Overlay", "svg:overlay"),
        (SoftLight, "Soft light", "svg:soft-light"),
        (HardLight, "Hard light", "svg:hard-light"),
        (Reflect, "Reflect", "ksuite:reflect"),
        (Glow, "Glow", "ksuite:glow"),
        (Difference, "Difference", "svg:difference"),
        (Negation, "Negation", "ksuite:negation"),
        (Exclusion, "Exclusion", "svg:exclusion"),
        (Xor, "Xor", "ksuite:xor"),
        (Hue, "Hue", "svg:hue"),
        (Saturation, "Saturation", "svg:saturation"),
        (Colour, "Color", "svg:color"),
        (Luminosity, "Luminosity", "svg:luminosity"),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    /// One channel of the lower and the upper colour together.
    fn channel(self, under: u32, over: u32) -> u32 {
        let (a, b) = (under, over);
        match self {
            Multiply => part(a * b),
            Darken => a.min(b),
            Burn if a == 255 => 255,
            Burn if b == 0 => 0,
            Burn => 255 - ((255 - a) * 255 / b).min(255),
            Screen => a + b - part(a * b),
            Lighten => a.max(b),
            Dodge if a == 0 => 0,
            Dodge if b == 255 => 255,
            Dodge => (a * 255 / (255 - b)).min(255),
            Add => (a + b).min(255),
            Overlay => HardLight.channel(b, a),
            HardLight if b < 128 => part(2 * a * b),
            HardLight => 255 - part(2 * (255 - a) * (255 - b)),
            SoftLight => {
                let (a, b) = (a as f32 / 255.0, b as f32 / 255.0);
                let bend = if a <= 0.25 { ((16.0 * a - 12.0) * a + 4.0) * a } else { a.sqrt() };
                let value = if b <= 0.5 { a - (1.0 - 2.0 * b) * a * (1.0 - a) } else { a + (2.0 * b - 1.0) * (bend - a) };
                (value * 255.0 + 0.5) as u32
            }
            Reflect if b == 255 => 255,
            Reflect => (a * a / (255 - b)).min(255),
            Glow => Reflect.channel(b, a),
            Difference => a.abs_diff(b),
            Negation => 255 - 255u32.abs_diff(a + b),
            Exclusion => a + b - 2 * part(a * b),
            Xor => a ^ b,
            _ => b,
        }
    }

    /// The colour of both together, where both are fully there.
    fn together(self, under: u32, over: u32) -> u32 {
        let (u, o) = (split(under), split(over));
        match self {
            Hue => with_light(with_range(o, range(u)), under),
            Saturation => with_light(with_range(u, range(o)), under),
            Colour => with_light(o.map(|c| c as f32), under),
            Luminosity => with_light(u.map(|c| c as f32), over),
            _ => join([self.channel(u[0], o[0]), self.channel(u[1], o[1]), self.channel(u[2], o[2]), 255]),
        }
    }

    /// Lays `over` on `under`, of which the lower one is multiplied with its alpha. `strength` is up to 255.
    pub fn onto(self, under: u32, over: u32, strength: u32) -> u32 {
        let (seen, below) = (part((over >> 24) * strength), under >> 24);
        if seen == 0 {
            return under;
        }
        let over = if self == Normal || below == 0 {
            over
        } else {
            // Only as far as there is something below to work with.
            scale(over | 0xFF00_0000, 255 - below) + scale(self.together(dry(under), over), below)
        };
        scale(over | 0xFF00_0000, seen) + scale(under, 255 - seen)
    }
}

fn range([b, g, r, _]: [u32; 4]) -> f32 {
    (r.max(g).max(b) - r.min(g).min(b)) as f32
}

fn with_range(c: [u32; 4], wanted: f32) -> [f32; 4] {
    let (least, own) = (c[0].min(c[1]).min(c[2]) as f32, range(c));
    c.map(|c| if own > 0.0 { (c as f32 - least) * wanted / own } else { 0.0 })
}

/// A colour made as bright as `like`.
fn with_light([b, g, r, _]: [f32; 4], like: u32) -> u32 {
    let bright = |[b, g, r]: [f32; 3]| r * 0.299 + g * 0.587 + b * 0.114;
    let more = light(like) - bright([b, g, r]);
    let mut c = [b + more, g + more, r + more];
    let middle = bright(c);
    let (least, most) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if least < 0.0 {
        c = c.map(|c| middle + (c - middle) * middle / (middle - least));
    }
    if most > 255.0 {
        c = c.map(|c| middle + (c - middle) * (255.0 - middle) / (most - middle));
    }
    let [b, g, r] = c.map(|c| (c.clamp(0.0, 255.0) + 0.5) as u32);
    join([b, g, r, 255])
}

/// A row of a layer onto what is below it.
fn add_row(under: &mut [u32], over: &[u32], how: Blend, strength: u32) {
    match how {
        Normal if strength == 255 => under.iter_mut().zip(over).for_each(|(u, o)| *u = scale(o | 0xFF00_0000, o >> 24) + scale(*u, 255 - (o >> 24))),
        Normal => under.iter_mut().zip(over).for_each(|(u, o)| {
            let seen = part((o >> 24) * strength);
            *u = scale(o | 0xFF00_0000, seen) + scale(*u, 255 - seen);
        }),
        _ => under.iter_mut().zip(over).for_each(|(u, o)| *u = how.onto(*u, *o, strength)),
    }
}

/// A layer as far as it matters for how it looks.
pub struct Sheet<'a> {
    pub plane: &'a Plane,
    pub how: Blend,
    pub strength: u8,
}

/// Lays all sheets over each other, for `area` of a picture that is `wide` pixels wide. The result is multiplied
/// with its alpha.
pub fn compose(sheets: &[Sheet], area: Area, out: &mut [u32], wide: usize) {
    if area.is_empty() {
        return;
    }
    let lines = &mut out[area.y0 as usize * wide..area.y1 as usize * wide];
    area::rows(lines, wide, |at, line| {
        let y = area.y0 as usize + at;
        line[area.columns()].fill(0);
        for sheet in sheets.iter().filter(|sheet| sheet.strength > 0) {
            sheet.plane.row(y, area.x0 as usize, area.x1 as usize, |x0, x1, px| {
                if let Some(px) = px {
                    add_row(&mut line[x0..x1], px, sheet.how, sheet.strength as u32);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_being_laid_over_each_other() {
        assert!((0..=255 * 255).all(|x| part(x) == (x as f64 / 255.0).round() as u32));
        assert_eq!(lay(0xFFFF_FFFF, 0x80FF_0000), 0xFFFF_7F7F);
        assert_eq!(lay(0, 0x40AB_CDEF), 0x40AB_CDEF);
        assert_eq!(mix(0xFF00_0000, 0xFFFF_FFFF, 128), 0xFF80_8080);
        // What is transparent has no colour that could shine through.
        assert_eq!(mix(0x00FF_0000, 0xFF00_00FF, 128) & 0xFFFFFF, 0x0000FF);
        for p in [0xFF12_3456, 0x80FF_8000, 0x01FF_FFFF] {
            assert!(split(dry(wet(p))).iter().zip(split(p)).all(|(a, b)| a.abs_diff(b) <= 1 || p >> 24 < 8), "{p:x}");
        }
    }

    #[test]
    fn hues_go_there_and_back() {
        for p in [0xFFFF_0000, 0xFF00_FF00, 0xFF12_3456, 0xFFFF_7A1A, 0xFF80_8080, 0xFF00_0000, 0xFFFF_00FE] {
            assert_eq!(from_hsv(to_hsv(p)), p, "{p:x}");
        }
        assert_eq!(to_hsv(0xFF00_FF00), [2.0, 1.0, 1.0]);
    }

    #[test]
    fn every_way_to_blend_keeps_what_it_should() {
        for (at, (how, name, _)) in Blend::ALL.iter().enumerate() {
            assert_eq!(*how as usize, at, "{name}");
            for under in [0xFF00_0000, 0xFFFF_FFFF, 0xFF40_80C0, 0x8040_2010, 0] {
                for over in [0xFF00_0000, 0xFFFF_FFFF, 0xFFC0_3010, 0x4020_6080] {
                    let out = how.onto(under, over, 255);
                    let a = out >> 24;
                    assert!(split(out)[..3].iter().all(|c| *c <= a), "{name} {under:x} {over:x} {out:x}");
                    assert_eq!(how.onto(under, over, 0), under);
                }
                assert_eq!(how.onto(0, 0xFF12_3456, 255), 0xFF12_3456, "{name} on nothing is the colour itself");
            }
        }
        assert_eq!(Multiply.onto(0xFF80_8080, 0xFF80_8080, 255), 0xFF40_4040);
        assert_eq!(Screen.onto(0xFF00_0000, 0xFF12_3456, 255), 0xFF12_3456);
        assert_eq!(Difference.onto(0xFFFF_FFFF, 0xFFFF_FFFF, 255), 0xFF00_0000);
        assert_eq!(Colour.onto(0xFF80_8080, 0xFF00_0000, 255), 0xFF80_8080);
    }

    #[test]
    fn layers_are_composed() {
        let below = Plane::filled(300, 200, 0xFFFF_FFFF);
        let mut above = Plane::new(300, 200);
        above.edit(Area::new(100, 50, 200, 100), |_, _, row| row.fill(0xFF00_00FF));
        let mut out = vec![0; 300 * 200];
        let sheets = [Sheet { plane: &below, how: Normal, strength: 255 }, Sheet { plane: &above, how: Normal, strength: 128 }];
        compose(&sheets, Area::of(300, 200), &mut out, 300);
        assert_eq!((out[0], out[60 * 300 + 150]), (0xFFFF_FFFF, 0xFF7F_7FFF));
    }
}
