//! The settings of the tools as the option row shows them, and how everything is remembered.

use crate::blend::Blend;
use crate::editor::{Fix, Inside, Options, Tool};
use crate::gradient::{Beyond, Form};
use crate::mask::Join;
use crate::path::{Dash, End};
use crate::shapes;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Set {
    Size,
    Hard,
    Smooth,
    How,
    Join,
    Fix,
    FixW,
    FixH,
    Tolerance,
    Joined,
    AllLayers,
    Form,
    Beyond,
    Fade,
    Shape,
    Inside,
    Radius,
    Dash,
    EndA,
    EndB,
    Family,
    Letter,
    Bold,
    Italic,
    Under,
    Strike,
    Side,
    Apart,
    Lines,
    Look,
}

pub enum Kind {
    /// From, to, unit, and how many digits after the point.
    Number(f32, f32, &'static str, usize),
    Switch,
    /// A list that opens.
    List(Vec<&'static str>),
    /// Signs beside each other.
    Row(&'static [(&'static str, &'static str)]),
    Font,
}

use Set::*;

pub fn of(tool: Tool, o: &Options) -> Vec<Set> {
    let mut all = match tool {
        Tool::Rect => vec![Join, Fix, FixW, FixH],
        Tool::Ellipse => vec![Join, Fix, FixW, FixH, Smooth],
        Tool::Lasso => vec![Join, Smooth],
        Tool::Wand => vec![Join, Tolerance, Joined, AllLayers, Smooth],
        Tool::Move => vec![Smooth],
        Tool::Fill => vec![Tolerance, Joined, AllLayers, Smooth, How],
        Tool::Gradient => vec![Form, Beyond, Fade, How],
        Tool::Brush => vec![Size, Hard, Smooth, How],
        Tool::Eraser => vec![Size, Hard, Smooth],
        Tool::Pencil => vec![Size, How],
        Tool::Pick => vec![Look, AllLayers],
        Tool::Clone => vec![Size, Hard, Smooth, AllLayers, How],
        Tool::Recolour => vec![Size, Hard, Tolerance, Smooth],
        Tool::Text => vec![Family, Letter, Bold, Italic, Under, Strike, Side, Apart, Lines, Smooth],
        Tool::Line => vec![Size, Dash, EndA, EndB, Smooth, How],
        Tool::Shape => vec![Shape, Inside, Size, Dash, Radius, Smooth, How],
        Tool::MoveMask | Tool::Zoom | Tool::Hand => vec![],
    };
    all.retain(|set| match set {
        FixW | FixH => o.fix != Fix::Free,
        Radius => o.shape == 1,
        Size | Dash if tool == Tool::Shape => o.inside != Inside::Filled,
        _ => true,
    });
    all
}

fn index<T: PartialEq + Copy>(all: impl IntoIterator<Item = T>, own: T) -> f32 {
    all.into_iter().position(|one| one == own).unwrap_or(0) as f32
}

fn pick<T: Copy>(all: &[(T, &str)], at: f32) -> T {
    all[(at.max(0.0) as usize).min(all.len() - 1)].0
}

const FIXES: [(Fix, &str); 3] = [(Fix::Free, "Any size"), (Fix::Ratio, "Fixed ratio"), (Fix::Size, "Fixed size")];
const INSIDES: [(Inside, &str); 3] = [(Inside::Outline, "Outline"), (Inside::Filled, "Filled"), (Inside::Both, "Filled with outline")];
const LOOKS: [(i32, &str); 5] = [(1, "One pixel"), (3, "3 by 3"), (5, "5 by 5"), (11, "11 by 11"), (31, "31 by 31")];

impl Set {
    pub const ALL: [Self; 30] = [
        Size, Hard, Smooth, How, Join, Fix, FixW, FixH, Tolerance, Joined, AllLayers, Form, Beyond, Fade, Shape, Inside, Radius, Dash, EndA, EndB, Family, Letter, Bold, Italic, Under, Strike, Side, Apart, Lines, Look,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Size => "Size",
            Hard => "Hardness",
            Smooth => "Smooth edges",
            How => "Blend",
            Join => "Selection",
            Fix => "Size",
            FixW => "Width",
            FixH => "Height",
            Tolerance => "Tolerance",
            Joined => "Connected",
            AllLayers => "All layers",
            Form => "Form",
            Beyond => "Beyond",
            Fade => "To transparent",
            Shape => "Shape",
            Inside => "Inside",
            Radius => "Corners",
            Dash => "Line",
            EndA => "Start",
            EndB => "End",
            Family => "Font",
            Letter => "Size",
            Bold => "Bold",
            Italic => "Italic",
            Under => "Underline",
            Strike => "Strikethrough",
            Side => "Side",
            Apart => "Spacing",
            Lines => "Lines",
            Look => "Takes",
        }
    }

    /// A sign instead of the name, for what everybody knows.
    pub fn glyph(self) -> Option<&'static str> {
        Some(match self {
            Bold => "\u{E8DD}",
            Italic => "\u{E8DB}",
            Under => "\u{E8DC}",
            Strike => "\u{EDE0}",
            _ => return None,
        })
    }

    pub fn kind(self) -> Kind {
        let names = |all: &[&'static str]| Kind::List(all.to_vec());
        match self {
            Size => Kind::Number(1.0, 500.0, " px", 0),
            Hard | Tolerance => Kind::Number(0.0, 100.0, " %", 0),
            Radius => Kind::Number(0.0, 300.0, " px", 0),
            FixW | FixH => Kind::Number(1.0, 10_000.0, "", 0),
            Letter => Kind::Number(4.0, 800.0, " px", 0),
            Apart => Kind::Number(-20.0, 100.0, " %", 0),
            Lines => Kind::Number(0.5, 3.0, "×", 2),
            Smooth | Joined | AllLayers | Fade | Bold | Italic | Under | Strike => Kind::Switch,
            How => names(&Blend::ALL.map(|(_, name, _)| name)),
            Fix => names(&FIXES.map(|(_, name)| name)),
            Form => names(&Form::ALL.map(|(_, name)| name)),
            Beyond => names(&Beyond::ALL.map(|(_, name)| name)),
            Shape => Kind::List(shapes::ALL.iter().map(|shape| shape.name).collect()),
            Dash => names(&Dash::ALL.map(|(_, name)| name)),
            EndA | EndB => names(&End::ALL.map(|(_, name)| name)),
            Look => names(&LOOKS.map(|(_, name)| name)),
            Inside => Kind::List(INSIDES.map(|(_, name)| name).to_vec()),
            Join => Kind::Row(&[("\u{E739}", "Replace"), ("\u{E710}", "Add (Ctrl)"), ("\u{E738}", "Subtract (Alt)"), ("\u{E8CB}", "Only what is in both (Alt and right button)"), ("\u{E7A1}", "Invert (Ctrl and right button)")]),
            Side => Kind::Row(&[("\u{E8E4}", "Left"), ("\u{E8E3}", "Centered"), ("\u{E8E2}", "Right")]),
            Family => Kind::Font,
        }
    }
}

impl Options {
    pub fn get(&self, set: Set) -> f32 {
        let on = |is: bool| is as u8 as f32;
        match set {
            Size => self.size,
            Hard => self.hard * 100.0,
            Smooth => on(self.smooth),
            How => index(Blend::ALL.map(|all| all.0), self.how),
            Join => index(Join::ALL.map(|all| all.0), self.join),
            Fix => index(FIXES.map(|all| all.0), self.fix),
            FixW => self.fix_w,
            FixH => self.fix_h,
            Tolerance => self.tolerance,
            Joined => on(self.joined),
            AllLayers => on(self.all_layers),
            Form => index(Form::ALL.map(|all| all.0), self.form),
            Beyond => index(Beyond::ALL.map(|all| all.0), self.beyond),
            Fade => on(self.fade),
            Shape => self.shape as f32,
            Inside => index(INSIDES.map(|all| all.0), self.inside),
            Radius => self.radius,
            Dash => index(Dash::ALL.map(|all| all.0), self.dash),
            EndA => index(End::ALL.map(|all| all.0), self.ends[0]),
            EndB => index(End::ALL.map(|all| all.0), self.ends[1]),
            Family => 0.0,
            Letter => self.font.size,
            Bold => on(self.font.bold),
            Italic => on(self.font.italic),
            Under => on(self.font.under),
            Strike => on(self.font.strike),
            Side => self.font.side as f32,
            Apart => self.font.apart * 100.0,
            Lines => self.font.lines,
            Look => index(LOOKS.map(|all| all.0), self.look),
        }
    }

    pub fn put(&mut self, set: Set, to: f32) {
        let on = to > 0.5;
        match set {
            Size => self.size = to.clamp(1.0, 5000.0),
            Hard => self.hard = (to / 100.0).clamp(0.0, 1.0),
            Smooth => self.smooth = on,
            How => self.how = Blend::ALL[(to.max(0.0) as usize).min(Blend::ALL.len() - 1)].0,
            Join => self.join = pick(&Join::ALL, to),
            Fix => self.fix = pick(&FIXES, to),
            FixW => self.fix_w = to.clamp(1.0, 65_535.0),
            FixH => self.fix_h = to.clamp(1.0, 65_535.0),
            Tolerance => self.tolerance = to.clamp(0.0, 100.0),
            Joined => self.joined = on,
            AllLayers => self.all_layers = on,
            Form => self.form = pick(&Form::ALL, to),
            Beyond => self.beyond = pick(&Beyond::ALL, to),
            Fade => self.fade = on,
            Shape => self.shape = (to.max(0.0) as usize).min(shapes::ALL.len() - 1),
            Inside => self.inside = pick(&INSIDES, to),
            Radius => self.radius = to.clamp(0.0, 5000.0),
            Dash => self.dash = pick(&Dash::ALL, to),
            EndA => self.ends[0] = pick(&End::ALL, to),
            EndB => self.ends[1] = pick(&End::ALL, to),
            Family => {}
            Letter => self.font.size = to.clamp(2.0, 5000.0),
            Bold => self.font.bold = on,
            Italic => self.font.italic = on,
            Under => self.font.under = on,
            Strike => self.font.strike = on,
            Side => self.font.side = to.clamp(0.0, 2.0) as u8,
            Apart => self.font.apart = (to / 100.0).clamp(-0.5, 5.0),
            Lines => self.font.lines = to.clamp(0.2, 10.0),
            Look => self.look = pick(&LOOKS, to),
        }
    }
}

pub const COLOURS: [u32; 24] = [
    0xFF000000, 0xFF404048, 0xFF7F7F87, 0xFF7A1D12, 0xFFE5392F, 0xFFFF7A1A, 0xFFFFC21A, 0xFF3DAA3D, 0xFF12A5A0, 0xFF1F7AE0, 0xFF3B3FC4, 0xFF8E3CC4, //
    0xFFFFFFFF, 0xFFD9D9DE, 0xFFB4B4BA, 0xFFB98B6A, 0xFFFFA9B8, 0xFFFFD0A6, 0xFFFFF0A3, 0xFFBDE8A6, 0xFFA5E6E3, 0xFF9CCBFF, 0xFFB5B7F5, 0xFFDFB8F0,
];

/// What is remembered from one time to the next.
pub struct Taste {
    pub size: (i32, i32),
    pub options: Options,
    pub grid: bool,
    pub ruler: bool,
    pub colours: Vec<u32>,
    pub recent: Vec<PathBuf>,
}

impl Default for Taste {
    fn default() -> Self {
        Self { size: (1320, 840), options: Options::default(), grid: true, ruler: false, colours: COLOURS.to_vec(), recent: Vec::new() }
    }
}

impl Taste {
    fn file() -> PathBuf {
        kit::settings::folder().join("paint.txt")
    }

    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(Self::file()).unwrap_or_default())
    }

    fn parse(text: &str) -> Self {
        let mut taste = Self::default();
        let hex = |value: &str| u32::from_str_radix(value, 16).ok();
        for (name, value) in text.lines().filter_map(|line| line.split_once('=')).map(|(name, value)| (name.trim(), value.trim())) {
            let o = &mut taste.options;
            match name {
                "window" => {
                    if let Some((w, h)) = value.split_once(' ').and_then(|(w, h)| Some((w.parse::<i32>().ok()?, h.parse::<i32>().ok()?))) {
                        taste.size = (w.clamp(700, 8000), h.clamp(480, 6000));
                    }
                }
                "tool" => o.tool = Tool::ALL.iter().find(|(_, name, _)| *name == value).map_or(o.tool, |(tool, ..)| *tool),
                "front" => o.front = hex(value).unwrap_or(o.front),
                "back" => o.back = hex(value).unwrap_or(o.back),
                "font" if !value.is_empty() => o.font.family = value.into(),
                "grid" => taste.grid = value == "yes",
                "ruler" => taste.ruler = value == "yes",
                "colors" => {
                    let own: Vec<u32> = value.split(' ').filter_map(hex).collect();
                    if own.len() == COLOURS.len() {
                        taste.colours = own;
                    }
                }
                "recent" => taste.recent.push(value.into()),
                _ => {
                    let set = Set::ALL.into_iter().find(|set| format!("{set:?}") == name);
                    if let Some((set, value)) = set.zip(value.parse().ok().filter(|value: &f32| value.is_finite())) {
                        o.put(set, value);
                    }
                }
            }
        }
        taste
    }

    fn written(&self) -> String {
        let o = &self.options;
        let yes = |on: bool| if on { "yes" } else { "no" };
        let mut out = format!("window = {} {}\ntool = {}\nfront = {:08X}\nback = {:08X}\nfont = {}\ngrid = {}\nruler = {}\n", self.size.0, self.size.1, o.tool.name(), o.front, o.back, o.font.family, yes(self.grid), yes(self.ruler));
        Set::ALL.iter().filter(|set| **set != Family).for_each(|set| out += &format!("{set:?} = {}\n", o.get(*set)));
        out += &format!("colors = {}\n", self.colours.iter().map(|colour| format!("{colour:08X}")).collect::<Vec<_>>().join(" "));
        self.recent.iter().for_each(|path| out += &format!("recent = {}\n", path.display()));
        out
    }

    pub fn save(&self) {
        let _ = std::fs::write(Self::file(), self.written());
    }

    pub fn used(&mut self, path: &std::path::Path) {
        const MOST: usize = 10;
        self.recent.retain(|old| old != path);
        self.recent.insert(0, path.into());
        self.recent.truncate(MOST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_remembered() {
        let mut taste = Taste { size: (900, 700), grid: false, ruler: true, ..Default::default() };
        for set in Set::ALL {
            let to = match set.kind() {
                Kind::Number(from, to, _, digits) => ((from + (to - from) * 0.3) * 10f32.powi(digits as i32)).round() / 10f32.powi(digits as i32),
                Kind::Switch => 1.0 - taste.options.get(set),
                Kind::List(names) => names.len() as f32 - 1.0,
                Kind::Row(all) => all.len() as f32 - 1.0,
                Kind::Font => 0.0,
            };
            taste.options.put(set, to);
            assert!((taste.options.get(set) - to).abs() < 1e-3, "{set:?}");
        }
        (taste.options.tool, taste.options.front, taste.options.font.family) = (Tool::Wand, 0x8012_3456, "Arial Black".into());
        taste.used(r"C:\a = b\c d.png".as_ref());
        let again = Taste::parse(&taste.written());
        assert_eq!((&again.options, again.size, again.grid, again.ruler, &again.recent), (&taste.options, taste.size, false, true, &taste.recent));
        assert_eq!(Taste::parse("tool = nothing\nSize = NaN\nwindow = 1\ncolors = 12").options, Options::default());
    }
}
