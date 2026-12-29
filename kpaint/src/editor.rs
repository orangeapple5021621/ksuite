//! What the mouse and the keys do to a picture, whichever tool is in the hand.

use crate::area::Area;
use crate::blend::{dry, lay, part, split, wet, Blend};
use crate::effect::{between, chance, narrow, wide, with_colours};
use crate::flood;
use crate::gradient::{self, Beyond, Form};
use crate::letters::{self, Block, Font};
use crate::mask::{Join, Mask};
use crate::path::{curve, line, way, Dash, End, Path, Pen, Point, Turn};
use crate::picture::{turned, Loose, Picture, State};
use crate::plane::Plane;
use crate::shapes;
use crate::stroke::{Stroke, Tip};
use std::cell::RefCell;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Tool {
    Rect,
    Move,
    Lasso,
    MoveMask,
    Ellipse,
    Zoom,
    Wand,
    Hand,
    Fill,
    Gradient,
    Brush,
    Eraser,
    Pencil,
    Pick,
    Clone,
    Recolour,
    Text,
    Line,
    Shape,
}

impl Tool {
    /// In the order of the tool card, each with its key. A key goes through all tools that share it.
    pub const ALL: [(Self, &'static str, char); 19] = [
        (Self::Rect, "Rectangle select", 'S'),
        (Self::Move, "Move pixels", 'M'),
        (Self::Lasso, "Lasso select", 'S'),
        (Self::MoveMask, "Move selection", 'M'),
        (Self::Ellipse, "Ellipse select", 'S'),
        (Self::Zoom, "Zoom", 'Z'),
        (Self::Wand, "Magic wand", 'W'),
        (Self::Hand, "Hand", 'H'),
        (Self::Fill, "Fill", 'F'),
        (Self::Gradient, "Gradient", 'G'),
        (Self::Brush, "Brush", 'B'),
        (Self::Eraser, "Eraser", 'E'),
        (Self::Pencil, "Pencil", 'P'),
        (Self::Pick, "Color picker", 'K'),
        (Self::Clone, "Clone stamp", 'L'),
        (Self::Recolour, "Recolor", 'R'),
        (Self::Text, "Text", 'T'),
        (Self::Line, "Line and curve", 'O'),
        (Self::Shape, "Shapes", 'O'),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(tool, ..)| *tool == self).map_or("", |(_, name, _)| name)
    }

    pub fn is_select(self) -> bool {
        matches!(self, Self::Rect | Self::Ellipse | Self::Lasso | Self::Wand)
    }

    pub fn is_stroke(self) -> bool {
        matches!(self, Self::Brush | Self::Eraser | Self::Pencil | Self::Clone | Self::Recolour)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fix {
    Free,
    Ratio,
    Size,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Inside {
    Outline,
    Filled,
    Both,
}

/// How the tools are set, for all pictures together.
#[derive(Clone, PartialEq, Debug)]
pub struct Options {
    pub tool: Tool,
    pub front: u32,
    pub back: u32,
    pub size: f32,
    pub hard: f32,
    /// Edges with half pixels.
    pub smooth: bool,
    pub how: Blend,
    pub join: Join,
    pub fix: Fix,
    pub fix_w: f32,
    pub fix_h: f32,
    /// Up to 100.
    pub tolerance: f32,
    pub joined: bool,
    pub all_layers: bool,
    pub form: Form,
    pub beyond: Beyond,
    pub fade: bool,
    pub shape: usize,
    pub inside: Inside,
    pub radius: f32,
    pub dash: Dash,
    pub ends: [End; 2],
    pub font: Font,
    /// How many pixels beside each other the picker averages.
    pub look: i32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tool: Tool::Brush,
            front: 0xFF00_0000,
            back: 0xFFFF_FFFF,
            size: 6.0,
            hard: 1.0,
            smooth: true,
            how: Blend::Normal,
            join: Join::Replace,
            fix: Fix::Free,
            fix_w: 16.0,
            fix_h: 9.0,
            tolerance: 20.0,
            joined: true,
            all_layers: false,
            form: Form::Linear,
            beyond: Beyond::Stay,
            fade: false,
            shape: 0,
            inside: Inside::Outline,
            radius: 20.0,
            dash: Dash::None,
            ends: [End::Round; 2],
            font: Font::default(),
            look: 1,
        }
    }
}

impl Options {
    /// The colour of a mouse button, and the other one.
    pub fn colours(&self, right: bool) -> (u32, u32) {
        if right { (self.back, self.front) } else { (self.front, self.back) }
    }

    fn pen(&self) -> Pen {
        Pen { wide: self.size, dash: self.dash, ends: self.ends, sharp: false }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Keys {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// A rectangle that may be turned. A half that is less than nothing means that it was flipped.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Frame {
    pub middle: Point,
    pub half: Point,
    pub angle: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grip {
    All,
    /// Which corner or side: -1, 0 or 1 in both directions.
    Side(i8, i8),
    Turn,
}

impl Frame {
    pub fn of(area: Area) -> Self {
        let Area { x0, y0, x1, y1 } = area;
        Self { middle: ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0), half: ((x1 - x0) as f32 / 2.0, (y1 - y0) as f32 / 2.0), angle: 0.0 }
    }

    fn between(a: Point, b: Point) -> Self {
        Self { middle: ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), half: ((b.0 - a.0) / 2.0, (b.1 - a.1) / 2.0), angle: 0.0 }
    }

    fn outward(&self, (x, y): Point) -> Point {
        let (sin, cos) = self.angle.sin_cos();
        (self.middle.0 + x * cos - y * sin, self.middle.1 + x * sin + y * cos)
    }

    fn inward(&self, (x, y): Point) -> Point {
        let (sin, cos) = self.angle.sin_cos();
        let (x, y) = (x - self.middle.0, y - self.middle.1);
        (x * cos + y * sin, y * cos - x * sin)
    }

    pub fn corners(&self) -> [Point; 4] {
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| self.outward((x * self.half.0, y * self.half.1)))
    }

    pub fn grips(&self) -> [(Grip, Point); 8] {
        [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)].map(|(x, y)| (Grip::Side(x, y), self.outward((x as f32 * self.half.0, y as f32 * self.half.1))))
    }

    /// Where it is taken to turn it, a little below the lower side.
    pub fn turner(&self, zoom: f32) -> Point {
        self.outward((0.0, self.half.1.abs() + 22.0 / zoom))
    }

    fn grip(&self, at: Point, zoom: f32) -> Option<Grip> {
        const NEAR: f32 = 9.0;
        let is_near = |p: &Point| way(*p, at) * zoom < NEAR;
        if is_near(&self.turner(zoom)) {
            return Some(Grip::Turn);
        }
        let near = self.grips().into_iter().filter(|(_, p)| is_near(p)).min_by(|a, b| way(a.1, at).total_cmp(&way(b.1, at)));
        let (x, y) = self.inward(at);
        near.map(|(grip, _)| grip).or((x.abs() <= self.half.0.abs() && y.abs() <= self.half.1.abs()).then_some(Grip::All))
    }

    /// Pulled at `grip` from `from` to `to`.
    fn pulled(&self, grip: Grip, from: Point, to: Point, keys: Keys) -> Self {
        let mut new = *self;
        match grip {
            Grip::All => {
                let (mut dx, mut dy) = ((to.0 - from.0).round(), (to.1 - from.1).round());
                if keys.shift {
                    if dx.abs() > dy.abs() { dy = 0.0 } else { dx = 0.0 }
                }
                new.middle = (self.middle.0 + dx, self.middle.1 + dy);
            }
            Grip::Turn => {
                let turn = |p: Point| (p.1 - self.middle.1).atan2(p.0 - self.middle.0);
                new.angle = self.angle + turn(to) - turn(from);
                if keys.shift {
                    new.angle = snapped(new.angle);
                }
            }
            Grip::Side(gx, gy) => {
                let (gx, gy) = (gx as f32, gy as f32);
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let (sin, cos) = self.angle.sin_cos();
                let (dx, dy) = (dx * cos + dy * sin, dy * cos - dx * sin);
                // Straight frames keep to whole pixels.
                let (dx, dy) = if self.angle == 0.0 { (dx.round(), dy.round()) } else { (dx, dy) };
                let mut size = (self.half.0 * 2.0 + dx * gx, self.half.1 * 2.0 + dy * gy);
                if keys.shift && gx != 0.0 && gy != 0.0 {
                    let by = (size.0 / (self.half.0 * 2.0)).abs().max((size.1 / (self.half.1 * 2.0)).abs());
                    size = (self.half.0 * 2.0 * by * size.0.signum() * self.half.0.signum(), self.half.1 * 2.0 * by * size.1.signum() * self.half.1.signum());
                }
                let more = (size.0 - self.half.0 * 2.0, size.1 - self.half.1 * 2.0);
                let least = |size: f32| if size.abs() < 1.0 { 1f32.copysign(size) } else { size };
                new.half = (least(size.0) / 2.0, least(size.1) / 2.0);
                new.middle = self.outward((more.0 / 2.0 * gx, more.1 / 2.0 * gy));
            }
        }
        new
    }

    /// What brings `area` into this frame.
    fn turn(&self, area: Area) -> Turn {
        let old = Self::of(area);
        let (sx, sy) = (self.half.0 / old.half.0, self.half.1 / old.half.1);
        Turn::about(old.middle, (sx, sy), self.angle).then(&Turn::shift(self.middle.0 - old.middle.0, self.middle.1 - old.middle.1))
    }
}

/// To the next full fifteen degrees.
fn snapped(angle: f32) -> f32 {
    let step = std::f32::consts::PI / 12.0;
    (angle / step).round() * step
}

pub struct Writing {
    pub at: Point,
    pub text: Vec<u16>,
    pub caret: usize,
    /// Where marking began.
    pub other: usize,
    pub block: Option<Block>,
}

impl Writing {
    fn marked(&self) -> (usize, usize) {
        (self.caret.min(self.other), self.caret.max(self.other))
    }

    fn put(&mut self, new: &[u16]) {
        let (from, to) = self.marked();
        self.text.splice(from..to, new.iter().copied());
        (self.caret, self.other) = (from + new.len(), from + new.len());
    }

    /// One letter further, where some take two units.
    fn step(&self, at: usize, on: bool) -> usize {
        let is_second = |at: usize| self.text.get(at).is_some_and(|unit| (0xDC00..0xE000).contains(unit));
        let next = if on { (at + 1).min(self.text.len()) } else { at.saturating_sub(1) };
        if is_second(next) { if on { next + 1 } else { next - 1 } } else { next }
    }
}

pub struct Moving {
    /// None while only the selection moves.
    loose: Option<Loose>,
    mask: Arc<Mask>,
    pub frame: Frame,
    name: &'static str,
    /// Whether there was a selection, which then goes along.
    chosen: bool,
}

/// What is drawn already but can still be changed.
pub enum Draft {
    None,
    Line { p: [Point; 4], right: bool },
    Shape { frame: Frame, right: bool },
    Gradient { a: Point, b: Point, right: bool },
    Text(Writing),
    Move(Moving),
}

/// What the pressed button is doing.
enum Act {
    None,
    Stroke(Stroke, Paint),
    /// Marks an area from this point on.
    Choose { from: Point, points: Vec<Point>, base: Option<Arc<Mask>>, join: Join },
    Grip { grip: Grip, from: Point, frame: Frame },
    Point(usize),
    Mark,
    MoveText { from: Point, at: Point },
    Pick { right: bool },
}

/// What a stroke does where it goes.
enum Paint {
    Colour(u32),
    Erase(u32),
    Clone { from: Plane, shift: (i32, i32) },
    Recolour { old: u32, new: u32, limit: f32 },
}

/// Drawn over the picture to show what can be taken hold of.
pub enum Mark {
    Dot(Point),
    Turner(Point, Point),
    Frame([Point; 4]),
    Line(Point, Point),
    Box(f32, f32, f32, f32),
    Caret(Point, f32),
    Cross(Point),
}

pub struct Editor {
    pub picture: Picture,
    pub draft: Draft,
    act: Act,
    /// How large a pixel is on the screen.
    pub zoom: f32,
    /// The layer without what is being drawn, and where that is.
    under: Plane,
    drawn: Area,
    /// Where the last stroke ended, for straight lines.
    last: Option<Point>,
    clone: Option<Point>,
    clone_shift: Option<(i32, i32)>,
    bounds: RefCell<Option<((usize, usize), Area)>>,
}

impl Editor {
    pub fn new(picture: Picture) -> Self {
        Self { under: Plane::new(1, 1), picture, draft: Draft::None, act: Act::None, zoom: 1.0, drawn: Area::default(), last: None, clone: None, clone_shift: None, bounds: RefCell::default() }
    }

    pub fn is_busy(&self) -> bool {
        !matches!(self.act, Act::None)
    }

    pub fn has_draft(&self) -> bool {
        !matches!(self.draft, Draft::None)
    }

    /// What a tool would take hold of: the chosen part, or all there is in the layer.
    fn target(&self) -> Area {
        if let Some(mask) = &self.picture.state.chosen {
            return mask.area;
        }
        let key = (self.picture.step(), self.picture.state.at);
        let known = self.bounds.borrow().filter(|(old, _)| *old == key).map(|(_, area)| area);
        known.unwrap_or_else(|| {
            let area = self.picture.state.layer().plane.bounds();
            *self.bounds.borrow_mut() = Some((key, area));
            area
        })
    }

    pub fn frame(&self, tool: Tool) -> Option<Frame> {
        match (&self.draft, tool) {
            (Draft::Move(moving), _) => Some(moving.frame),
            (Draft::Shape { frame, .. }, _) => Some(*frame),
            (Draft::None, Tool::Move) => Some(self.target()).filter(|area| !area.is_empty()).map(Frame::of),
            (Draft::None, Tool::MoveMask) => self.picture.state.chosen.as_ref().map(|mask| Frame::of(mask.area)),
            _ => None,
        }
    }

    // ---- the mouse ----

    pub fn press(&mut self, o: &mut Options, at: Point, right: bool, keys: Keys) {
        match o.tool {
            Tool::Rect | Tool::Ellipse | Tool::Lasso => {
                let join = joining(o, right, keys);
                let base = self.picture.state.chosen.clone();
                self.act = Act::Choose { from: at, points: vec![at], base, join };
            }
            Tool::Wand => self.wand(o, at, joining(o, right, keys), keys.shift),
            Tool::Move | Tool::MoveMask => self.grip(o, at, keys),
            Tool::Fill => self.fill(o, at, right, keys.shift),
            Tool::Pick => self.pick(o, at, right),
            Tool::Clone if keys.ctrl => (self.clone, self.clone_shift) = (Some(at), None),
            Tool::Brush | Tool::Pencil | Tool::Recolour if keys.alt => self.pick(o, at, right),
            tool if tool.is_stroke() => self.begin(o, at, right, keys),
            Tool::Gradient => {
                let near = |p: Point| way(p, at) * self.zoom < 10.0;
                match self.draft {
                    Draft::Gradient { a, .. } if near(a) => self.act = Act::Point(0),
                    Draft::Gradient { b, .. } if near(b) => self.act = Act::Point(1),
                    _ => {
                        self.finish();
                        self.start(Draft::Gradient { a: at, b: at, right });
                        self.act = Act::Point(1);
                    }
                }
            }
            Tool::Line => {
                let hit = if let Draft::Line { p, .. } = &self.draft { p.iter().rposition(|p| way(*p, at) * self.zoom < 10.0) } else { None };
                self.act = Act::Point(hit.unwrap_or_else(|| {
                    self.finish();
                    self.start(Draft::Line { p: [centred(at); 4], right });
                    // Four means that the whole line is still being pulled.
                    4
                }));
            }
            Tool::Shape => {
                let grip = self.frame(o.tool).and_then(|frame| Some((frame.grip(at, self.zoom)?, frame)));
                self.act = match grip {
                    Some((grip, frame)) => Act::Grip { grip, from: at, frame },
                    None => {
                        self.finish();
                        let at = (at.0.round(), at.1.round());
                        let frame = Frame { middle: at, half: (0.0, 0.0), angle: 0.0 };
                        self.start(Draft::Shape { frame, right });
                        Act::Grip { grip: Grip::Side(1, 1), from: at, frame }
                    }
                };
            }
            Tool::Text => self.press_text(o, at, keys),
            _ => {}
        }
    }

    pub fn drag(&mut self, o: &mut Options, at: Point, keys: Keys) {
        match &mut self.act {
            Act::Stroke(..) => self.stroke_to(o, at),
            Act::Choose { from, points, base, join } => {
                let (from, how) = (*from, *join);
                if o.tool == Tool::Lasso && points.last().is_none_or(|last| way(*last, at) * self.zoom > 1.0) {
                    points.push(at);
                }
                let whole = self.picture.state.whole();
                let new = match o.tool {
                    Tool::Lasso => Path(vec![points.clone()]).fill(whole, !o.smooth),
                    tool => {
                        let ((x0, y0), (x1, y1)) = pulled(o, from, at, keys);
                        if tool == Tool::Rect { Mask::full(Area::new(x0 as i32, y0 as i32, x1 as i32, y1 as i32).and(whole)) } else { Path::ellipse(x0, y0, x1, y1).fill(whole, !o.smooth) }
                    }
                };
                let old = base.as_deref().cloned().unwrap_or_default();
                let new = if how == Join::Replace { new } else { old.join(&new, how) };
                self.picture.choose(Some(new));
            }
            Act::Grip { grip, from, frame } => {
                let is_new = frame.half == (0.0, 0.0);
                let new = if is_new {
                    let (mut w, mut h) = ((at.0 - from.0).round(), (at.1 - from.1).round());
                    if keys.shift {
                        let side = w.abs().max(h.abs());
                        (w, h) = (side.copysign(w), side.copysign(h));
                    }
                    Frame::between(*from, (from.0 + w, from.1 + h))
                } else {
                    frame.pulled(*grip, *from, at, keys)
                };
                self.set_frame(o, new);
            }
            Act::Point(point) => {
                let point = *point;
                match &mut self.draft {
                    Draft::Gradient { a, b, .. } => {
                        let other = if point == 0 { *b } else { *a };
                        *(if point == 0 { a } else { b }) = if keys.shift { straight(other, at) } else { at };
                    }
                    Draft::Line { p, .. } if point == 4 => {
                        let end = if keys.shift { straight(p[0], at) } else { centred(at) };
                        let third = |t: f32| (between(p[0].0, end.0, t), between(p[0].1, end.1, t));
                        (p[1], p[2], p[3]) = (third(1.0 / 3.0), third(2.0 / 3.0), end);
                    }
                    Draft::Line { p, .. } => p[point] = if keys.shift && point % 3 == 0 { straight(p[3 - point], at) } else { centred(at) },
                    _ => {}
                }
                self.redraw(o);
            }
            Act::Mark => {
                if let Draft::Text(writing) = &mut self.draft {
                    if let Some(block) = &writing.block {
                        writing.caret = block.at((at.0 - writing.at.0, at.1 - writing.at.1));
                    }
                }
            }
            Act::MoveText { from, at: old } => {
                let new = ((old.0 + at.0 - from.0).round(), (old.1 + at.1 - from.1).round());
                if let Draft::Text(writing) = &mut self.draft {
                    writing.at = new;
                }
                self.redraw(o);
            }
            Act::Pick { right } => {
                let right = *right;
                self.pick(o, at, right);
            }
            Act::None => {}
        }
    }

    pub fn release(&mut self, o: &mut Options, at: Point, keys: Keys) {
        if let Act::Stroke(..) = self.act {
            self.stroke_to(o, at);
        }
        match std::mem::replace(&mut self.act, Act::None) {
            Act::Stroke(mut stroke, paint) => {
                let area = stroke.end();
                self.dab(&stroke, &paint, area, o.how);
                let area = stroke.area;
                self.picture.state.plane().tidy(area);
                self.last = Some(at);
                self.picture.did(o.tool.name(), "\u{E790}");
            }
            Act::Choose { from, join, .. } => {
                let is_click = way(from, at) * self.zoom < 3.0 && o.fix != Fix::Size;
                if is_click {
                    // A click beside everything lets go of what was chosen.
                    let had = self.picture.before().chosen.is_some();
                    let keep = if join == Join::Replace { None } else { self.picture.before().chosen.as_deref().cloned() };
                    let is_same = join != Join::Replace || !had;
                    self.picture.choose(keep);
                    if !is_same {
                        self.picture.did("Deselect", "\u{E8E6}");
                    }
                } else {
                    if o.fix == Fix::Size {
                        self.act = Act::Choose { from, points: Vec::new(), base: self.picture.before().chosen.clone(), join };
                        self.drag(o, at, keys);
                        self.act = Act::None;
                    }
                    self.picture.did(o.tool.name(), "\u{E8B3}");
                }
            }
            // A click without pulling makes nothing.
            Act::Point(_) | Act::Grip { .. } if self.is_nothing() => self.cancel(),
            _ => {}
        }
    }

    fn is_nothing(&self) -> bool {
        match &self.draft {
            Draft::Line { p, .. } => p.iter().all(|point| *point == p[0]),
            Draft::Shape { frame, .. } => frame.half == (0.0, 0.0) || frame.half.0.abs() + frame.half.1.abs() < 0.6,
            Draft::Gradient { a, b, .. } => way(*a, *b) * self.zoom < 2.0,
            _ => false,
        }
    }

    // ---- brushes ----

    fn begin(&mut self, o: &Options, at: Point, right: bool, keys: Keys) {
        let (colour, other) = o.colours(right);
        let paint = match o.tool {
            Tool::Eraser => Paint::Erase(colour >> 24),
            Tool::Clone => {
                let Some(from) = self.clone else { return };
                let shift = *self.clone_shift.get_or_insert(((from.0 - at.0).round() as i32, (from.1 - at.1).round() as i32));
                Paint::Clone { from: if o.all_layers { let state = &self.picture.state; Plane::from_pixels(state.w, state.h, &state.merged(state.whole())) } else { self.picture.state.layer().plane.clone() }, shift }
            }
            Tool::Recolour => {
                let old = self.picture.state.layer().plane.at(at.0.floor() as i32, at.1.floor() as i32);
                Paint::Recolour { old: if keys.ctrl { other } else { old }, new: colour, limit: o.tolerance * 2.55 + 1.0 }
            }
            _ => Paint::Colour(colour),
        };
        let is_pencil = o.tool == Tool::Pencil;
        let tip = Tip { size: if is_pencil { o.size.max(1.0) } else { o.size }, hard: if is_pencil { 1.0 } else { o.hard }, crisp: is_pencil || !o.smooth };
        self.under = self.picture.state.layer().plane.clone();
        let mut stroke = Stroke::new(self.picture.state.whole(), tip);
        if let (true, Some(last)) = (keys.shift, self.last) {
            let first = stroke.go(last);
            self.dab(&stroke, &paint, first, o.how);
            let rest = stroke.straight(at);
            self.dab(&stroke, &paint, rest, o.how);
        }
        self.act = Act::Stroke(stroke, paint);
        self.stroke_to(o, at);
    }

    fn stroke_to(&mut self, o: &Options, at: Point) {
        let Act::Stroke(mut stroke, paint) = std::mem::replace(&mut self.act, Act::None) else { return };
        let area = stroke.go(at);
        self.dab(&stroke, &paint, area, o.how);
        self.act = Act::Stroke(stroke, paint);
    }

    /// Paints what a stroke covers in `area`, always starting from how the layer was before.
    fn dab(&mut self, stroke: &Stroke, paint: &Paint, area: Area, how: Blend) {
        let state = &mut self.picture.state;
        let area = area.and(state.reach());
        let (chosen, under) = (state.chosen.clone(), &self.under);
        state.plane().edit(area, |x, y, row| {
            let cover = stroke.at(x, y);
            let mask = chosen.as_ref().map(|mask| mask.row(x, y, row.len()));
            under.row(y as usize, x as usize, x as usize + row.len(), |_, _, old| {
                for (i, p) in row.iter_mut().enumerate() {
                    let mut much = cover[i] as u32;
                    if let Some(mask) = mask {
                        much = part(much * mask.and_then(|(from, a)| a.get(i.checked_sub(from)?)).map_or(0, |a| *a as u32));
                    }
                    let old = old.map_or(0, |old| old[i]);
                    *p = if much == 0 { old } else { paint.on(old, (x + i as i32, y), much, how) };
                }
            });
        });
        self.picture.touch(area);
    }

    fn fill(&mut self, o: &Options, at: Point, right: bool, everywhere: bool) {
        let state = &mut self.picture.state;
        let (x, y) = (at.0.floor() as i32, at.1.floor() as i32);
        let whole = state.reach();
        if !whole.has(x, y) {
            return;
        }
        let px = if o.all_layers { state.merged(whole) } else { state.layer().plane.read(whole) };
        let mask = flood::find(&px, whole, state.chosen.as_deref(), (x, y), o.tolerance / 100.0, o.joined && !everywhere, o.smooth);
        paint(state, &mask, o.colours(right).0, o.how);
        self.picture.touch(mask.area);
        self.picture.did("Fill", "\u{E771}");
    }

    fn wand(&mut self, o: &Options, at: Point, join: Join, everywhere: bool) {
        let state = &self.picture.state;
        let whole = state.whole();
        let px = if o.all_layers { state.merged(whole) } else { state.layer().plane.read(whole) };
        let new = flood::find(&px, whole, None, (at.0.floor() as i32, at.1.floor() as i32), o.tolerance / 100.0, o.joined && !everywhere, o.smooth);
        let old = state.chosen.as_deref().cloned().unwrap_or_default();
        self.picture.choose(Some(if join == Join::Replace { new } else { old.join(&new, join) }));
        self.picture.did("Magic wand", "\u{E8B3}");
    }

    fn pick(&mut self, o: &mut Options, at: Point, right: bool) {
        let half = o.look / 2;
        let (x, y) = (at.0.floor() as i32, at.1.floor() as i32);
        let mut sum = [0u32; 4];
        let mut count = 0;
        for y in y - half..=y + half {
            for x in (x - half..=x + half).filter(|x| self.picture.whole().has(*x, y)) {
                let p = if o.all_layers { self.picture.colour_at(x, y) } else { self.picture.state.layer().plane.at(x, y) };
                split(wet(p)).iter().zip(&mut sum).for_each(|(c, sum)| *sum += c);
                count += 1;
            }
        }
        if count > 0 {
            let colour = dry(crate::blend::join(sum.map(|c| (c + count / 2) / count)));
            *(if right { &mut o.back } else { &mut o.front }) = colour;
        }
        self.act = Act::Pick { right };
    }

    // ---- moving ----

    fn grip(&mut self, o: &Options, at: Point, keys: Keys) {
        let Some(frame) = self.frame(o.tool) else { return };
        let grip = frame.grip(at, self.zoom).unwrap_or(Grip::All);
        if keys.ctrl && o.tool == Tool::Move {
            // What is there stays, and a copy moves on.
            if let Draft::Move(moving) = &self.draft {
                if moving.loose.is_some() {
                    self.under = self.picture.state.layer().plane.clone();
                }
            } else {
                self.lift(o.tool, true);
            }
        } else if !self.has_draft() {
            self.lift(o.tool, false);
        }
        self.act = Act::Grip { grip, from: at, frame };
    }

    /// Takes hold of what is chosen.
    fn lift(&mut self, tool: Tool, copy: bool) {
        let area = self.target();
        let state = &mut self.picture.state;
        let chosen = state.chosen.is_some();
        let mask = state.chosen.clone().unwrap_or_else(|| Mask::full(area).into());
        self.under = state.layer().plane.clone();
        let loose = (tool == Tool::Move).then(|| if copy { Loose::lift(&mut self.under.clone(), &mask) } else { Loose::lift(&mut self.under, &mask) });
        self.drawn = if loose.is_some() { area } else { Area::default() };
        let name = if tool == Tool::Move { "Move pixels" } else { "Move selection" };
        self.draft = Draft::Move(Moving { loose, mask, frame: Frame::of(area), name, chosen });
    }

    /// Lets new pixels float over the layer until they are put down.
    pub fn paste(&mut self, o: &mut Options, area: Area, px: Vec<u32>, name: &'static str) {
        self.finish();
        o.tool = Tool::Move;
        self.under = self.picture.state.layer().plane.clone();
        let wide = area.w().max(1);
        let mut mask = Mask::new(area);
        mask.a.iter_mut().zip(&px).for_each(|(a, p)| *a = if p >> 24 > 0 { 255 } else { 0 });
        // Pictures with holes are framed as a whole.
        let mask = if px.len() / wide > 0 && mask.a.iter().all(|a| *a == 255) { mask } else { Mask::full(area) };
        let mask = Arc::new(mask);
        self.drawn = Area::default();
        self.draft = Draft::Move(Moving { loose: Some(Loose { area, px: px.into() }), mask, frame: Frame::of(area), name, chosen: true });
        self.redraw(o);
    }

    fn set_frame(&mut self, o: &Options, new: Frame) {
        match &mut self.draft {
            Draft::Move(moving) => moving.frame = new,
            Draft::Shape { frame, .. } => *frame = new,
            _ => return,
        }
        self.redraw(o);
    }

    // ---- text ----

    fn press_text(&mut self, o: &mut Options, at: Point, keys: Keys) {
        if let Draft::Text(writing) = &mut self.draft {
            let (x, y) = (at.0 - writing.at.0, at.1 - writing.at.1);
            if way(at, text_handle(writing, self.zoom)) * self.zoom < 12.0 {
                self.act = Act::MoveText { from: at, at: writing.at };
                return;
            }
            let near = 8.0 / self.zoom;
            let is_over = writing.block.as_ref().is_some_and(|block| {
                let left = -block.w * o.font.side as f32 / 2.0;
                x > left - near && x < left + block.w + near && y > -near && y < block.h + near
            });
            if is_over {
                writing.caret = writing.block.as_ref().map_or(0, |block| block.at((x, y)));
                if !keys.shift {
                    writing.other = writing.caret;
                }
                self.act = Act::Mark;
                return;
            }
        }
        self.finish();
        // The first line stands in the middle of where the mouse is.
        let high = letters::lay(&[], &o.font).map_or(o.font.size, |block| block.caret(0).2);
        self.start(Draft::Text(Writing { at: (at.0.round(), (at.1 - high / 2.0).round()), text: Vec::new(), caret: 0, other: 0, block: None }));
        self.redraw(o);
    }

    pub fn is_writing(&self) -> bool {
        matches!(self.draft, Draft::Text(_))
    }

    pub fn write(&mut self, o: &Options, text: &str) {
        if let Draft::Text(writing) = &mut self.draft {
            let units: Vec<u16> = text.replace("\r\n", "\n").replace('\r', "\n").encode_utf16().collect();
            writing.put(&units);
            self.redraw(o);
        }
    }

    pub fn marked_text(&self) -> Option<String> {
        let Draft::Text(writing) = &self.draft else { return None };
        let (from, to) = writing.marked();
        (from < to).then(|| String::from_utf16_lossy(&writing.text[from..to]))
    }

    fn text_key(&mut self, o: &Options, key: Key, keys: Keys) -> bool {
        let Draft::Text(writing) = &mut self.draft else { return false };
        let (from, to) = writing.marked();
        let is_marked = from < to;
        let by_word = |writing: &Writing, on: bool| {
            let is_gap = |at: usize| writing.text.get(at).is_none_or(|unit| *unit <= 32);
            let mut at = writing.caret;
            if on {
                while at < writing.text.len() && !is_gap(at) { at += 1 }
                while at < writing.text.len() && is_gap(at) { at += 1 }
            } else {
                while at > 0 && is_gap(at - 1) { at -= 1 }
                while at > 0 && !is_gap(at - 1) { at -= 1 }
            }
            at
        };
        let beside = |writing: &Writing, down: f32| {
            let Some(block) = &writing.block else { return writing.caret };
            let (x, y, high) = block.caret(writing.caret);
            block.at((x, y + high / 2.0 + high * down))
        };
        let line = |writing: &Writing, end: bool| {
            let (before, after) = writing.text.split_at(writing.caret);
            const BREAK: u16 = b'\n' as u16;
            if end { writing.caret + after.iter().position(|unit| *unit == BREAK).unwrap_or(after.len()) } else { before.iter().rposition(|unit| *unit == BREAK).map_or(0, |at| at + 1) }
        };
        let mut goes = None;
        match key {
            Key::Back | Key::Delete => {
                if !is_marked {
                    writing.other = match (key, keys.ctrl) {
                        (_, true) => by_word(writing, key == Key::Delete),
                        _ => writing.step(writing.caret, key == Key::Delete),
                    };
                }
                writing.put(&[]);
                self.redraw(o);
                return true;
            }
            Key::Enter => {
                self.write(o, "\n");
                return true;
            }
            Key::Left if is_marked && !keys.shift => goes = Some(from),
            Key::Right if is_marked && !keys.shift => goes = Some(to),
            Key::Left | Key::Right => goes = Some(if keys.ctrl { by_word(writing, key == Key::Right) } else { writing.step(writing.caret, key == Key::Right) }),
            Key::Up => goes = Some(beside(writing, -1.0)),
            Key::Down => goes = Some(beside(writing, 1.0)),
            Key::Home => goes = Some(if keys.ctrl { 0 } else { line(writing, false) }),
            Key::End => goes = Some(if keys.ctrl { writing.text.len() } else { line(writing, true) }),
            Key::All => (writing.other, writing.caret) = (0, writing.text.len()),
        }
        if let Some(at) = goes {
            writing.caret = at;
            if !keys.shift {
                writing.other = at;
            }
        }
        true
    }

    // ---- drafts ----

    fn start(&mut self, draft: Draft) {
        self.under = self.picture.state.layer().plane.clone();
        self.drawn = Area::default();
        self.draft = draft;
    }

    /// Draws the draft again, after it or the settings of its tool have changed.
    pub fn redraw(&mut self, o: &Options) {
        if !self.has_draft() {
            return;
        }
        let old = std::mem::take(&mut self.drawn);
        self.picture.state.plane().restore(&self.under, old);
        self.picture.touch(old);
        let (whole, reach) = (self.picture.state.whole(), self.picture.state.reach());
        let state = &mut self.picture.state;
        self.drawn = match &mut self.draft {
            Draft::None => Area::default(),
            Draft::Line { p, right } => {
                let points = through(p);
                let mask = line(&points, false, &o.pen()).fill(whole, !o.smooth);
                paint(state, &mask, o.colours(*right).0, o.how);
                mask.area
            }
            Draft::Shape { frame, right } => {
                let (front, back) = o.colours(*right);
                // Lines with an odd width look sharp when they lie in the middle of pixels.
                let shift = if frame.angle == 0.0 && o.inside != Inside::Filled && o.size.round() % 2.0 == 1.0 { 0.5 } else { 0.0 };
                let (w, h) = frame.half;
                let path = shapes::ALL[o.shape.min(shapes::ALL.len() - 1)].path((-w, -h), (w, h), o.radius);
                let (sin, cos) = frame.angle.sin_cos();
                let turn = Turn { a: cos, b: sin, c: -sin, d: cos, e: frame.middle.0 + shift, f: frame.middle.1 + shift };
                let path = path.turned(&turn);
                let mut area = Area::default();
                if o.inside != Inside::Outline {
                    let mask = path.fill(whole, !o.smooth);
                    paint(state, &mask, if o.inside == Inside::Both { back } else { front }, o.how);
                    area = mask.area;
                }
                if o.inside != Inside::Filled {
                    let pen = Pen { sharp: o.shape != 1 && o.shape != 2, ..o.pen() };
                    let all = path.0.iter().flat_map(|points| line(points, true, &pen).0).collect();
                    let mask = Path(all).fill(whole, !o.smooth);
                    paint(state, &mask, front, o.how);
                    area = area.with(mask.area);
                }
                area
            }
            Draft::Gradient { a, b, right } => {
                let (front, back) = o.colours(*right);
                let back = if o.fade { front & 0xFF_FFFF } else { back };
                spread(state, reach, o, (*a, *b), (front, back));
                reach
            }
            Draft::Text(writing) => {
                writing.block = letters::lay(&writing.text, &o.font).ok();
                let path = writing.block.as_mut().map(|block| std::mem::take(&mut block.path)).unwrap_or_default();
                let mask = path.turned(&Turn::shift(writing.at.0, writing.at.1)).fill(whole, !o.smooth);
                paint(state, &mask, o.front, o.how);
                mask.area
            }
            Draft::Move(moving) => {
                let turn = moving.frame.turn(moving.mask.area);
                let area = moving.loose.as_ref().map_or(Area::default(), |loose| loose.drop(state.plane(), &turn, o.smooth));
                let outline = moving.chosen.then(|| turned(&moving.mask, &turn, whole));
                self.picture.choose(outline);
                area
            }
        };
        self.picture.touch(self.drawn);
    }

    /// Makes the draft a part of the picture.
    pub fn finish(&mut self) {
        let drawn = std::mem::take(&mut self.drawn);
        let (name, glyph) = match std::mem::replace(&mut self.draft, Draft::None) {
            Draft::None => return,
            Draft::Line { .. } => ("Line", "\u{E76D}"),
            Draft::Shape { .. } => ("Shape", "\u{E91B}"),
            Draft::Gradient { .. } => ("Gradient", "\u{E771}"),
            Draft::Text(writing) if writing.text.is_empty() => return,
            Draft::Text(_) => ("Text", "\u{E8D2}"),
            Draft::Move(moving) => (moving.name, "\u{E7C2}"),
        };
        self.act = Act::None;
        self.picture.state.plane().tidy(drawn);
        self.picture.did(name, glyph);
    }

    /// Goes back to the last step, whatever is being done.
    pub fn cancel(&mut self) {
        let was = self.has_draft() || self.is_busy();
        (self.draft, self.act, self.drawn) = (Draft::None, Act::None, Area::default());
        if was {
            let at = self.picture.state.at;
            self.picture.go(self.picture.step());
            self.picture.state.at = at.min(self.picture.state.layers.len() - 1);
        }
    }

    /// Whether the key was for what is being drawn.
    pub fn key(&mut self, o: &Options, key: Key, keys: Keys) -> bool {
        if self.is_writing() {
            return self.text_key(o, key, keys);
        }
        let far = if keys.ctrl { 10.0 } else { 1.0 };
        let (dx, dy) = match key {
            Key::Left => (-far, 0.0),
            Key::Right => (far, 0.0),
            Key::Up => (0.0, -far),
            Key::Down => (0.0, far),
            Key::Enter if self.has_draft() => {
                self.finish();
                return true;
            }
            Key::Delete if matches!(&self.draft, Draft::Move(moving) if moving.loose.is_some()) => {
                let old = std::mem::take(&mut self.drawn);
                self.picture.state.plane().restore(&self.under, old);
                self.picture.touch(old);
                self.draft = Draft::None;
                self.picture.did("Erase", "\u{E75C}");
                return true;
            }
            _ => return false,
        };
        if matches!(o.tool, Tool::Move | Tool::MoveMask) && !self.has_draft() && self.frame(o.tool).is_some() {
            self.lift(o.tool, false);
        }
        match &mut self.draft {
            Draft::Move(Moving { frame, .. }) | Draft::Shape { frame, .. } => frame.middle = (frame.middle.0 + dx, frame.middle.1 + dy),
            Draft::Line { p, .. } => *p = p.map(|(x, y)| (x + dx, y + dy)),
            Draft::Gradient { a, b, .. } => (*a, *b) = ((a.0 + dx, a.1 + dy), (b.0 + dx, b.1 + dy)),
            _ => return false,
        }
        self.redraw(o);
        true
    }

    // ---- what is shown over the picture ----

    pub fn marks(&self, tool: Tool) -> Vec<Mark> {
        let mut all = Vec::new();
        if let Some(frame) = self.frame(tool) {
            if !(matches!(self.act, Act::Grip { .. }) && matches!(self.draft, Draft::Shape { .. })) {
                all.push(Mark::Frame(frame.corners()));
                all.push(Mark::Turner(frame.outward((0.0, frame.half.1.abs())), frame.turner(self.zoom)));
                all.extend(frame.grips().map(|(_, at)| Mark::Dot(at)));
            }
        }
        match &self.draft {
            Draft::Line { p, .. } => all.extend(p.map(Mark::Dot)),
            Draft::Gradient { a, b, .. } => all.extend([Mark::Line(*a, *b), Mark::Dot(*a), Mark::Dot(*b)]),
            Draft::Text(writing) => {
                if let Some(block) = &writing.block {
                    let (from, to) = writing.marked();
                    let (x, y) = writing.at;
                    if from < to {
                        all.extend(block.marks(from, to).into_iter().map(|(left, top, w, h)| Mark::Box(x + left, y + top, w, h)));
                    }
                    let (left, top, high) = block.caret(writing.caret);
                    all.push(Mark::Caret((x + left, y + top), high));
                    all.push(Mark::Dot(text_handle(writing, self.zoom)));
                }
            }
            _ => {}
        }
        if let (Tool::Clone, Some(at)) = (tool, self.clone) {
            let now = match (&self.act, self.clone_shift) {
                (Act::Stroke(stroke, _), Some(shift)) => stroke.last().map(|(x, y)| (x + shift.0 as f32, y + shift.1 as f32)),
                _ => None,
            };
            all.push(Mark::Cross(now.unwrap_or(at)));
        }
        all
    }

    /// What pressing the button here would take hold of.
    pub fn over(&self, tool: Tool, at: Point) -> Option<(Grip, f32)> {
        let near = |p: &Point| way(*p, at) * self.zoom < 10.0;
        match &self.draft {
            Draft::Line { p, .. } if p.iter().any(near) => return Some((Grip::All, 0.0)),
            Draft::Gradient { a, b, .. } if near(a) || near(b) => return Some((Grip::All, 0.0)),
            Draft::Text(writing) if near(&text_handle(writing, self.zoom)) => return Some((Grip::All, 0.0)),
            _ => {}
        }
        let frame = self.frame(tool)?;
        frame.grip(at, self.zoom).map(|grip| (grip, frame.angle))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Back,
    Delete,
    Enter,
    All,
}

impl Paint {
    fn on(&self, old: u32, (x, y): (i32, i32), much: u32, how: Blend) -> u32 {
        match self {
            Self::Colour(colour) => cover(old, *colour, much, how),
            Self::Erase(strength) => old & 0xFF_FFFF | part((old >> 24) * (255 - part(much * strength))) << 24,
            Self::Clone { from, shift } => cover(old, from.at(x + shift.0, y + shift.1), much, how),
            Self::Recolour { old: wanted, new, limit } => {
                let (c, w, n) = (split(old), split(*wanted), split(*new));
                let far = (0..3).map(|i| c[i].abs_diff(w[i])).max().unwrap_or(0) as f32;
                if far > *limit || old >> 24 == 0 {
                    return old;
                }
                // Light and shade within the old colour stay.
                let fresh = with_colours(old, [0, 1, 2].map(|i| n[i] as f32 + c[i] as f32 - w[i] as f32));
                let much = part(much * (new >> 24)) as f32 * ((limit - far) / (limit * 0.25)).min(1.0);
                crate::effect::tint(old, fresh, much / 255.0)
            }
        }
    }
}

fn cover(old: u32, new: u32, much: u32, how: Blend) -> u32 {
    if how == Blend::Normal {
        return lay(old, new & 0xFF_FFFF | part((new >> 24) * much) << 24);
    }
    dry(how.onto(wet(old), new, much))
}

/// Lays a colour over the current layer where `mask` and the selection allow it.
pub fn paint(state: &mut State, mask: &Mask, colour: u32, how: Blend) {
    let (area, chosen) = (mask.area.and(state.reach()), state.chosen.clone());
    state.plane().edit(area, |x, y, row| {
        let Some((from, much)) = mask.row(x, y, row.len()) else { return };
        for (i, (p, a)) in row[from..].iter_mut().zip(much).enumerate() {
            let a = match &chosen {
                Some(chosen) => part(*a as u32 * chosen.at(x + (from + i) as i32, y) as u32),
                None => *a as u32,
            };
            if a > 0 {
                *p = cover(*p, colour, a, how);
            }
        }
    });
}

fn spread(state: &mut State, area: Area, o: &Options, (a, b): (Point, Point), (first, second): (u32, u32)) {
    let (first, second) = (wide(first), wide(second));
    let is_solid = first[3] == 255.0 && second[3] == 255.0;
    let chosen = state.chosen.clone();
    let (form, beyond, how) = (o.form, o.beyond, o.how);
    state.plane().edit(area, |x, y, row| {
        for (p, x) in row.iter_mut().zip(x..) {
            let much = chosen.as_ref().map_or(255, |chosen| chosen.at(x, y) as u32);
            if much == 0 {
                continue;
            }
            let t = gradient::at(form, beyond, a, b, (x as f32 + 0.5, y as f32 + 0.5));
            // A little chance hides the steps between colours that are close to each other.
            let grain = chance(x, y, 7) - 0.5;
            let c = [0, 1, 2, 3].map(|i| between(first[i], second[i], t) + if i < 3 || !is_solid { grain } else { 0.0 });
            *p = cover(*p, narrow(c), much, how);
        }
    });
}

/// The curve through four points.
fn through(p: &[Point; 4]) -> Vec<Point> {
    let part = |by: [f32; 4]| (p.iter().zip(by).map(|(p, by)| p.0 * by).sum::<f32>() / 6.0, p.iter().zip(by).map(|(p, by)| p.1 * by).sum::<f32>() / 6.0);
    let (a, b) = (part([-5.0, 18.0, -9.0, 2.0]), part([2.0, -9.0, 18.0, -5.0]));
    let is_straight = |c: Point, t: f32| way(c, (between(p[0].0, p[3].0, t), between(p[0].1, p[3].1, t))) < 0.5;
    if is_straight(p[1], 1.0 / 3.0) && is_straight(p[2], 2.0 / 3.0) {
        return vec![p[0], p[3]];
    }
    std::iter::once(p[0]).chain(curve(p[0], a, b, p[3])).collect()
}

fn centred((x, y): Point) -> Point {
    (x.floor() + 0.5, y.floor() + 0.5)
}

fn straight(from: Point, to: Point) -> Point {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let (sin, cos) = snapped(dy.atan2(dx)).sin_cos();
    let long = dx * cos + dy * sin;
    (from.0 + cos * long, from.1 + sin * long)
}

fn text_handle(writing: &Writing, zoom: f32) -> Point {
    let (x, h) = writing.block.as_ref().map_or((0.0, 0.0), |block| (block.caret(0).0.min(0.0), block.h));
    (writing.at.0 + x - 14.0 / zoom, writing.at.1 + h + 10.0 / zoom)
}

/// How a new selection joins the old one: as set, or as the keys say.
fn joining(o: &Options, right: bool, keys: Keys) -> Join {
    match (keys.ctrl, keys.alt, right) {
        (true, _, false) => Join::Add,
        (true, _, true) => Join::Either,
        (_, true, false) => Join::Subtract,
        (_, true, true) => Join::Both,
        _ => o.join,
    }
}

/// The two corners of a rectangle pulled from `a` to `b`, on whole pixels.
fn pulled(o: &Options, a: Point, b: Point, keys: Keys) -> (Point, Point) {
    let (ax, ay) = (a.0.round(), a.1.round());
    let (mut w, mut h) = (b.0.round() - ax, b.1.round() - ay);
    match o.fix {
        Fix::Size => {
            let (w, h) = (o.fix_w.round().max(1.0), o.fix_h.round().max(1.0));
            let (x, y) = (b.0.floor(), b.1.floor());
            return ((x, y), (x + w, y + h));
        }
        Fix::Ratio if o.fix_w > 0.0 && o.fix_h > 0.0 => {
            let ratio = o.fix_h / o.fix_w;
            let wide = w.abs().max(h.abs() / ratio);
            (w, h) = (wide.copysign(w).round(), (wide * ratio).copysign(h).round());
        }
        _ if keys.shift => {
            let side = w.abs().max(h.abs());
            (w, h) = (side.copysign(w), side.copysign(h));
        }
        _ => {}
    }
    ((ax.min(ax + w), ay.min(ay + h)), (ax.max(ax + w), ay.max(ay + h)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xFFFF_0000;
    const WHITE: u32 = 0xFFFF_FFFF;
    const NO: Keys = Keys { shift: false, ctrl: false, alt: false };
    const SHIFT: Keys = Keys { shift: true, ..NO };
    const CTRL: Keys = Keys { ctrl: true, ..NO };

    fn start(tool: Tool) -> (Editor, Options) {
        (Editor::new(Picture::blank(200, 150, WHITE)), Options { tool, front: RED, ..Default::default() })
    }

    fn pull(editor: &mut Editor, o: &mut Options, points: &[Point], keys: Keys) {
        editor.press(o, points[0], false, keys);
        points[1..].iter().for_each(|at| editor.drag(o, *at, keys));
        editor.release(o, points[points.len() - 1], keys);
    }

    fn at(editor: &Editor, x: i32, y: i32) -> u32 {
        editor.picture.state.layer().plane.at(x, y)
    }

    #[test]
    fn brushes_paint_erase_and_can_be_undone() {
        let (mut e, mut o) = start(Tool::Brush);
        o.size = 10.0;
        pull(&mut e, &mut o, &[(20.0, 50.0), (60.0, 50.0), (100.0, 50.0)], NO);
        assert_eq!((at(&e, 60, 50), at(&e, 60, 57), at(&e, 100, 50)), (RED, WHITE, RED));
        o.tool = Tool::Eraser;
        pull(&mut e, &mut o, &[(60.0, 20.0), (60.0, 90.0)], NO);
        assert_eq!((at(&e, 60, 50) >> 24, at(&e, 50, 50)), (0, RED));
        assert!(e.picture.undo());
        assert_eq!(at(&e, 60, 50), RED);
        // Shift goes on from the last point in a straight line.
        o.tool = Tool::Pencil;
        o.size = 1.0;
        pull(&mut e, &mut o, &[(10.5, 100.5)], NO);
        pull(&mut e, &mut o, &[(150.5, 100.5)], SHIFT);
        assert_eq!((at(&e, 80, 100), at(&e, 80, 101)), (RED, WHITE));
        assert_eq!(e.picture.steps().map(|(name, _)| name.to_string()).collect::<Vec<_>>(), ["New picture", "Brush", "Pencil", "Pencil"]);
    }

    #[test]
    fn half_transparent_strokes_do_not_add_up() {
        let (mut e, mut o) = start(Tool::Brush);
        (o.size, o.front) = (20.0, 0x80FF_0000);
        pull(&mut e, &mut o, &[(20.0, 50.0), (100.0, 50.0), (20.0, 50.0), (100.0, 50.0)], NO);
        assert_eq!(at(&e, 60, 50), 0xFFFF_7F7F);
    }

    #[test]
    fn selections_limit_what_is_painted() {
        let (mut e, mut o) = start(Tool::Rect);
        pull(&mut e, &mut o, &[(50.0, 50.0), (30.0, 30.0)], NO);
        assert_eq!(e.picture.state.reach(), Area::new(30, 30, 50, 50));
        pull(&mut e, &mut o, &[(60.0, 30.0), (80.0, 50.0)], CTRL);
        o.tool = Tool::Fill;
        pull(&mut e, &mut o, &[(65.0, 35.0)], NO);
        assert_eq!((at(&e, 65, 35), at(&e, 40, 40), at(&e, 55, 40)), (RED, WHITE, WHITE));
        pull(&mut e, &mut o, &[(65.0, 35.0)], SHIFT);
        o.tool = Tool::Brush;
        o.size = 200.0;
        pull(&mut e, &mut o, &[(55.0, 40.0)], NO);
        assert_eq!((at(&e, 40, 40), at(&e, 55, 40), at(&e, 100, 100)), (RED, WHITE, WHITE));
        o.tool = Tool::Rect;
        pull(&mut e, &mut o, &[(5.0, 5.0)], NO);
        assert!(e.picture.state.chosen.is_none());
        (o.fix, o.fix_w, o.fix_h) = (Fix::Size, 12.0, 7.0);
        pull(&mut e, &mut o, &[(5.0, 5.0)], NO);
        assert_eq!(e.picture.state.reach(), Area::new(5, 5, 17, 12));
    }

    #[test]
    fn pixels_can_be_moved_copied_and_put_back() {
        let (mut e, mut o) = start(Tool::Rect);
        paint(&mut e.picture.state, &Mask::full(Area::new(10, 10, 30, 30)), RED, Blend::Normal);
        e.picture.did("Red", "");
        pull(&mut e, &mut o, &[(10.0, 10.0), (30.0, 30.0)], NO);
        o.tool = Tool::Move;
        pull(&mut e, &mut o, &[(20.0, 20.0), (60.0, 25.0), (120.0, 60.0)], NO);
        assert_eq!((at(&e, 20, 20) >> 24, at(&e, 120, 60), e.picture.state.reach()), (0, RED, Area::new(110, 50, 130, 70)));
        assert!(e.key(&o, Key::Left, CTRL));
        assert_eq!(e.picture.state.reach(), Area::new(100, 50, 120, 70));
        e.cancel();
        assert_eq!((at(&e, 20, 20), at(&e, 110, 60), e.picture.state.reach()), (RED, WHITE, Area::new(10, 10, 30, 30)));
        pull(&mut e, &mut o, &[(20.0, 20.0), (120.0, 60.0)], CTRL);
        // Twice as wide, by its right side.
        pull(&mut e, &mut o, &[(130.0, 60.0), (150.0, 60.0)], NO);
        e.finish();
        assert_eq!((at(&e, 20, 20), at(&e, 120, 60), at(&e, 148, 60), at(&e, 152, 60)), (RED, RED, RED, WHITE));
        assert_eq!(e.picture.steps().last().unwrap().0, "Move pixels");
    }

    #[test]
    fn frames_turn_and_keep_their_opposite_corner() {
        let frame = Frame::of(Area::new(10, 10, 30, 20));
        let new = frame.pulled(Grip::Side(1, 1), (30.0, 20.0), (50.0, 25.0), NO);
        assert_eq!((new.corners()[0], new.corners()[2]), ((10.0, 10.0), (50.0, 25.0)));
        let even = frame.pulled(Grip::Side(1, 1), (30.0, 20.0), (50.0, 22.0), SHIFT);
        assert_eq!(even.half, (20.0, 10.0));
        let turned = frame.pulled(Grip::Turn, (20.0, 40.0), (0.0, 16.0), SHIFT);
        assert!((turned.angle - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
        let sized = turned.pulled(Grip::Side(1, 0), (15.0, 25.0), (15.0, 35.0), NO);
        assert!(way(sized.grips()[7].1, turned.grips()[7].1) < 1e-3, "the other side stays");
        let flipped = frame.pulled(Grip::Side(-1, 0), (10.0, 15.0), (50.0, 15.0), NO);
        assert_eq!(flipped.half.0, -10.0);
    }

    #[test]
    fn lines_shapes_and_gradients_can_still_be_changed() {
        let (mut e, mut o) = start(Tool::Line);
        o.size = 3.0;
        pull(&mut e, &mut o, &[(20.0, 20.0), (120.0, 20.0)], NO);
        assert_eq!((at(&e, 70, 20), e.picture.step()), (RED, 0));
        // Bent by the second handle.
        pull(&mut e, &mut o, &[(53.5, 20.5), (53.5, 60.5)], NO);
        assert_eq!((at(&e, 53, 60), at(&e, 53, 20)), (RED, WHITE));
        o.front = 0xFF00_00FF;
        e.redraw(&o);
        assert_eq!(at(&e, 53, 60), 0xFF00_00FF);
        o.tool = Tool::Shape;
        (o.inside, o.size) = (Inside::Both, 2.0);
        pull(&mut e, &mut o, &[(100.0, 80.0), (140.0, 120.0)], NO);
        assert_eq!((e.picture.step(), at(&e, 100, 100), at(&e, 120, 100)), (1, 0xFF00_00FF, WHITE));
        o.tool = Tool::Gradient;
        (o.front, o.back) = (0xFF00_0000, WHITE);
        pull(&mut e, &mut o, &[(0.0, 10.0), (200.0, 10.0)], NO);
        assert!(e.key(&o, Key::Enter, NO));
        assert_eq!(e.picture.step(), 3);
        let (dark, middle, bright) = (at(&e, 2, 140) & 255, at(&e, 100, 140) & 255, at(&e, 197, 140) & 255);
        assert!(dark < 8 && middle.abs_diff(128) < 5 && bright > 247);
        o.tool = Tool::Shape;
        pull(&mut e, &mut o, &[(10.0, 10.0)], NO);
        assert!(!e.has_draft());
    }

    #[test]
    fn text_is_written_and_changed() {
        let (mut e, mut o) = start(Tool::Text);
        o.font.size = 40.0;
        pull(&mut e, &mut o, &[(20.0, 60.0)], NO);
        assert!(e.is_writing());
        e.write(&o, "Hi you");
        e.key(&o, Key::Left, CTRL);
        e.key(&o, Key::Home, SHIFT);
        assert_eq!(e.marked_text().as_deref(), Some("Hi "));
        e.key(&o, Key::Back, NO);
        e.key(&o, Key::End, NO);
        e.key(&o, Key::Enter, NO);
        e.write(&o, "\u{1F600}");
        e.key(&o, Key::Back, NO);
        let Draft::Text(writing) = &e.draft else { panic!() };
        assert_eq!(String::from_utf16_lossy(&writing.text), "you\n");
        let ink = |e: &Editor| e.picture.state.layer().plane.read(Area::of(200, 150)).iter().filter(|p| **p != WHITE).count();
        assert!(ink(&e) > 200);
        // A click elsewhere begins another text; without letters it is no step.
        pull(&mut e, &mut o, &[(150.0, 120.0)], NO);
        assert_eq!(e.picture.step(), 1);
        e.finish();
        assert_eq!(e.picture.step(), 1);
        e.picture.undo();
        assert_eq!(ink(&e), 0);
    }

    #[test]
    fn colours_are_picked_cloned_and_exchanged() {
        let (mut e, mut o) = start(Tool::Pick);
        paint(&mut e.picture.state, &Mask::full(Area::new(10, 10, 50, 50)), 0xFF33_66AA, Blend::Normal);
        e.picture.did("Blue", "");
        e.press(&mut o, (20.0, 20.0), true, NO);
        e.release(&mut o, (20.0, 20.0), NO);
        assert_eq!(o.back, 0xFF33_66AA);
        o.tool = Tool::Clone;
        o.size = 10.0;
        pull(&mut e, &mut o, &[(30.0, 30.0)], CTRL);
        pull(&mut e, &mut o, &[(130.0, 100.0), (135.0, 100.0)], NO);
        assert_eq!(at(&e, 131, 100), 0xFF33_66AA);
        o.tool = Tool::Recolour;
        o.size = 40.0;
        pull(&mut e, &mut o, &[(30.0, 40.0)], NO);
        assert_eq!((at(&e, 30, 45), at(&e, 30, 55)), (RED, WHITE));
    }
}
