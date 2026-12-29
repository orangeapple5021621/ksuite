//! What takes the place of the right column for a while: the settings of an effect, and questions with
//! numbers, such as a new size.

use crate::adjust::{ends, through};
use crate::area::Area;
use crate::effect::{Effect, Job, Knob, Values};
use crate::files::Choices;
use crate::path::Point;
use crate::sizes::Way;
use crate::ui::*;
use crate::view::{Paint, Target, READY};
use kit::{theme, Align, Canvas, Rect, Win};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const EDGE: f32 = 16.0;

/// What a thread has made, and for which round of settings.
pub type Made = Arc<Mutex<Option<(u32, Vec<u32>)>>>;

/// An effect whose settings are being chosen, while the picture shows what comes out.
pub struct Running {
    pub effect: &'static Effect,
    pub values: Values,
    source: Arc<Vec<u32>>,
    /// What `source` holds, and the part of it that is changed.
    area: Area,
    own: Area,
    stop: Arc<AtomicBool>,
    pub round: u32,
    pub is_done: bool,
    /// Apply as soon as the last round is there.
    pub closes: bool,
    pub preview: bool,
    curve: usize,
    point: Option<usize>,
    counts: [[u32; 256]; 4],
    last: Option<Vec<u32>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    New,
    Resize,
    Canvas,
    Straighten,
    Save,
    Grow,
    Shrink,
    Feather,
}

/// Numbers to be asked for.
pub struct Asked {
    pub form: Form,
    pub n: [f32; 2],
    pub part: [u8; 2],
    pub keep: bool,
    pub anchor: u8,
    pub choices: Choices,
    pub path: PathBuf,
    /// How large the file gets.
    pub bytes: Option<usize>,
}

pub enum Panel {
    Effect(Box<Running>),
    Form(Asked),
}

pub const SIZES: [(&str, u32, u32); 9] = [
    ("Full HD, 1920 × 1080", 1920, 1080),
    ("2K, 2560 × 1440", 2560, 1440),
    ("4K, 3840 × 2160", 3840, 2160),
    ("Square, 1080 × 1080", 1080, 1080),
    ("Phone, 1080 × 1920", 1080, 1920),
    ("Thumbnail, 1280 × 720", 1280, 720),
    ("Icon, 256 × 256", 256, 256),
    ("Icon, 512 × 512", 512, 512),
    ("Paper A4, 2480 × 3508", 2480, 3508),
];

/// Where a knob's numbers begin.
fn first(effect: &Effect, knob: usize) -> usize {
    effect.knobs[..knob].iter().map(Knob::count).sum()
}

impl Paint {
    // ---- effects ----

    pub fn start_effect(&mut self, win: Win, effect: &'static Effect) {
        self.leave_panel();
        let o = &self.taste.options;
        let editor = &mut self.tabs[self.at].editor;
        editor.finish();
        let state = &editor.picture.state;
        let own = state.reach();
        if own.is_empty() {
            return;
        }
        let area = own.grown(effect.around).and(state.whole());
        let source: Arc<Vec<u32>> = state.layer().plane.read(area).into();
        let mut values = self.last_values.get(effect.name).cloned().unwrap_or_else(|| Values::of(effect, o.front, o.back));
        // Colours follow the hand, not the last time.
        let fresh = Values::of(effect, o.front, o.back);
        for (i, _) in effect.knobs.iter().enumerate().filter(|(_, knob)| matches!(knob, Knob::Colour { .. })) {
            let at = first(effect, i);
            values.n[at] = fresh.n[at];
        }
        let counts = if effect.knobs.iter().any(|knob| matches!(knob, Knob::Curves | Knob::Levels)) { crate::adjust::counts(&state.layer().plane.read(own)) } else { [[0; 256]; 4] };
        let mut running = Running { effect, values, source, area, own, stop: Default::default(), round: 0, is_done: false, closes: false, preview: true, curve: 0, point: None, counts, last: None };
        self.last_effect = Some(effect);
        if effect.knobs.is_empty() {
            let px = run(&running, &running.stop);
            running.last = Some(px);
            self.panel = Some(Panel::Effect(running.into()));
            self.show_effect();
            return self.apply_effect(win);
        }
        self.panel_scroll = 0.0;
        self.panel = Some(Panel::Effect(running.into()));
        self.run_effect(win);
    }

    /// Begins another round, and gives up the one before.
    pub fn run_effect(&mut self, win: Win) {
        let Some(Panel::Effect(running)) = &mut self.panel else { return };
        running.stop.store(true, Ordering::Relaxed);
        running.stop = Default::default();
        running.round = self.next_round;
        self.next_round = self.next_round.wrapping_add(1);
        running.is_done = false;
        let (made, round, stop) = (self.made.clone(), running.round, running.stop.clone());
        let (effect, values, source, area, own) = (running.effect, running.values.clone(), running.source.clone(), running.area, running.own);
        let window = win.hwnd.0 as usize;
        std::thread::spawn(move || {
            let px = (effect.run)(&job(&values, &source, area, own, &stop));
            if !stop.load(Ordering::Relaxed) {
                *made.lock().unwrap() = Some((round, px));
                Win { hwnd: windows::Win32::Foundation::HWND(window as *mut _) }.post(READY, round as usize, 0);
            }
        });
    }

    pub fn effect_ready(&mut self, win: Win) {
        let made = self.made.lock().unwrap().take();
        let Some(Panel::Effect(running)) = &mut self.panel else { return };
        let Some((_, px)) = made.filter(|(round, _)| *round == running.round) else { return };
        (running.last, running.is_done) = (Some(px), true);
        self.show_effect();
        if matches!(&self.panel, Some(Panel::Effect(running)) if running.closes) {
            self.apply_effect(win);
        }
    }

    /// Puts what was made into the picture, or takes it out again to compare.
    pub fn show_effect(&mut self) {
        let Some(Panel::Effect(running)) = &self.panel else { return };
        let picture = &mut self.tabs[self.at].editor.picture;
        let at = picture.state.at;
        let before = picture.before().layers[at].plane.clone();
        picture.state.plane().restore(&before, running.own);
        if let (Some(px), true) = (&running.last, running.preview || running.closes) {
            picture.state.put(running.own, px);
        }
        picture.touch(running.own);
    }

    pub fn apply_effect(&mut self, win: Win) {
        let Some(Panel::Effect(running)) = &mut self.panel else { return };
        running.closes = true;
        if !running.is_done && !running.effect.knobs.is_empty() {
            return;
        }
        self.show_effect();
        let Some(Panel::Effect(running)) = self.panel.take() else { return };
        (self.ui.held, self.drawing) = (None, None);
        self.last_values.insert(running.effect.name, running.values.clone());
        self.tabs[self.at].editor.picture.did(running.effect.name, running.effect.glyph);
        self.aims_at = Target::Front;
        win.redraw();
    }

    /// Closes whatever takes the place of the column, without doing anything.
    pub fn leave_panel(&mut self) {
        if self.panel.is_some() {
            // Whatever the mouse holds belonged to it.
            (self.ui.held, self.drawing) = (None, None);
        }
        let picture = &mut self.tabs[self.at].editor.picture;
        match self.panel.take() {
            Some(Panel::Effect(running)) => {
                let at = picture.state.at;
                let before = picture.before().layers[at].plane.clone();
                picture.state.plane().restore(&before, running.own);
                picture.touch(running.own);
            }
            Some(Panel::Form(asked)) if asked.form == Form::Straighten => picture.go(picture.step()),
            _ => {}
        }
        if let Target::Knob(_) = self.aims_at {
            self.aims_at = Target::Front;
        }
        (self.after, self.ui.typing) = (None, None);
    }

    pub fn knob_colour(&self, knob: u8) -> u32 {
        let Some(Panel::Effect(running)) = &self.panel else { return 0xFF00_0000 };
        running.values.n[first(running.effect, knob as usize)] as u32 | 0xFF00_0000
    }

    pub fn set_knob_colour(&mut self, knob: u8, colour: u32) {
        if let Some(Panel::Effect(running)) = &mut self.panel {
            running.values.n[first(running.effect, knob as usize)] = (colour & 0xFF_FFFF) as f32;
            self.effect_changed = true;
        }
    }

    pub fn set_knob(&mut self, knob: u8, more: usize, to: f32) {
        let Some(Panel::Effect(running)) = &mut self.panel else { return };
        let at = first(running.effect, knob as usize) + more;
        let to = match running.effect.knobs[knob as usize] {
            Knob::Slide { from, to: most, .. } => to.clamp(from, most),
            _ => to,
        };
        if running.values.n[at] != to {
            running.values.n[at] = to;
            self.effect_changed = true;
        }
    }

    pub fn knob_number(&self, knob: u8) -> f32 {
        let Some(Panel::Effect(running)) = &self.panel else { return 0.0 };
        running.values.n[first(running.effect, knob as usize)]
    }

    pub fn knob(&self, knob: u8) -> Option<Knob> {
        let Some(Panel::Effect(running)) = &self.panel else { return None };
        running.effect.knobs.get(knob as usize).copied()
    }

    /// Where an effect has its middle, in the picture, for the mark that can be dragged there.
    pub fn spot(&self) -> Option<(u8, Point)> {
        let Some(Panel::Effect(running)) = &self.panel else { return None };
        let knob = running.effect.knobs.iter().position(|knob| matches!(knob, Knob::Spot { .. }))?;
        let (at, own) = (first(running.effect, knob), running.own);
        let one = |from: i32, to: i32, n: f32| (from + to) as f32 / 2.0 + n * (to - from) as f32 / 2.0;
        Some((knob as u8, (one(own.x0, own.x1, running.values.n[at]), one(own.y0, own.y1, running.values.n[at + 1]))))
    }

    pub fn set_spot(&mut self, knob: u8, (x, y): Point) {
        let Some(Panel::Effect(running)) = &self.panel else { return };
        let own = running.own;
        let one = |from: i32, to: i32, at: f32| ((at - from as f32) / (to - from).max(1) as f32 * 2.0 - 1.0).clamp(-1.5, 1.5);
        let (u, v) = (one(own.x0, own.x1, x), one(own.y0, own.y1, y));
        self.set_knob(knob, 0, u);
        self.set_knob(knob, 1, v);
    }

    /// The mouse on a knob; `begins` at the moment it is pressed.
    pub fn drag_knob(&mut self, hot: Hot, x: f32, y: f32, begins: bool) {
        let area = self.ui.area(hot);
        let (u, v) = ((x - area.x) / area.w, (y - area.y) / area.h);
        match hot {
            Hot::Knob(i) => {
                if let Some(Knob::Slide { from, to, .. }) = self.knob(i) {
                    self.set_knob(i, 0, value_at((x - area.x - 13.0) / (area.w - 26.0), from, to, digits(from, to)));
                }
            }
            Hot::KnobAngle(i) => {
                let (cx, cy) = area.centre();
                let angle = (cy - y).atan2(x - cx).to_degrees();
                let angle = if kit::window::key_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT) { (angle / 15.0).round() * 15.0 } else { angle.round() };
                self.set_knob(i, 0, angle);
            }
            Hot::KnobSpot(i) => {
                self.set_knob(i, 0, (u * 2.0 - 1.0).clamp(-1.0, 1.0));
                self.set_knob(i, 1, (v * 2.0 - 1.0).clamp(-1.0, 1.0));
            }
            Hot::Level(i) => {
                let line = self.ui.area(Hot::LevelAuto);
                let Some(Panel::Effect(running)) = &mut self.panel else { return };
                let n = &mut running.values.n;
                let at = ((x - line.x) / line.w).clamp(0.0, 1.0) * 255.0;
                match i {
                    0 => n[0] = at.min(n[2] - 2.0).round(),
                    2 => n[2] = at.max(n[0] + 2.0).round(),
                    3 => n[3] = at.round(),
                    4 => n[4] = at.round(),
                    _ => {
                        // The middle handle says which brightness becomes medium grey.
                        let t = ((at - n[0]) / (n[2] - n[0]).max(1.0)).clamp(0.02, 0.98);
                        n[1] = (100.0 * t.ln() / 0.5f32.ln()).round() / 100.0;
                    }
                }
                self.effect_changed = true;
            }
            Hot::Curve => {
                let Some(Panel::Effect(running)) = &mut self.panel else { return };
                let points = &mut running.values.curves[running.curve];
                let (u, v) = (u.clamp(0.0, 1.0), (1.0 - v).clamp(0.0, 1.0));
                if begins {
                    let near = points.iter().position(|(px, py)| ((px - u) * area.w).hypot((py - v) * area.h) < 11.0);
                    running.point = Some(near.unwrap_or_else(|| {
                        let at = points.iter().position(|(px, _)| *px > u).unwrap_or(points.len());
                        points.insert(at, (u, v));
                        at
                    }));
                }
                if let Some(at) = running.point {
                    let from = if at == 0 { 0.0 } else { points[at - 1].0 + 0.01 };
                    let to = points.get(at + 1).map_or(1.0, |next| next.0 - 0.01);
                    points[at] = (u.clamp(from.min(to), to.max(from)), v);
                }
                self.effect_changed = true;
            }
            _ => {}
        }
    }

    /// Takes a point off the curve; the two at the ends stay.
    pub fn drop_point(&mut self, x: f32, y: f32) {
        let area = self.ui.area(Hot::Curve);
        let Some(Panel::Effect(running)) = &mut self.panel else { return };
        let points = &mut running.values.curves[running.curve];
        let near = points.iter().position(|(px, py)| (area.x + px * area.w - x).hypot(area.bottom() - py * area.h - y) < 11.0);
        if let Some(at) = near.filter(|at| *at > 0 && *at + 1 < points.len()) {
            points.remove(at);
            running.point = None;
            self.effect_changed = true;
        }
    }

    pub fn click_knob(&mut self, hot: Hot) {
        let (front, back) = (self.taste.options.front, self.taste.options.back);
        match hot {
            Hot::KnobSwitch(i) => self.set_knob(i, 0, 1.0 - self.knob_number(i)),
            Hot::KnobPart(i, part) => self.set_knob(i, 0, part as f32),
            Hot::KnobSeed(i) => self.set_knob(i, 0, (self.knob_number(i) + 1.0) % 5000.0),
            Hot::KnobColour(i) => self.aims_at = if self.aims_at == Target::Knob(i) { Target::Front } else { Target::Knob(i) },
            _ => {}
        }
        let Some(Panel::Effect(running)) = &mut self.panel else { return };
        match hot {
            Hot::CurvePart(part) => running.curve = part as usize,
            Hot::LevelAuto => (running.values.n[0], running.values.n[2]) = ends(&running.counts[3]),
            Hot::Again => running.values = Values::of(running.effect, front, back),
            Hot::Preview => {
                running.preview = !running.preview;
                return self.show_effect();
            }
            _ => return,
        }
        self.effect_changed |= !matches!(hot, Hot::CurvePart(_));
    }

    // ---- how it looks ----

    pub fn draw_panel(&mut self, c: &mut Canvas, card: Rect) {
        self.ui.card(c, card);
        let title = match &self.panel {
            Some(Panel::Effect(running)) => running.effect.name,
            Some(Panel::Form(asked)) => match asked.form {
                Form::New => "New picture",
                Form::Resize => "Resize",
                Form::Canvas => "Canvas size",
                Form::Straighten => "Straighten",
                Form::Save => "Save",
                Form::Grow => "Grow selection",
                Form::Shrink => "Shrink selection",
                Form::Feather => "Soften selection",
            },
            None => return,
        };
        let (x, wide) = (card.x + EDGE, card.w - EDGE * 2.0);
        self.ui.text.draw(c, title, TITLE, (x, card.y + 26.0), Align::Left, theme::ink());
        let body = Rect::new(card.x, card.y + 46.0, card.w, card.h - 46.0 - 62.0);
        let scroll = self.panel_scroll;
        let mut high = 0.0;
        let first_hot = self.ui.hot.len();
        c.clipped(body, |c| {
            let y = body.y + 4.0 - scroll;
            high = if matches!(self.panel, Some(Panel::Effect(_))) { self.draw_knobs(c, (x, y), wide) } else { self.draw_form(c, (x, y), wide) } - y;
        });
        // What is scrolled away cannot be clicked.
        for (area, _) in &mut self.ui.hot[first_hot..] {
            let (top, end) = (area.y.max(body.y), area.bottom().min(body.bottom()));
            (area.y, area.h) = (top, (end - top).max(0.0));
        }
        self.panel_scroll = scroll.clamp(0.0, (high - body.h + 8.0).max(0.0));
        let y = card.bottom() - 48.0;
        if let Some(Panel::Effect(running)) = &self.panel {
            let (preview, busy) = (running.preview, !running.is_done);
            self.ui.glyph(c, Rect::new(card.right() - EDGE - 30.0, card.y + 11.0, 30.0, 30.0), if preview { "\u{E7B3}" } else { "\u{ED1A}" }, 14.0, Hot::Preview, false);
            self.ui.glyph(c, Rect::new(card.right() - EDGE - 62.0, card.y + 11.0, 30.0, 30.0), "\u{E72C}", 13.0, Hot::Again, false);
            if busy {
                c.fill(Rect::new(x, card.bottom() - 57.0, wide, 2.0), 1.0, theme::tint(0.4));
            }
        }
        let half = (wide - 10.0) / 2.0;
        self.ui.button(c, Rect::new(x, y, half, 32.0), "Cancel", Hot::Cancel, false);
        let done = match &self.panel {
            Some(Panel::Form(asked)) => match asked.form {
                Form::New => "Create",
                Form::Save => "Save",
                _ => "OK",
            },
            _ => "Apply",
        };
        self.ui.button(c, Rect::new(x + half + 10.0, y, half, 32.0), done, Hot::Done, true);
    }

    fn draw_knobs(&mut self, c: &mut Canvas, (x, mut y): (f32, f32), wide: f32) -> f32 {
        let Some(Panel::Effect(running)) = &self.panel else { return y };
        let (effect, n) = (running.effect, running.values.n.clone());
        let mut at = 0;
        for (i, knob) in effect.knobs.iter().enumerate() {
            let own = i as u8;
            match *knob {
                Knob::Slide { name, from, to, unit, .. } => {
                    self.ui.label(c, name, (x, y + 11.0));
                    let area = Rect::new(x + wide - 64.0, y, 64.0, 22.0);
                    self.ui.number(c, area, &shown(n[at], digits(from, to), unit), Hot::KnobNumber(own));
                    self.ui.slide(c, Rect::new(x, y + 22.0, wide, 24.0), part_of(n[at], from, to), Hot::Knob(own));
                    y += 54.0;
                }
                Knob::Switch { name, .. } => {
                    self.ui.label(c, name, (x, y + 14.0));
                    self.ui.switch(c, (x + wide - 28.0, y + 14.0), n[at] > 0.5, Hot::KnobSwitch(own), Rect::new(x, y, wide, 28.0));
                    y += 38.0;
                }
                Knob::Choice { name, of, .. } => {
                    self.ui.label(c, name, (x, y + 10.0));
                    let area = Rect::new(x, y + 22.0, wide, 28.0);
                    let letters: usize = of.iter().map(|one| one.len()).sum();
                    if of.len() <= 3 && letters < 30 {
                        self.ui.row(c, area, of, n[at] as usize, false, |part| Hot::KnobPart(own, part));
                    } else {
                        self.ui.list(c, area, of[n[at] as usize], Hot::KnobList(own));
                    }
                    y += 60.0;
                }
                Knob::Angle { name, .. } => {
                    self.ui.label(c, name, (x, y + 24.0));
                    self.ui.number(c, Rect::new(x + wide - 64.0, y + 13.0, 64.0, 22.0), &shown(n[at], 0, "°"), Hot::KnobNumber(own));
                    let dial = Rect::new(x + wide - 122.0, y, 48.0, 48.0);
                    self.ui.add(dial, Hot::KnobAngle(own));
                    c.fill(dial, 24.0, theme::shade(9));
                    c.stroke(dial, 24.0, 1.0, theme::shade(30));
                    let (sin, cos) = n[at].to_radians().sin_cos();
                    let (cx, cy) = dial.centre();
                    for step in 0..17 {
                        let far = step as f32;
                        c.fill(Rect::around(cx + cos * far, cy - sin * far, 1.8, 1.8), 0.9, theme::accent());
                    }
                    self.ui.knob(c, (cx + cos * 17.0, cy - sin * 17.0), 5.0);
                    y += 58.0;
                }
                Knob::Spot { name } => {
                    self.ui.label(c, name, (x, y + 10.0));
                    self.ui.label(c, "Drag it here", (x, y + 32.0));
                    self.ui.label(c, "or in the picture", (x, y + 48.0));
                    let pad = Rect::new(x + wide - 104.0, y, 104.0, 66.0);
                    self.ui.add(pad, Hot::KnobSpot(own));
                    c.fill(pad, 8.0, theme::shade(9));
                    c.stroke(pad, 8.0, 1.0, theme::shade(24));
                    let part = |n: f32| (n.clamp(-1.0, 1.0) + 1.0) / 2.0;
                    self.ui.knob(c, (pad.x + 8.0 + (pad.w - 16.0) * part(n[at]), pad.y + 8.0 + (pad.h - 16.0) * part(n[at + 1])), 5.5);
                    y += 78.0;
                }
                Knob::Colour { name, .. } => {
                    self.ui.label(c, name, (x, y + 14.0));
                    let area = Rect::new(x + wide - 44.0, y + 1.0, 44.0, 26.0);
                    self.ui.add(area, Hot::KnobColour(own));
                    self.ui.colour(c, area, 7.0, n[at] as u32 | 0xFF00_0000);
                    y += 36.0;
                    if self.aims_at == Target::Knob(own) {
                        y += self.picker(c, (x, y), wide, 96.0, false) + 14.0;
                    }
                }
                Knob::Seed => {
                    self.ui.button(c, Rect::new(x, y + 2.0, wide, 30.0), "Another arrangement", Hot::KnobSeed(own), false);
                    y += 42.0;
                }
                Knob::Curves => y = self.draw_curve(c, (x, y), wide),
                Knob::Levels => y = self.draw_levels(c, (x, y), wide, &n[at..at + 5]),
            }
            at += knob.count();
        }
        y
    }

    fn counts(&self, c: &mut Canvas, area: Rect, counts: &[u32; 256], color: kit::Color) {
        // The highest of all is often a single colour, which would make the rest invisible.
        let mut sorted = *counts;
        sorted.sort_unstable();
        let most = sorted[250].max(1) as f32;
        c.lines(area, |x| {
            let at = ((x / area.w * 256.0) as usize).min(255);
            let high = (counts[at] as f32 / most).min(1.0).sqrt() * (area.h - 2.0);
            (area.bottom() - high, high, color)
        });
    }

    fn draw_curve(&mut self, c: &mut Canvas, (x, y): (f32, f32), wide: f32) -> f32 {
        let Some(Panel::Effect(running)) = &self.panel else { return y };
        let (own, points) = (running.curve, running.values.curves[running.curve].clone());
        let counts = running.counts[[3, 2, 1, 0][own]];
        let color = [theme::ink(), kit::rgb(0xE5392F), kit::rgb(0x2E9E3A), kit::rgb(0x2F6FE0)][own];
        self.ui.row(c, Rect::new(x, y, wide, 28.0), &["All", "Red", "Green", "Blue"], own, false, Hot::CurvePart);
        let area = Rect::new(x, y + 40.0, wide, wide);
        self.ui.add(area, Hot::Curve);
        c.fill(area, 8.0, theme::shade(7));
        self.counts(c, area, &counts, color.fade(0.16));
        for i in 1..4 {
            let by = i as f32 * wide / 4.0;
            c.fill(Rect::new(area.x + by, area.y, 1.0, area.h), 0.0, theme::line());
            c.fill(Rect::new(area.x, area.y + by, area.w, 1.0), 0.0, theme::line());
        }
        c.stroke(area, 8.0, 1.0, theme::shade(30));
        let line: Vec<Point> = (0..=wide as i32).map(|i| (i as f32, (1.0 - through(&points, i as f32 / wide).clamp(0.0, 1.0)) * area.h)).collect();
        draw_line(c, area, &line, 1.8, color);
        points.iter().for_each(|(u, v)| self.ui.knob(c, (area.x + u * area.w, area.bottom() - v * area.h), 5.0));
        self.ui.label(c, "Right-click a point to take it away", (x, area.bottom() + 14.0));
        area.bottom() + 28.0
    }

    fn draw_levels(&mut self, c: &mut Canvas, (x, y): (f32, f32), wide: f32, n: &[f32]) -> f32 {
        let Some(Panel::Effect(running)) = &self.panel else { return y };
        let counts = running.counts[3];
        let area = Rect::new(x, y, wide, 96.0);
        c.fill(area, 8.0, theme::shade(7));
        self.counts(c, area, &counts, theme::muted());
        c.stroke(area, 8.0, 1.0, theme::shade(30));
        let middle = n[0] + (n[2] - n[0]) * 0.5f32.powf(n[1]);
        let line = |ui: &mut Ui, c: &mut Canvas, y: f32, places: &[(u8, f32, u32)]| {
            let ramp = Rect::new(x, y, wide, 10.0);
            c.lines(ramp, |x| {
                let grey = (x / wide * 255.0) as u32;
                (y, ramp.h, kit::rgb(grey << 16 | grey << 8 | grey))
            });
            c.stroke(ramp, 0.0, 1.0, theme::shade(30));
            for (own, at, colour) in places {
                let cx = x + at / 255.0 * wide;
                ui.add(Rect::around(cx, y + 9.0, 18.0, 26.0), Hot::Level(*own));
                ui.knob(c, (cx, y + 12.0), 6.5);
                c.fill(Rect::around(cx, y + 12.0, 7.0, 7.0), 3.5, kit::rgb(*colour));
            }
        };
        line(&mut self.ui, c, y + 104.0, &[(0, n[0], 0x000000), (2, n[2], 0xF4F4F4), (1, middle, 0x808080)]);
        self.ui.label(c, &format!("{} – {} – {}", shown(n[0], 0, ""), shown(n[1], 2, ""), shown(n[2], 0, "")), (x, y + 138.0));
        line(&mut self.ui, c, y + 160.0, &[(3, n[3], 0x000000), (4, n[4], 0xF4F4F4)]);
        self.ui.label(c, &format!("Becomes {} – {}", shown(n[3], 0, ""), shown(n[4], 0, "")), (x, y + 194.0));
        let auto = Rect::new(x, y + 212.0, wide, 30.0);
        self.ui.button(c, auto, "Find both ends", Hot::LevelAuto, false);
        y + 252.0
    }

    fn draw_form(&mut self, c: &mut Canvas, (x, mut y): (f32, f32), wide: f32) -> f32 {
        let Some(Panel::Form(asked)) = &self.panel else { return y };
        let (form, n, part, keep, anchor, choices, bytes) = (asked.form, asked.n, asked.part, asked.keep, asked.anchor, asked.choices, asked.bytes);
        let kind = crate::files::kind(&asked.path);
        let state = &self.tabs[self.at].editor.picture.state;
        let (old_w, old_h) = (state.w, state.h);
        let half = (wide - 10.0) / 2.0;
        if form == Form::Save {
            return self.draw_save(c, (x, y), wide, &kind, choices, bytes);
        }
        if matches!(form, Form::Grow | Form::Shrink | Form::Feather) {
            self.ui.label(c, "By", (x, y + 11.0));
            self.ui.number(c, Rect::new(x + wide - 64.0, y, 64.0, 22.0), &shown(n[0], 0, " px"), Hot::Field(0));
            self.ui.slide(c, Rect::new(x, y + 24.0, wide, 24.0), part_of(n[0], 1.0, 200.0), Hot::Quality);
            return y + 58.0;
        }
        if form == Form::Straighten {
            self.ui.label(c, "Angle", (x, y + 11.0));
            self.ui.number(c, Rect::new(x + wide - 64.0, y, 64.0, 22.0), &shown(n[0], 1, "°"), Hot::Field(0));
            self.ui.slide(c, Rect::new(x, y + 24.0, wide, 24.0), part_of(n[0], -45.0, 45.0), Hot::Quality);
            self.ui.label(c, "No empty corners", (x, y + 70.0));
            self.ui.switch(c, (x + wide - 28.0, y + 70.0), keep, Hot::Tick(0), Rect::new(x, y + 58.0, wide, 24.0));
            return y + 92.0;
        }
        if form == Form::New {
            self.ui.label(c, "Ready sizes", (x, y + 8.0));
            let known = SIZES.iter().find(|(_, w, h)| (*w as f32, *h as f32) == (n[0], n[1]));
            self.ui.list(c, Rect::new(x, y + 20.0, wide, 28.0), known.map_or("Own size", |(name, ..)| name), Hot::KnobList(0));
            y += 62.0;
        }
        if form == Form::Resize {
            self.ui.row(c, Rect::new(x, y, wide, 28.0), &["Pixels", "Percent"], part[0] as usize, false, |i| Hot::Part(0, i));
            y += 42.0;
        }
        let unit = if form == Form::Resize && part[0] == 1 { "%" } else { "px" };
        for (i, name) in ["Width", "Height"].into_iter().enumerate() {
            let left = x + i as f32 * (half + 10.0);
            self.ui.label(c, name, (left, y + 8.0));
            self.ui.field(c, Rect::new(left, y + 20.0, half, 30.0), &shown(n[i], 1, ""), Hot::Field(i as u8), unit);
        }
        y += 62.0;
        match form {
            Form::New => {
                self.ui.label(c, "Background", (x, y + 8.0));
                self.ui.row(c, Rect::new(x, y + 20.0, wide, 28.0), &["White", "Clear", "Color"], part[0] as usize, false, |i| Hot::Part(0, i));
                y += 60.0;
            }
            Form::Resize => {
                self.ui.label(c, "Keep the proportions", (x, y + 12.0));
                self.ui.switch(c, (x + wide - 28.0, y + 12.0), keep, Hot::Tick(0), Rect::new(x, y, wide, 24.0));
                self.ui.label(c, "Quality", (x, y + 44.0));
                self.ui.list(c, Rect::new(x, y + 56.0, wide, 28.0), Way::ALL[part[1] as usize].1, Hot::KnobList(1));
                y += 98.0;
            }
            _ => {
                self.ui.label(c, "The picture stays", (x, y + 8.0));
                let side = 30.0;
                for i in 0..9u8 {
                    let area = Rect::new(x + (i % 3) as f32 * (side + 4.0), y + 22.0 + (i / 3) as f32 * (side + 4.0), side, side);
                    let much = self.ui.add(area, Hot::Anchor(i));
                    c.fill(area, 7.0, if i == anchor { theme::accent() } else { theme::shade(12).towards(theme::shade(26), much) });
                }
                y += 136.0;
                self.ui.label(c, "New parts are", (x, y + 8.0));
                self.ui.row(c, Rect::new(x, y + 20.0, wide, 28.0), &["White", "Clear", "Color"], part[0] as usize, false, |i| Hot::Part(0, i));
                y += 60.0;
            }
        }
        if form != Form::New {
            let (w, h) = self.asked_size();
            self.ui.label(c, &format!("{old_w} × {old_h}  →  {w} × {h}"), (x, y + 10.0));
            y += 24.0;
        }
        y
    }

    fn draw_save(&mut self, c: &mut Canvas, (x, mut y): (f32, f32), wide: f32, kind: &str, choices: Choices, bytes: Option<usize>) -> f32 {
        if kind == "gif" {
            self.ui.label(c, "Colors", (x, y + 11.0));
            self.ui.number(c, Rect::new(x + wide - 64.0, y, 64.0, 22.0), &choices.colours.to_string(), Hot::Field(0));
            self.ui.slide(c, Rect::new(x, y + 24.0, wide, 24.0), (choices.colours as f32 - 2.0) / 254.0, Hot::Quality);
            self.ui.label(c, "Mix missing colors from dots", (x, y + 68.0));
            self.ui.switch(c, (x + wide - 28.0, y + 68.0), choices.dither, Hot::Tick(1), Rect::new(x, y + 56.0, wide, 24.0));
            y += 90.0;
        } else {
            self.ui.label(c, "Quality", (x, y + 11.0));
            self.ui.number(c, Rect::new(x + wide - 64.0, y, 64.0, 22.0), &shown(choices.quality as f32, 0, " %"), Hot::Field(0));
            self.ui.slide(c, Rect::new(x, y + 24.0, wide, 24.0), choices.quality as f32 / 100.0, Hot::Quality);
            y += 60.0;
        }
        let words = match bytes {
            Some(bytes) if bytes >= 1 << 20 => format!("The file gets {:.1} MB large", bytes as f32 / 1_048_576.0),
            Some(bytes) => format!("The file gets {} KB large", bytes.div_ceil(1024)),
            None => "Working…".into(),
        };
        self.ui.label(c, &words, (x, y + 10.0));
        y + 30.0
    }

    /// The size that is asked for, in pixels.
    pub fn asked_size(&self) -> (usize, usize) {
        let Some(Panel::Form(asked)) = &self.panel else { return (1, 1) };
        let state = &self.tabs[self.at].editor.picture.state;
        let is_part = asked.form == Form::Resize && asked.part[0] == 1;
        let one = |n: f32, old: usize| ((if is_part { n / 100.0 * old as f32 } else { n }).round().max(1.0) as usize).min(65_535);
        (one(asked.n[0], state.w), one(asked.n[1], state.h))
    }

    /// A number was written into a form.
    pub fn set_field(&mut self, at: u8, to: f32) {
        let state = &self.tabs[self.at].editor.picture.state;
        let ratio = state.h as f32 / state.w as f32;
        let Some(Panel::Form(asked)) = &mut self.panel else { return };
        match asked.form {
            Form::Save => self.set_quality(to),
            Form::Straighten => {
                asked.n[0] = to.clamp(-180.0, 180.0);
                return self.show_straight();
            }
            _ => {
                asked.n[at as usize] = to.clamp(0.1, 65_535.0);
                if asked.form == Form::Resize && asked.keep {
                    let by = if asked.part[0] == 1 { 1.0 } else if at == 0 { ratio } else { 1.0 / ratio };
                    asked.n[1 - at as usize] = if asked.part[0] == 1 { to } else { (to * by).round().max(1.0) };
                }
            }
        }
        self.weigh();
    }

    /// The slider of a form.
    pub fn drag_field(&mut self, x: f32) {
        let area = self.ui.area(Hot::Quality);
        let part = (x - area.x - 13.0) / (area.w - 26.0);
        let Some(Panel::Form(asked)) = &self.panel else { return };
        let to = match asked.form {
            Form::Save if crate::files::kind(&asked.path) == "gif" => (2.0 + part * 254.0).round(),
            Form::Save => (part * 100.0).round(),
            Form::Straighten => value_at(part, -45.0, 45.0, 1),
            _ => value_at(part, 1.0, 200.0, 0),
        };
        if asked.form == Form::Save {
            return self.set_quality(to);
        }
        self.set_field(0, to);
    }

    /// Without finding out the size of the file yet, which takes long for large pictures.
    fn set_quality(&mut self, to: f32) {
        let Some(Panel::Form(asked)) = &mut self.panel else { return };
        if crate::files::kind(&asked.path) == "gif" {
            asked.choices.colours = to.clamp(2.0, 256.0) as usize;
        } else {
            asked.choices.quality = to.clamp(1.0, 100.0) as u8;
        }
    }

    /// Finds out how large the file gets.
    pub fn weigh(&mut self) {
        let picture = &self.tabs[self.at].editor.picture;
        let Some(Panel::Form(asked)) = &mut self.panel else { return };
        if asked.form == Form::Save {
            asked.bytes = crate::files::bytes(&crate::files::kind(&asked.path), &picture.state, picture.whole(), &asked.choices, picture.dpi).ok().map(|bytes| bytes.len());
        }
    }
}

fn job<'a>(values: &'a Values, source: &'a [u32], area: Area, own: Area, stop: &'a AtomicBool) -> Job<'a> {
    Job { px: source, w: area.w(), h: area.h(), own: own.moved(-area.x0, -area.y0), values, stop }
}

fn run(running: &Running, stop: &AtomicBool) -> Vec<u32> {
    (running.effect.run)(&job(&running.values, &running.source, running.area, running.own, stop))
}

/// A line through many points, which count from the corner of `area`.
pub fn draw_line(c: &mut Canvas, area: Rect, points: &[Point], wide: f32, color: kit::Color) {
    let (real, scale) = (c.grow(area), c.scale);
    let pen = crate::path::Pen { wide: wide * scale, dash: Default::default(), ends: Default::default(), sharp: false };
    let points: Vec<Point> = points.iter().map(|(x, y)| (x * scale, y * scale)).collect();
    let mask = crate::path::line(&points, false, &pen).fill(Area::of(real.w.max(1.0) as usize, real.h.max(1.0) as usize), false);
    if !mask.is_empty() {
        c.clipped(area, |c| c.mask(&mask.a, mask.area.w() as i32, real.x as i32 + mask.area.x0, real.y as i32 + mask.area.y0, color));
    }
}

