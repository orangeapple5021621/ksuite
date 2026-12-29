//! The window: where everything is, and what the mouse and the keyboard do.

use crate::area::Area;
use crate::editor::{Editor, Grip, Key, Keys, Mark as Sign, Options, Tool};
use crate::effect::{Effect, Values};
use crate::files::{Choices, Found};
use crate::panel::{draw_line, Form, Made, Panel, SIZES};
use crate::path::Point;
use crate::picture::Picture;
use crate::sets::{self, Kind, Set, Taste};
use crate::side::{blends, Square, Thumbs, LAYER_WORK, WIDE};
use crate::sizes::Way;
use crate::stage::{Aim, Stage, LEAST, MOST};
use crate::ui::*;
use crate::work::{Do, MENUS};
use kit::menu::dropped;
use kit::popup::{self, Item, Mark};
use kit::window::{key_down, Pointer};
use kit::{theme, Align, Button, Canvas, Event, Hit, Input, Rect, Spring, Style, Win};
use std::collections::HashMap;
use std::path::PathBuf;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 1;
/// A thread has finished an effect.
pub const READY: u32 = WM_APP + 2;
/// Moves the line around what is chosen.
const ANTS: usize = 1;
const TIP: usize = 2;
/// How often the line around the selection moves, and the caret blinks.
const LINE: u32 = 125;
const CARET: u32 = 530;

const HEADER: f32 = 48.0;
const ROW: f32 = 40.0;
const FOOTER: f32 = 32.0;
const EDGE: f32 = 10.0;
const TOOLS: f32 = 88.0;
const RULER: f32 = 20.0;
const MENU: Style = Style::ui(13.0, 500);

/// Which colour the square of colours changes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Front,
    Back,
    Knob(u8),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    Close,
    Quit,
    /// What is pasted is larger than the picture.
    Larger,
    /// This kind of file has no layers.
    Layers,
}

pub struct Tab {
    pub id: usize,
    pub editor: Editor,
    pub aim: Aim,
    pub choices: Choices,
    /// It was said that the file may do without layers.
    pub may_flatten: bool,
    /// Follows the size of the window.
    fits: bool,
}

impl Tab {
    pub fn new(id: usize, picture: Picture) -> Self {
        Self { id, editor: Editor::new(picture), aim: Aim { zoom: 1.0, left: 0.0, top: 0.0 }, choices: Choices::default(), may_flatten: false, fits: true }
    }
}

pub struct Paint {
    pub tabs: Vec<Tab>,
    pub at: usize,
    pub next_tab: usize,
    pub taste: Taste,
    pub ui: Ui,
    stage: Stage,
    pub stage_area: Rect,
    zooming: Option<(f32, Point)>,
    pub hue: [f32; 3],
    pub square: Square,
    pub thumbs: Thumbs,
    pub aims_at: Target,
    pub layer_scroll: f32,
    pub step_scroll: f32,
    pub seen_step: (usize, usize, usize),
    pub panel: Option<Panel>,
    pub panel_scroll: f32,
    pub made: Made,
    pub next_round: u32,
    pub last_values: HashMap<&'static str, Values>,
    pub last_effect: Option<&'static Effect>,
    pub effect_changed: bool,
    pub after: Option<Ask>,
    question: Option<(Ask, Spring)>,
    pub pasting: Option<(Found, bool)>,
    pub saving: Option<PathBuf>,
    pub problem: Option<String>,
    mouse: Point,
    /// Where the hand took hold of the picture.
    panning: Option<(Point, Aim)>,
    /// The button that draws now, and whether it is the right one.
    pub drawing: Option<bool>,
    lifted: Option<(usize, f32, bool)>,
    tip: Option<Hot>,
    active: bool,
    maximised: bool,
    ticks: i32,
    /// How many milliseconds lie between two of them.
    ticking: Option<u32>,
    families: Vec<String>,
}

fn keys() -> Keys {
    Keys { shift: key_down(VK_SHIFT), ctrl: key_down(VK_CONTROL), alt: key_down(VK_MENU) }
}

/// What the footer says about a tool.
fn help(tool: Tool, o: &Options) -> &'static str {
    match tool {
        Tool::Rect | Tool::Ellipse => "Drag to select. Ctrl adds, Alt takes away, Shift keeps the sides equal.",
        Tool::Lasso => "Draw around what you want to select. Ctrl adds, Alt takes away.",
        Tool::Wand => "Click to select what looks alike. Shift selects it everywhere.",
        Tool::Move => "Drag to move. The handles change the size, the round one turns. Ctrl moves a copy.",
        Tool::MoveMask => "Moves the selection without the picture.",
        Tool::Zoom => "Click to zoom in, right-click to zoom out.",
        Tool::Hand => "Drag to move the view. Holding Space does the same with every tool.",
        Tool::Fill => "Click to fill. Shift fills everywhere, the right button takes the second color.",
        Tool::Gradient => "Drag from one color to the other. Both ends can be moved afterwards.",
        Tool::Brush | Tool::Pencil => "Draw. The right button takes the second color, Shift makes straight lines, Alt picks a color.",
        Tool::Eraser => "Makes transparent.",
        Tool::Pick => "Click to take a color, right-click for the second one.",
        Tool::Clone => "Ctrl and click where to copy from, then draw.",
        Tool::Recolour => "Draws the first color over the second one. Alt picks the first color.",
        Tool::Text => "Click and write. The handle below moves it, Esc is the end.",
        Tool::Line => "Drag a line, then bend it with its two middle points. Shift keeps to round angles.",
        Tool::Shape if o.shape == 0 => "Drag a shape. Shift keeps the sides equal.",
        Tool::Shape => "Drag a shape, then move, size or turn it. Enter is the end.",
    }
}

fn tip_of(hot: Hot, paint: &Paint) -> Option<String> {
    Some(match hot {
        Hot::Tool(tool) => {
            let (_, name, key) = Tool::ALL.iter().find(|(own, ..)| *own == tool)?;
            format!("{name}  ({key})")
        }
        Hot::Swap => "Swap the colors  (X)".into(),
        Hot::Front => "First color, for the left button".into(),
        Hot::Back => "Second color, for the right button".into(),
        Hot::Eye(_) => "Show or hide".into(),
        Hot::LayerDo(i) => LAYER_WORK.get(i as usize)?.1.into(),
        Hot::Undo => "Undo  (Ctrl+Z)".into(),
        Hot::Redo => "Do again  (Ctrl+Y)".into(),
        Hot::Row(set, i) => match set.kind() {
            Kind::Row(all) => all.get(i as usize)?.1.into(),
            _ => return None,
        },
        Hot::Switch(set) if set.glyph().is_some() => set.name().into(),
        Hot::Fit => "Fit the window  (Ctrl+B)".into(),
        Hot::ZoomNumber => "Click to write another size".into(),
        Hot::NewTab => "New picture  (Ctrl+N)".into(),
        Hot::Preview => "Compare with before".into(),
        Hot::Again => "Back to the start".into(),
        Hot::Tab(i) => paint.tabs.get(i)?.editor.picture.path.as_ref()?.to_string_lossy().into_owned(),
        Hot::Swatch(_) => "Left and right button take it, Ctrl puts your color here".into(),
        _ => return None,
    })
}

/// Half of the slider is for smaller, half for larger than it is.
fn zoom_part(zoom: f32) -> f32 {
    if zoom < 1.0 { 0.5 - (zoom.ln() / SMALL_END.ln()).min(1.0) / 2.0 } else { 0.5 + zoom.ln() / MOST.ln() / 2.0 }
}

const SMALL_END: f32 = 0.03;

fn zoom_of(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    if (part - 0.5).abs() < 0.02 {
        return 1.0;
    }
    if part < 0.5 { SMALL_END.powf(1.0 - part * 2.0) } else { MOST.powf(part * 2.0 - 1.0) }
}

impl Paint {
    pub fn new(taste: Taste) -> Self {
        let mut paint = Self {
            tabs: vec![Tab::new(0, Picture::blank(1280, 720, 0xFFFF_FFFF))],
            at: 0,
            next_tab: 0,
            taste,
            ui: Ui::default(),
            stage: Stage::default(),
            stage_area: Rect::new(0.0, 0.0, 800.0, 600.0),
            zooming: None,
            hue: [0.0, 0.0, 0.0],
            square: Square::default(),
            thumbs: Thumbs::default(),
            aims_at: Target::Front,
            layer_scroll: 0.0,
            step_scroll: 0.0,
            seen_step: (0, 0, 0),
            panel: None,
            panel_scroll: 0.0,
            made: Made::default(),
            next_round: 1,
            last_values: HashMap::new(),
            last_effect: None,
            effect_changed: false,
            after: None,
            question: None,
            pasting: None,
            saving: None,
            problem: None,
            mouse: (-1.0, -1.0),
            panning: None,
            drawing: None,
            lifted: None,
            tip: None,
            active: true,
            maximised: false,
            ticks: 0,
            ticking: None,
            families: Vec::new(),
        };
        paint.hue = crate::blend::to_hsv(paint.taste.options.front);
        paint
    }

    fn tab(&mut self) -> &mut Tab {
        &mut self.tabs[self.at]
    }

    fn picture_at(&self, x: f32, y: f32) -> Point {
        self.tabs[self.at].aim.counted().to_picture((x - self.stage_area.x, y - self.stage_area.y))
    }

    pub fn ask_first(&mut self, ask: Ask) {
        self.question = Some((ask, Spring { x: 0.0, v: 0.0, to: 1.0 }));
    }

    // ---- the view ----

    pub fn fit(&mut self) {
        self.fit_now();
    }

    pub fn fit_now(&mut self) {
        self.zooming = None;
        self.tab().fits = true;
        self.hold();
    }

    fn hold(&mut self) {
        let (area, scale) = (self.stage_area, kit::scale::now());
        let tab = &mut self.tabs[self.at];
        let (size, seen) = ((tab.editor.picture.state.w, tab.editor.picture.state.h), (area.w * scale, area.h * scale));
        tab.aim = if tab.fits { Aim::fitting(size, seen, 1.0) } else { tab.aim.held(size, seen) };
        tab.editor.zoom = tab.aim.counted().zoom;
    }

    pub fn zoom_to(&mut self, zoom: f32, at: Option<Point>) {
        let (area, tab) = (self.stage_area, &mut self.tabs[self.at]);
        tab.fits = false;
        self.zooming = Some((zoom.clamp(LEAST, MOST), at.unwrap_or((area.w / 2.0, area.h / 2.0))));
    }

    /// To the next good size.
    pub fn zoom_step(&mut self, by: i32, at: Option<Point>) {
        const STEPS: [f32; 25] = [0.01, 0.02, 0.03, 0.05, 0.08, 0.12, 0.16, 0.25, 0.33, 0.5, 0.66, 0.8, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0];
        let now = self.zooming.map_or(self.tabs[self.at].aim.zoom, |(goal, _)| goal);
        let next = if by > 0 { STEPS.iter().find(|step| **step > now * 1.01) } else { STEPS.iter().rev().find(|step| **step < now * 0.99) };
        if let Some(next) = next {
            self.zoom_to(*next, at);
        }
    }

    fn glide(&mut self, dt: f32) -> bool {
        let Some((goal, (x, y))) = self.zooming else { return false };
        let at = (x * kit::scale::now(), y * kit::scale::now());
        let now = self.tabs[self.at].aim.zoom;
        let next = now * (goal / now).powf(1.0 - (-dt * 24.0).exp());
        let is_there = (goal / next).ln().abs() < 0.004;
        let tab = self.tab();
        tab.aim = tab.aim.zoomed(if is_there { goal } else { next }, at);
        self.hold();
        if is_there {
            self.zooming = None;
        }
        !is_there
    }

    fn pan(&mut self, x: f32, y: f32) {
        let tab = self.tab();
        let zoom = tab.aim.counted().zoom;
        (tab.aim.left, tab.aim.top, tab.fits) = (tab.aim.left + x / zoom, tab.aim.top + y / zoom, false);
        self.hold();
    }

    // ---- tools ----

    pub fn take_tool(&mut self, tool: Tool) {
        if tool != self.taste.options.tool {
            self.commit();
            self.leave_panel();
            self.tab().editor.finish();
            self.taste.options.tool = tool;
        }
    }

    /// A setting is different: what is being drawn follows.
    pub fn changed_tool(&mut self) {
        self.tabs[self.at].editor.redraw(&self.taste.options);
    }

    fn put(&mut self, set: Set, to: f32) {
        if self.taste.options.get(set) != to {
            self.taste.options.put(set, to);
            self.changed_tool();
        }
    }

    fn swap(&mut self) {
        let o = &mut self.taste.options;
        (o.front, o.back) = (o.back, o.front);
        self.changed_tool();
    }

    // ---- writing in fields ----

    pub fn write_in(&mut self, hot: Hot, text: &str) {
        self.ui.typing = Some((hot, Input::new(text, text.len())));
    }

    /// Takes over what was written.
    pub fn commit(&mut self) {
        let Some((hot, input)) = self.ui.typing.take() else { return };
        let (text, number) = (input.text().trim().to_string(), number_in(input.text()));
        match hot {
            Hot::Hex => {
                let hex = text.trim_start_matches('#');
                let colour = u32::from_str_radix(hex, 16).ok();
                let alpha = self.target() & 0xFF00_0000;
                match (colour, hex.len()) {
                    (Some(colour), 6) => self.set_target(colour | if alpha == 0 { 0xFF00_0000 } else { alpha }),
                    (Some(colour), 8) => self.set_target(colour),
                    (Some(c), 3) => self.set_target(0xFF00_0000 | (c >> 8) * 0x11_0000 | (c >> 4 & 15) * 0x1100 | (c & 15) * 0x11),
                    _ => {}
                }
            }
            Hot::Name(at) if !text.is_empty() => {
                let picture = &mut self.tab().editor.picture;
                if picture.state.layers.get(at).is_some_and(|layer| layer.name != text) {
                    picture.state.layers[at].name = text;
                    picture.did("Rename layer", "\u{E8AC}");
                }
            }
            _ => {
                let Some(number) = number else { return };
                match hot {
                    Hot::Number(set) => self.put(set, number),
                    Hot::KnobNumber(i) => self.set_knob(i, 0, number),
                    Hot::LayerNumber => {
                        self.strength(number / 100.0);
                        self.did_strength();
                    }
                    Hot::ZoomNumber => self.zoom_to(number / 100.0, None),
                    Hot::Field(i) => self.set_field(i, number),
                    _ => {}
                }
            }
        }
    }

    /// Sizes in forms count at once, so that the other side can follow.
    fn typed(&mut self) {
        let Some((Hot::Field(i), input)) = &self.ui.typing else { return };
        let (i, number) = (*i, number_in(input.text()));
        if let (Some(number), Some(Panel::Form(asked))) = (number, &self.panel) {
            if asked.form != Form::Save {
                self.set_field(i, number);
            }
        }
    }

    fn strength(&mut self, part: f32) {
        let picture = &mut self.tab().editor.picture;
        let at = picture.state.at;
        let new = (part.clamp(0.0, 1.0) * 255.0).round() as u8;
        if picture.state.layers[at].strength != new {
            picture.state.layers[at].strength = new;
            picture.touch_all();
        }
    }

    fn did_strength(&mut self) {
        let picture = &mut self.tab().editor.picture;
        let at = picture.state.at;
        if picture.before().layers[at].strength != picture.state.layers[at].strength {
            picture.did("Layer strength", "\u{E7B3}");
        }
    }

    // ---- the mouse ----

    fn down(&mut self, win: Win, button: Button, x: f32, y: f32, twice: bool) {
        let (hot, right) = (self.ui.at(x, y), button == Button::Right);
        self.tip = None;
        if self.question.is_some() {
            if let (Some(Hot::Answer(i)), false) = (hot, right) {
                self.answer(win, i);
            }
            return;
        }
        if self.ui.typing.as_ref().is_some_and(|(own, _)| Some(*own) != hot) {
            self.commit();
        }
        self.problem = None;
        if button == Button::Middle {
            if let Some(Hot::Tab(at)) = hot {
                return self.close_tab(win, at);
            }
        }
        let Some(hot) = hot else { return };
        if matches!(hot, Hot::Stage) {
            return self.press_stage(win, button, x, y);
        }
        if !matches!(button, Button::Left | Button::Right) {
            return;
        }
        self.ui.held = Some(hot);
        match hot {
            Hot::Swatch(i) => {
                let colour = self.taste.colours[i as usize];
                if key_down(VK_CONTROL) {
                    self.taste.colours[i as usize] = self.target();
                } else if right {
                    self.taste.options.back = colour;
                    self.changed_tool();
                } else {
                    self.set_target(colour);
                }
            }
            Hot::Curve if right => {
                self.ui.held = None;
                self.drop_point(x, y);
            }
            Hot::Layer(i) if right => {
                self.pick_layer(i);
                self.ui.held = None;
                self.menu(win, 3, win.screen(x, y));
            }
            _ if right => self.ui.held = None,
            Hot::Square | Hot::Hue | Hot::Alpha => self.drag_colour(hot, x, y),
            Hot::Slide(_) | Hot::LayerSlide | Hot::ZoomSlide => self.slide(hot, x),
            Hot::Knob(_) | Hot::KnobAngle(_) | Hot::KnobSpot(_) | Hot::Curve | Hot::Level(_) => self.drag_knob(hot, x, y, true),
            Hot::Quality => self.drag_field(x),
            Hot::Layer(i) if twice => {
                let name = self.tabs[self.at].editor.picture.state.layers[i].name.clone();
                self.ui.held = None;
                self.write_in(Hot::Name(i), &name);
            }
            Hot::Layer(i) => {
                self.pick_layer(i);
                self.lifted = Some((i, y, false));
            }
            Hot::Tab(at) => self.go_to(at),
            Hot::Menu(i) => {
                let area = self.ui.area(hot);
                self.menu(win, i, win.screen(area.x, area.bottom() + 4.0));
                self.ui.held = None;
            }
            Hot::List(_) | Hot::LayerHow | Hot::KnobList(_) => {
                self.lists(win, hot);
                self.ui.held = None;
            }
            Hot::Number(_) | Hot::KnobNumber(_) | Hot::LayerNumber | Hot::ZoomNumber | Hot::Field(_) | Hot::Hex | Hot::Name(_) => {
                self.ui.held = None;
                self.click_field(hot, x);
            }
            _ => {}
        }
        if self.ui.held.is_some() {
            win.capture(true);
        }
    }

    fn pick_layer(&mut self, at: usize) {
        let editor = &mut self.tab().editor;
        if editor.picture.state.at != at {
            self.leave_panel();
            let editor = &mut self.tab().editor;
            editor.finish();
            editor.picture.state.at = at;
        }
    }

    fn click_field(&mut self, hot: Hot, x: f32) {
        let area = self.ui.area(hot);
        if let Some((_, input)) = self.ui.typing.as_mut().filter(|(own, _)| *own == hot) {
            return input.click(&mut self.ui.text, SMALL, area.x + 8.0, x);
        }
        let text = match hot {
            Hot::Number(set) => shown(self.taste.options.get(set), 2, ""),
            Hot::KnobNumber(i) => shown(self.knob_number(i), 2, ""),
            Hot::LayerNumber => shown(self.tabs[self.at].editor.picture.state.layer().strength as f32 / 2.55, 0, ""),
            Hot::ZoomNumber => shown(self.tabs[self.at].aim.zoom * 100.0, 1, ""),
            Hot::Hex => {
                let colour = self.target();
                if colour >> 24 == 255 { format!("{:06X}", colour & 0xFF_FFFF) } else { format!("{colour:08X}") }
            }
            Hot::Field(i) => match &self.panel {
                Some(Panel::Form(asked)) if asked.form == Form::Save => if crate::files::kind(&asked.path) == "gif" { asked.choices.colours.to_string() } else { asked.choices.quality.to_string() },
                Some(Panel::Form(asked)) => shown(asked.n[i as usize & 1], 1, ""),
                _ => return,
            },
            _ => return,
        };
        self.write_in(hot, &text);
    }

    fn slide(&mut self, hot: Hot, x: f32) {
        let area = self.ui.area(hot);
        let part = ((x - area.x - 13.0) / (area.w - 26.0)).clamp(0.0, 1.0);
        match hot {
            Hot::Slide(set) => {
                if let Kind::Number(from, to, _, digits) = set.kind() {
                    self.put(set, value_at(part, from, to, digits));
                }
            }
            Hot::LayerSlide => self.strength(part),
            Hot::ZoomSlide => {
                self.zoom_to(zoom_of(part), None);
                self.glide(1.0);
            }
            _ => {}
        }
    }

    fn press_stage(&mut self, win: Win, button: Button, x: f32, y: f32) {
        let (at, tool) = (self.picture_at(x, y), self.taste.options.tool);
        let inner = (x - self.stage_area.x, y - self.stage_area.y);
        let holds = button == Button::Middle || key_down(VK_SPACE) || tool == Tool::Hand;
        if holds {
            (self.panning, self.zooming) = (Some(((x, y), self.tabs[self.at].aim)), None);
            return win.capture(true);
        }
        let right = match button {
            Button::Left => false,
            Button::Right => true,
            _ => return,
        };
        if let Some(Panel::Effect(_)) = self.panel {
            if let Some((knob, _)) = self.spot() {
                self.set_spot(knob, at);
                self.ui.held = Some(Hot::KnobSpot(knob));
                self.drawing = Some(right);
                win.capture(true);
            }
            return;
        }
        if self.panel.is_some() {
            return;
        }
        if tool == Tool::Zoom {
            return self.zoom_step(if right { -1 } else { 1 }, Some(inner));
        }
        if self.drawing.is_some() {
            return;
        }
        let tab = &mut self.tabs[self.at];
        if !tab.editor.picture.state.layer().visible && !tool.is_select() && !matches!(tool, Tool::Pick | Tool::MoveMask) {
            self.problem = Some("This layer is hidden. Click its eye to draw on it.".into());
            return;
        }
        self.drawing = Some(right);
        tab.editor.press(&mut self.taste.options, at, right, keys());
        win.capture(true);
    }

    fn moved(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if let Some(((from_x, from_y), aim)) = self.panning {
            let tab = self.tab();
            let zoom = aim.counted().zoom;
            (tab.aim.left, tab.aim.top, tab.fits) = (aim.left + (from_x - x) / zoom, aim.top + (from_y - y) / zoom, false);
            return self.hold();
        }
        if self.drawing.is_some() {
            let at = self.picture_at(x, y);
            if let Some(Hot::KnobSpot(knob)) = self.ui.held {
                return self.set_spot(knob, at);
            }
            return self.tabs[self.at].editor.drag(&mut self.taste.options, at, keys());
        }
        match self.ui.held {
            Some(hot @ (Hot::Square | Hot::Hue | Hot::Alpha)) => self.drag_colour(hot, x, y),
            Some(hot @ (Hot::Slide(_) | Hot::LayerSlide | Hot::ZoomSlide)) => self.slide(hot, x),
            Some(hot @ (Hot::Knob(_) | Hot::KnobAngle(_) | Hot::KnobSpot(_) | Hot::Curve | Hot::Level(_))) => self.drag_knob(hot, x, y, false),
            Some(Hot::Quality) => self.drag_field(x),
            Some(Hot::Layer(_)) => self.drag_layer(y),
            _ => {}
        }
    }

    fn drag_layer(&mut self, y: f32) {
        let Some((from, start, moved)) = self.lifted else { return };
        if !moved && (y - start).abs() < 8.0 {
            return;
        }
        let to = self.layer_at(y);
        self.lifted = Some((to, start, true));
        if to != from {
            let editor = &mut self.tab().editor;
            editor.finish();
            editor.picture.move_layer(from, to);
        }
    }

    fn up(&mut self, win: Win, x: f32, y: f32) {
        win.capture(false);
        self.panning = None;
        let held = self.ui.held.take();
        if self.drawing.take().is_some() {
            if held.is_none() {
                let at = self.picture_at(x, y);
                self.tabs[self.at].editor.release(&mut self.taste.options, at, keys());
            }
            return;
        }
        if let Some((_, _, true)) = self.lifted.take() {
            self.tab().editor.picture.did("Move layer", "\u{E8CB}");
        }
        let Some(hot) = held else { return };
        match hot {
            Hot::LayerSlide => return self.did_strength(),
            Hot::Quality => return self.weigh(),
            _ => {}
        }
        if self.ui.at(x, y) == Some(hot) {
            self.click(win, hot);
        }
    }

    fn click(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::CloseTab(at) => self.close_tab(win, at),
            Hot::NewTab => self.work(win, Do::New),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Maximise => win.command(if win.maximised() { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Close => self.quit(win),
            Hot::Tool(tool) => self.take_tool(tool),
            Hot::Switch(set) => self.put(set, 1.0 - self.taste.options.get(set)),
            Hot::Row(set, i) => self.put(set, i as f32),
            Hot::Front => self.aims_at = Target::Front,
            Hot::Back => self.aims_at = Target::Back,
            Hot::Swap => self.swap(),
            Hot::Eye(i) => {
                let editor = &mut self.tab().editor;
                editor.finish();
                let layer = &mut editor.picture.state.layers[i];
                layer.visible = !layer.visible;
                let name = if layer.visible { "Show layer" } else { "Hide layer" };
                editor.picture.touch_all();
                editor.picture.did(name, "\u{E7B3}");
            }
            Hot::LayerDo(i) => self.work(win, [Do::AddLayer, Do::Double, Do::Up, Do::Lower, Do::Merge, Do::Remove][i as usize]),
            Hot::Step(i) => {
                let editor = &mut self.tab().editor;
                editor.finish();
                editor.picture.go(i);
            }
            Hot::Undo => self.work(win, Do::Undo),
            Hot::Redo => self.work(win, Do::Redo),
            Hot::KnobSwitch(_) | Hot::KnobPart(..) | Hot::KnobSeed(_) | Hot::KnobColour(_) | Hot::CurvePart(_) | Hot::LevelAuto | Hot::Again | Hot::Preview => self.click_knob(hot),
            Hot::Part(row, part) => {
                let (w, h) = {
                    let state = &self.tabs[self.at].editor.picture.state;
                    (state.w as f32, state.h as f32)
                };
                if let Some(Panel::Form(asked)) = &mut self.panel {
                    if asked.form == Form::Resize && asked.part[row as usize] != part {
                        asked.n = if part == 1 { [asked.n[0] / w * 100.0, asked.n[1] / h * 100.0] } else { [(asked.n[0] * w / 100.0).round(), (asked.n[1] * h / 100.0).round()] };
                    }
                    asked.part[row as usize] = part;
                }
            }
            Hot::Tick(which) => {
                if let Some(Panel::Form(asked)) = &mut self.panel {
                    if which == 0 { asked.keep = !asked.keep } else { asked.choices.dither = !asked.choices.dither }
                }
                self.show_straight();
                self.weigh();
            }
            Hot::Anchor(i) => {
                if let Some(Panel::Form(asked)) = &mut self.panel {
                    asked.anchor = i;
                }
            }
            Hot::Cancel => self.leave_panel(),
            Hot::Done => self.done(win),
            Hot::ZoomOut => self.work(win, Do::Out),
            Hot::ZoomIn => self.work(win, Do::In),
            Hot::Fit => self.fit(),
            _ => {}
        }
    }

    fn done(&mut self, win: Win) {
        self.commit();
        match &self.panel {
            Some(Panel::Effect(_)) => {
                if std::mem::take(&mut self.effect_changed) {
                    self.run_effect(win);
                }
                self.apply_effect(win);
            }
            Some(Panel::Form(_)) => self.form_done(win),
            None => {}
        }
    }

    // ---- menus ----

    fn menu(&mut self, win: Win, which: u8, at: windows::Win32::Foundation::POINT) {
        if let Some(id) = popup::show(win, at, self.menu_items(which)) {
            self.picked(win, id);
        }
    }

    fn lists(&mut self, win: Win, hot: Hot) {
        let area = self.ui.area(hot);
        let names: Vec<String> = match hot {
            Hot::List(Set::Family) => {
                if self.families.is_empty() {
                    self.families = crate::letters::families();
                }
                self.families.clone()
            }
            Hot::List(set) => match set.kind() {
                Kind::List(names) => names.iter().map(|name| name.to_string()).collect(),
                _ => return,
            },
            Hot::LayerHow => blends().map(String::from).collect(),
            Hot::KnobList(i) => match (self.knob(i), &self.panel) {
                (Some(crate::effect::Knob::Choice { of, .. }), _) => of.iter().map(|name| name.to_string()).collect(),
                (_, Some(Panel::Form(_))) if i == 0 => SIZES.iter().map(|(name, ..)| name.to_string()).collect(),
                _ => Way::ALL.iter().map(|(_, name)| name.to_string()).collect(),
            },
            _ => return,
        };
        let state = &self.tabs[self.at].editor.picture.state;
        let own = match hot {
            Hot::List(Set::Family) => names.iter().position(|name| *name == self.taste.options.font.family).unwrap_or(0),
            Hot::List(set) => self.taste.options.get(set) as usize,
            Hot::LayerHow => blends().position(|name| name == state.layer().how.name()).unwrap_or(0),
            Hot::KnobList(i) => match &self.panel {
                Some(Panel::Form(asked)) if i == 0 => SIZES.iter().position(|(_, w, h)| (*w as f32, *h as f32) == (asked.n[0], asked.n[1])).unwrap_or(usize::MAX),
                Some(Panel::Form(asked)) => asked.part[1] as usize,
                _ => self.knob_number(i) as usize,
            },
            _ => 0,
        };
        let items = names.iter().enumerate().map(|(i, name)| Item::new(i as u32 + 1, name.clone()).mark(Mark::Dot, i == own)).collect();
        let Some(picked) = popup::show(win, win.screen(area.x, area.bottom() + 4.0), items).map(|id| id as usize - 1) else { return };
        match hot {
            Hot::List(Set::Family) => {
                self.taste.options.font.family = names[picked].clone();
                self.changed_tool();
            }
            Hot::List(set) => self.put(set, picked as f32),
            Hot::LayerHow => {
                let picture = &mut self.tab().editor.picture;
                let at = picture.state.at;
                let how = crate::blend::Blend::ALL[picked].0;
                if picture.state.layers[at].how != how {
                    picture.state.layers[at].how = how;
                    picture.touch_all();
                    picture.did("Layer blend", "\u{E8CB}");
                }
            }
            Hot::KnobList(i) => match &mut self.panel {
                Some(Panel::Form(asked)) if i == 0 => {
                    asked.ready_size(picked);
                    self.ui.typing = None;
                }
                Some(Panel::Form(asked)) => asked.part[1] = picked as u8,
                _ => self.set_knob(i, 0, picked as f32),
            },
            _ => {}
        }
    }

    fn answer(&mut self, win: Win, which: u8) {
        let Some((ask, _)) = self.question.take() else { return };
        match (ask, which) {
            (Ask::Close | Ask::Quit, 0) => {
                self.after = Some(ask);
                if self.save(win, false) {
                    self.after = None;
                    if ask == Ask::Close { self.close_tab(win, self.at) } else { self.quit(win) }
                }
            }
            (Ask::Close, 1) => self.drop_tab(win, self.at),
            (Ask::Quit, 1) => {
                // Said once for each picture; it counts as saved from here on.
                self.tab().editor.picture.was_saved();
                self.quit(win);
            }
            (Ask::Larger, 0) => {
                let Some((found, as_layer)) = self.pasting.take() else { return };
                let picture = &mut self.tab().editor.picture;
                let (w, h) = (picture.state.w.max(found.w) as i32, picture.state.h.max(found.h) as i32);
                picture.state.cut(Area::new(0, 0, w, h), 0xFFFF_FFFF);
                picture.touch_all();
                picture.did("Canvas size", "\u{E799}");
                self.fit();
                self.place(found, as_layer);
            }
            (Ask::Larger, 1) => {
                if let Some((found, as_layer)) = self.pasting.take() {
                    self.place(found, as_layer);
                }
            }
            (Ask::Layers, 0) => {
                let Some(mut path) = self.saving.take() else { return };
                path.set_extension("ora");
                self.go_on(win, &path);
            }
            (Ask::Layers, 1) => {
                let Some(path) = self.saving.take() else { return };
                self.tab().may_flatten = true;
                self.go_on(win, &path);
            }
            _ => (self.pasting, self.saving, self.after) = (None, None, None),
        }
    }

    /// Saves after a question, and then does what was wanted before it.
    fn go_on(&mut self, win: Win, path: &std::path::Path) {
        if self.save_to(path, true) {
            match self.after.take() {
                Some(Ask::Close) => self.close_tab(win, self.at),
                Some(Ask::Quit) => self.quit(win),
                _ => {}
            }
        }
    }

    // ---- the keyboard ----

    fn key(&mut self, win: Win, key: u16) {
        let (own, held) = (VIRTUAL_KEY(key), keys());
        if self.question.is_some() {
            match own {
                VK_RETURN => self.answer(win, 0),
                VK_ESCAPE => self.answer(win, 9),
                _ => {}
            }
            return;
        }
        if let Some((hot, input)) = &mut self.ui.typing {
            let hot = *hot;
            match own {
                VK_RETURN if self.panel.is_some() && matches!(hot, Hot::Field(_)) => self.done(win),
                VK_RETURN => self.commit(),
                VK_ESCAPE if matches!(hot, Hot::Field(_)) => self.leave_panel(),
                VK_ESCAPE => self.ui.typing = None,
                VK_TAB => {
                    self.commit();
                    let next = match hot {
                        Hot::Field(i) => Hot::Field(1 - i.min(1)),
                        other => other,
                    };
                    if self.ui.hot.iter().any(|(_, hot)| *hot == next) {
                        self.click_field(next, 0.0);
                    }
                }
                _ => {
                    input.key(key);
                    self.typed();
                }
            }
            return;
        }
        if held.ctrl {
            let writes = self.tab().editor.is_writing();
            let wanted = Self::shortcut(key, held.shift, held.alt);
            // While writing, a few of them are about the text.
            if !(writes && matches!(wanted, Some(Do::All) | None)) {
                if writes && matches!(wanted, Some(Do::Cut)) {
                    if let Some(text) = self.tab().editor.marked_text() {
                        kit::input::copy(&text);
                        self.tabs[self.at].editor.key(&self.taste.options, Key::Delete, Keys::default());
                    }
                    return;
                }
                if let Some(work) = wanted {
                    self.work(win, work);
                }
                if wanted.is_some() {
                    return;
                }
            }
        }
        match own {
            VK_RETURN if self.panel.is_some() => return self.done(win),
            VK_ESCAPE if self.panel.is_some() => return self.leave_panel(),
            VK_F2 => return self.work(win, Do::Rename),
            _ => {}
        }
        if self.panel.is_some() {
            return;
        }
        let for_draft = match own {
            VK_LEFT => Some(Key::Left),
            VK_RIGHT => Some(Key::Right),
            VK_UP => Some(Key::Up),
            VK_DOWN => Some(Key::Down),
            VK_HOME => Some(Key::Home),
            VK_END => Some(Key::End),
            VK_BACK => Some(Key::Back),
            VK_DELETE => Some(Key::Delete),
            VK_RETURN => Some(Key::Enter),
            VK_A if held.ctrl => Some(Key::All),
            _ => None,
        };
        let taste = &self.taste.options;
        if for_draft.is_some_and(|key| self.tabs[self.at].editor.key(taste, key, held)) {
            return;
        }
        if self.tab().editor.is_writing() {
            if own == VK_ESCAPE {
                self.tab().editor.finish();
            }
            return;
        }
        let is_chosen = self.tab().editor.picture.state.chosen.is_some();
        match own {
            VK_ESCAPE => {
                if self.tab().editor.has_draft() { self.tab().editor.finish() } else if is_chosen { self.work(win, Do::Nothing) }
            }
            VK_DELETE if is_chosen => self.work(win, Do::Erase),
            VK_BACK if is_chosen => self.work(win, Do::Fill),
            VK_OEM_4 | VK_OEM_6 => {
                let (size, down) = (self.taste.options.size, own == VK_OEM_4);
                let step = if held.ctrl { 5.0 } else { (size * 0.1).max(1.0).round() };
                self.put(Set::Size, (size + if down { -step } else { step }).max(1.0));
            }
            _ if held.ctrl || held.alt => {}
            VK_X => self.swap(),
            _ => {
                if let Some(letter) = char::from_u32(key as u32).filter(char::is_ascii_uppercase) {
                    self.tool_key(letter);
                }
            }
        }
    }

    fn wheel(&mut self, turns: f32) {
        let (x, y) = self.mouse;
        if self.question.is_some() {
            return;
        }
        if self.stage_area.has(x, y) {
            let inner = (x - self.stage_area.x, y - self.stage_area.y);
            return match () {
                _ if key_down(VK_CONTROL) => self.zoom_step(turns.signum() as i32, Some(inner)),
                _ if key_down(VK_SHIFT) => self.pan(-turns * 90.0, 0.0),
                _ => self.pan(0.0, -turns * 90.0),
            };
        }
        match self.ui.at(x, y) {
            Some(Hot::Slide(set) | Hot::Number(set)) => {
                if let Kind::Number(from, to, _, digits) = set.kind() {
                    let step = if digits > 0 { 0.05 } else { (self.taste.options.get(set).abs() * 0.05).max(1.0).round() };
                    self.put(set, (self.taste.options.get(set) + turns * step).clamp(from, to));
                }
            }
            _ if self.panel.is_some() => self.panel_scroll -= turns * 60.0,
            Some(Hot::Step(_)) => self.step_scroll -= turns * 60.0,
            _ => self.layer_scroll -= turns * 60.0,
        }
    }

    // ---- how it looks ----

    fn header(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0;
        let mut x = EDGE;
        for (i, name) in MENUS.iter().enumerate() {
            let wide = self.ui.text.width(name, MENU) + 20.0;
            self.ui.word(c, Rect::new(x, y - 14.0, wide, 28.0), name, Hot::Menu(i as u8), false);
            x += wide;
        }
        for (i, (glyph, hot)) in [("\u{E921}", Hot::Minimise), (if self.maximised { "\u{E923}" } else { "\u{E922}" }, Hot::Maximise), ("\u{E8BB}", Hot::Close)].into_iter().enumerate() {
            self.ui.glyph(c, Rect::around(w - 94.0 + i as f32 * 34.0, y, 30.0, 30.0), glyph, 10.5, hot, false);
        }
        let room = w - 120.0 - x - 14.0 - 34.0;
        let count = self.tabs.len() as f32;
        let wide = (room / count - 6.0).clamp(40.0, 190.0);
        x += 14.0;
        for i in 0..self.tabs.len() {
            let area = Rect::new(x, y - 15.0, wide, 30.0);
            if area.right() > w - 130.0 {
                break;
            }
            let much = self.ui.add(area, Hot::Tab(i));
            let is_own = i == self.at;
            if is_own {
                c.shadow(area, 9.0, 6.0, kit::rgba(0x000000, 22));
                c.fill(area, 9.0, theme::card());
            } else {
                c.fill(area, 9.0, theme::shade(8).towards(theme::shade(20), much));
            }
            let picture = &self.tabs[i].editor.picture;
            let is_saved = picture.is_saved();
            let ink = if is_own { theme::ink() } else { theme::muted() };
            self.ui.text.draw_fit(c, &picture.name.clone(), if is_own { BUTTON } else { SMALL }, (x + 12.0, y), wide - 40.0, ink);
            let end = Rect::around(area.right() - 15.0, y, 20.0, 20.0);
            if is_saved || self.ui.over == Some(Hot::CloseTab(i)) || much > 0.5 {
                self.ui.glyph(c, end, "\u{E8BB}", 8.5, Hot::CloseTab(i), false);
            } else {
                self.ui.add(end, Hot::CloseTab(i));
                c.fill(Rect::around(end.centre().0, y, 7.0, 7.0), 3.5, theme::accent());
            }
            x += wide + 6.0;
        }
        self.ui.glyph(c, Rect::new(x, y - 14.0, 28.0, 28.0), "\u{E710}", 11.0, Hot::NewTab, false);
    }

    /// How much room a setting takes in the row.
    fn width_of(&mut self, set: Set, slides: bool) -> f32 {
        let name = self.ui.text.width(set.name(), SMALL);
        match set.kind() {
            Kind::Number(..) if slides && !matches!(set, Set::FixW | Set::FixH) => name + 8.0 + 92.0 + 52.0,
            Kind::Number(..) => name + 8.0 + 52.0,
            Kind::Switch if set.glyph().is_some() => if set == Set::Strike { 28.0 } else { 14.0 },
            Kind::Switch => name + 35.0,
            Kind::List(names) => {
                let own = names.get(self.taste.options.get(set) as usize).copied().unwrap_or_default();
                name + 8.0 + (self.ui.text.width(own, SMALL) + 38.0).clamp(84.0, 170.0)
            }
            Kind::Row(all) => all.len() as f32 * 30.0,
            Kind::Font => 160.0,
        }
    }

    fn settings(&mut self, c: &mut Canvas, area: Rect) {
        let tool = self.taste.options.tool;
        let y = area.centre().1;
        let mut x = area.x;
        crate::icons::draw(c, tool, (x + 12.0, y), theme::accent());
        x += 32.0;
        x += self.ui.text.draw(c, tool.name(), BUTTON, (x, y), Align::Left, theme::ink()) + 18.0;
        let all = sets::of(tool, &self.taste.options);
        // Without the sliders in narrow windows. The numbers can still be written, or changed with the wheel.
        let slides = x + all.iter().map(|set| self.width_of(*set, true) + 16.0).sum::<f32>() < area.right() + 16.0;
        for set in all {
            if x + self.width_of(set, slides) > area.right() {
                break;
            }
            let value = self.taste.options.get(set);
            match set.kind() {
                Kind::Number(from, to, unit, digits) => {
                    x += self.ui.label(c, set.name(), (x, y)) + 8.0;
                    if slides && !matches!(set, Set::FixW | Set::FixH) {
                        self.ui.slide(c, Rect::new(x, y - 12.0, 84.0, 24.0), part_of(value, from, to), Hot::Slide(set));
                        x += 92.0;
                    }
                    let wide = 52.0;
                    self.ui.number(c, Rect::new(x, y - 11.0, wide, 22.0), &shown(value, digits, unit), Hot::Number(set));
                    x += wide;
                }
                Kind::Switch => match set.glyph() {
                    Some(glyph) => {
                        self.ui.glyph(c, Rect::new(x, y - 13.0, 26.0, 26.0), glyph, 13.0, Hot::Switch(set), value > 0.5);
                        x += 28.0;
                        // These belong together.
                        x -= if matches!(set, Set::Strike) { 0.0 } else { 14.0 };
                    }
                    None => {
                        let wide = self.ui.text.width(set.name(), SMALL);
                        self.ui.switch(c, (x, y), value > 0.5, Hot::Switch(set), Rect::new(x, y - 13.0, wide + 36.0, 26.0));
                        self.ui.label(c, set.name(), (x + 35.0, y));
                        x += wide + 35.0;
                    }
                },
                Kind::List(names) => {
                    x += self.ui.label(c, set.name(), (x, y)) + 8.0;
                    let name = names.get(value as usize).copied().unwrap_or_default();
                    let wide = (self.ui.text.width(name, SMALL) + 38.0).clamp(84.0, 170.0);
                    self.ui.list(c, Rect::new(x, y - 13.0, wide, 26.0), name, Hot::List(set));
                    x += wide;
                }
                Kind::Row(all) => {
                    let signs: Vec<&str> = all.iter().map(|(sign, _)| *sign).collect();
                    let wide = signs.len() as f32 * 30.0;
                    self.ui.row(c, Rect::new(x, y - 13.0, wide, 26.0), &signs, value as usize, true, |i| Hot::Row(set, i));
                    x += wide;
                }
                Kind::Font => {
                    let family = self.taste.options.font.family.clone();
                    self.ui.list(c, Rect::new(x, y - 13.0, 160.0, 26.0), &family, Hot::List(set));
                    x += 160.0;
                }
            }
            x += 16.0;
        }
    }

    fn tools(&mut self, c: &mut Canvas, card: Rect) {
        self.ui.card(c, card);
        let own = self.taste.options.tool;
        for (i, (tool, ..)) in Tool::ALL.iter().enumerate() {
            let area = Rect::new(card.x + 7.0 + (i % 2) as f32 * 38.0, card.y + 7.0 + (i / 2) as f32 * 37.0, 36.0, 35.0);
            self.ui.tool(c, area, *tool, *tool == own);
        }
    }

    fn footer(&mut self, c: &mut Canvas, area: Rect) {
        let y = area.centre().1;
        let tab = &self.tabs[self.at];
        let (zoom, state) = (tab.aim.zoom, &tab.editor.picture.state);
        let (w, h) = (state.w, state.h);
        let chosen = match (tab.editor.frame(self.taste.options.tool).filter(|_| tab.editor.has_draft()), &state.chosen) {
            (Some(frame), _) => {
                let turned = if frame.angle == 0.0 { String::new() } else { format!("   {}", shown(-frame.angle.to_degrees(), 1, "°")) };
                Some(format!("{} × {}{turned}", (frame.half.0.abs() * 2.0).round(), (frame.half.1.abs() * 2.0).round()))
            }
            (None, Some(mask)) => Some(format!("{} × {}", mask.area.w(), mask.area.h())),
            _ => None,
        };
        let mut x = area.right();
        self.ui.glyph(c, Rect::new(x - 26.0, y - 13.0, 26.0, 26.0), "\u{E9A6}", 12.0, Hot::Fit, false);
        x -= 34.0;
        self.ui.number(c, Rect::new(x - 54.0, y - 11.0, 54.0, 22.0), &shown(zoom * 100.0, if zoom < 0.1 { 1 } else { 0 }, " %"), Hot::ZoomNumber);
        x -= 60.0;
        self.ui.glyph(c, Rect::new(x - 24.0, y - 12.0, 24.0, 24.0), "\u{E710}", 9.0, Hot::ZoomIn, false);
        self.ui.slide(c, Rect::new(x - 30.0 - 120.0, y - 12.0, 120.0, 24.0), zoom_part(zoom), Hot::ZoomSlide);
        self.ui.glyph(c, Rect::new(x - 156.0 - 24.0, y - 12.0, 24.0, 24.0), "\u{E738}", 9.0, Hot::ZoomOut, false);
        x -= 200.0;
        let (mx, my) = self.mouse;
        let place = self.stage_area.has(mx, my).then(|| self.picture_at(mx, my)).map(|(x, y)| format!("{}, {}", x.floor(), y.floor()));
        let mut put = |ui: &mut Ui, glyph: &str, words: &str, room: f32| {
            ui.text.draw(c, words, SMALL, (x - room, y), Align::Left, theme::muted());
            ui.text.draw(c, glyph, Style::icon(11.0), (x - room - 12.0, y), Align::Centre, theme::faint());
            x -= room + 34.0;
        };
        put(&mut self.ui, "\u{E7C9}", place.as_deref().unwrap_or("–"), 70.0);
        if let Some(chosen) = &chosen {
            put(&mut self.ui, "\u{E8B3}", chosen, 100.0);
        }
        put(&mut self.ui, "\u{E744}", &format!("{w} × {h}"), 84.0);
        let (words, ink) = match &self.problem {
            Some(problem) => (problem.clone(), theme::danger()),
            None => (help(self.taste.options.tool, &self.taste.options).to_string(), theme::muted()),
        };
        self.ui.text.draw_fit(c, &words, SMALL, (area.x + 2.0, y), (x - area.x - 10.0).max(0.0), ink);
    }

    fn rulers(&mut self, c: &mut Canvas, whole: Rect) {
        let (aim, inner) = (self.tabs[self.at].aim.counted(), self.stage_area);
        c.fill(whole, 12.0, theme::card());
        let step = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0].into_iter().find(|step| step * aim.zoom >= 60.0).unwrap_or(20_000.0);
        let small = Style::ui(9.5, 400);
        for across in [true, false] {
            let (start, zoom, long) = if across { (aim.left, aim.zoom, inner.w) } else { (aim.top, aim.zoom, inner.h) };
            let tick = step / 5.0;
            let mut n = (start / tick).ceil();
            while (n * tick - start) * zoom < long {
                let (value, at) = (n * tick, (n * tick - start) * zoom);
                let is_main = n as i64 % 5 == 0;
                let high = if is_main { RULER } else { 5.0 };
                let color = theme::shade(60);
                if across {
                    c.fill(Rect::new((inner.x + at).round(), inner.y - high, 1.0, high), 0.0, color);
                    if is_main {
                        self.ui.text.draw(c, &value.to_string(), small, (inner.x + at + 4.0, inner.y - 13.0), Align::Left, theme::muted());
                    }
                } else {
                    c.fill(Rect::new(inner.x - high, (inner.y + at).round(), high, 1.0), 0.0, color);
                    if is_main {
                        self.ui.text.draw(c, &value.to_string(), small, (inner.x - RULER + 1.0, inner.y + at + 7.0), Align::Left, theme::muted());
                    }
                }
                n += 1.0;
            }
        }
        let (mx, my) = self.mouse;
        if inner.has(mx, my) {
            c.fill(Rect::new(mx, inner.y - RULER, 1.0, RULER), 0.0, theme::accent());
            c.fill(Rect::new(inner.x - RULER, my, RULER, 1.0), 0.0, theme::accent());
        }
    }

    fn canvas(&mut self, c: &mut Canvas, whole: Rect) {
        let area = if self.taste.ruler { Rect::new(whole.x + RULER, whole.y + RULER, whole.w - RULER, whole.h - RULER) } else { whole };
        let area = Rect::new(area.x.round(), area.y.round(), area.w.floor().max(40.0), area.h.floor().max(40.0));
        if area != self.stage_area {
            self.stage_area = area;
            self.hold();
        }
        if self.taste.ruler {
            self.rulers(c, whole);
        }
        self.ui.hot.push((area, Hot::Stage));
        let tool = self.taste.options.tool;
        let tab = &mut self.tabs[self.at];
        let (real, round) = (c.grow(area), 12.0 * c.scale);
        let (left, top) = (real.x as i32, real.y as i32);
        self.stage.draw(&mut tab.editor.picture, (real.w as usize, real.h as usize), tab.aim, self.taste.grid, tab.id);
        c.exactly(|c| self.stage.show(c, left, top, round, theme::page()));
        if let Some(edges) = tab.editor.picture.edges() {
            c.exactly(|c| self.stage.ants(c, (left, top), &edges, tab.aim, self.ticks));
        }
        let aim = tab.aim.counted();
        let marks = if self.panel.is_none() { tab.editor.marks(tool) } else { Vec::new() };
        let spot = self.spot().map(|(_, at)| at);
        let blinks = self.ticks / if self.ticking == Some(LINE) { 4 } else { 1 } % 2 == 0;
        c.clipped(area, |c| {
            let put = |at: Point| {
                let (x, y) = aim.to_screen(at);
                (area.x + x, area.y + y)
            };
            let line = |c: &mut Canvas, points: &[Point], wide: f32, color: kit::Color| {
                let inner: Vec<Point> = points.iter().map(|at| aim.to_screen(*at)).collect();
                draw_line(c, area, &inner, wide, color);
            };
            for sign in &marks {
                match sign {
                    Sign::Frame(corners) => {
                        let around = [corners[0], corners[1], corners[2], corners[3], corners[0]];
                        line(c, &around, 3.0, kit::rgba(0xFFFFFF, 150));
                        line(c, &around, 1.2, theme::accent());
                    }
                    Sign::Turner(from, to) => {
                        line(c, &[*from, *to], 1.2, theme::accent());
                        let (x, y) = put(*to);
                        self.ui.knob(c, (x, y), 5.5);
                        c.stroke(Rect::around(x, y, 11.0, 11.0), 5.5, 1.5, theme::accent());
                    }
                    Sign::Line(a, b) => {
                        line(c, &[*a, *b], 3.0, kit::rgba(0xFFFFFF, 150));
                        line(c, &[*a, *b], 1.2, theme::accent());
                    }
                    Sign::Dot(at) => {
                        let (x, y) = put(*at);
                        self.ui.knob(c, (x, y), 4.5);
                        c.stroke(Rect::around(x, y, 9.0, 9.0), 4.5, 1.5, theme::accent());
                    }
                    Sign::Box(x, y, w, h) => {
                        let (left, top) = put((*x, *y));
                        c.fill(Rect::new(left, top, w * aim.zoom, h * aim.zoom), 0.0, theme::accent().fade(0.3));
                    }
                    Sign::Caret((x, y), high) => {
                        if blinks {
                            let (left, top) = put((*x, *y));
                            c.fill(Rect::new(left.round() - 1.0, top, 3.0, high * aim.zoom), 0.0, kit::rgba(0xFFFFFF, 160));
                            c.fill(Rect::new(left.round(), top, 1.0, high * aim.zoom), 0.0, kit::rgb(0x000000));
                        }
                    }
                    Sign::Cross(at) => {
                        let (x, y) = put(*at);
                        for (wide, color) in [(3.0, kit::rgba(0xFFFFFF, 190)), (1.0, kit::rgb(0x000000))] {
                            c.fill(Rect::around(x.round() + 0.5, y.round() + 0.5, 15.0 + wide, wide), 0.0, color);
                            c.fill(Rect::around(x.round() + 0.5, y.round() + 0.5, wide, 15.0 + wide), 0.0, color);
                        }
                    }
                }
            }
            if let Some(at) = spot {
                let (x, y) = put(at);
                c.stroke(Rect::around(x, y, 25.0, 25.0), 12.5, 3.5, kit::rgba(0xFFFFFF, 170));
                c.stroke(Rect::around(x, y, 23.0, 23.0), 11.5, 1.5, theme::accent());
                self.ui.knob(c, (x, y), 4.0);
            }
            // How large the brush is.
            let (mx, my) = self.mouse;
            if tool.is_stroke() && self.panel.is_none() && self.panning.is_none() && self.ui.over == Some(Hot::Stage) {
                let radius = if tool == Tool::Pencil && self.taste.options.size <= 1.0 { 0.0 } else { self.taste.options.size * aim.zoom / 2.0 };
                if radius > 3.0 {
                    ring(c, area, (mx, my), radius + 0.5, kit::rgba(0xFFFFFF, 170));
                    ring(c, area, (mx, my), radius - 0.5, kit::rgba(0x000000, 190));
                }
            }
        });
        self.bars(c, area, aim);
    }

    /// Where the view is, when not everything fits.
    fn bars(&self, c: &mut Canvas, area: Rect, aim: Aim) {
        let state = &self.tabs[self.at].editor.picture.state;
        let one = |at: f32, long: usize, seen: f32| {
            let (long, seen) = (long as f32, seen / aim.zoom);
            // The view may leave the picture by half; the bar covers that too.
            let (from, to) = (at.min(0.0), long.max(at + seen));
            (seen < long * 0.999).then(|| ((at - from) / (to - from), seen / (to - from)))
        };
        let color = theme::pick(kit::rgba(0x000000, 70), kit::rgba(0xFFFFFF, 80));
        let (wide, tall) = (area.w - 24.0, area.h - 24.0);
        if let Some((at, part)) = one(aim.left, state.w, area.w) {
            c.fill(Rect::new(area.x + 12.0 + at * wide, area.bottom() - 8.0, (part * wide).max(20.0), 4.0), 2.0, color);
        }
        if let Some((at, part)) = one(aim.top, state.h, area.h) {
            c.fill(Rect::new(area.right() - 8.0, area.y + 12.0 + at * tall, 4.0, (part * tall).max(20.0)), 2.0, color);
        }
    }

    fn draw_question(&mut self, c: &mut Canvas, (w, h): (f32, f32), dt: f32) -> bool {
        let Some((ask, open)) = &mut self.question else { return false };
        let moving = open.step(dt, 0.3, 0.8);
        let (ask, open) = (*ask, open.x);
        c.fill(Rect::new(0.0, 0.0, w, h), 0.0, theme::page().fade(0.62 * open.clamp(0.0, 1.0)));
        let card = Rect::around(w / 2.0, h / 2.0 - 10.0 + (1.0 - open) * 22.0, 400.0, 146.0);
        c.shadow(card, 18.0, 30.0, theme::shadow(46));
        c.fill(card, 18.0, theme::raised());
        c.stroke(card, 18.0, 1.0, theme::line());
        let name = self.ui.text.fit(&self.tabs[self.at].editor.picture.name.clone(), TITLE, 220.0);
        let (title, more, buttons): (_, _, &[&str]) = match ask {
            Ask::Close | Ask::Quit => (format!("Save {name}?"), "What you changed is lost otherwise.", &["Save", "Don't save", "Cancel"]),
            Ask::Larger => ("Make room for it?".into(), "What you paste is larger than the picture.", &["Make room", "Leave the size", "Cancel"]),
            Ask::Layers => ("Keep the layers?".into(), "This kind of file has none. OpenRaster (.ora) does.", &["Save as .ora", "Without layers", "Cancel"]),
        };
        self.ui.hot.clear();
        let x = card.centre().0;
        self.ui.text.draw(c, &title, TITLE, (x, card.y + 34.0), Align::Centre, theme::ink());
        self.ui.text.draw(c, more, PLAIN, (x, card.y + 60.0), Align::Centre, theme::muted());
        let wide = (card.w - 32.0 - 16.0) / 3.0;
        for (i, words) in buttons.iter().enumerate() {
            let area = Rect::new(card.right() - 16.0 - (i + 1) as f32 * wide - i as f32 * 8.0, card.bottom() - 52.0, wide, 34.0);
            self.ui.button(c, area, words, Hot::Answer(i as u8), i == 0);
        }
        moving
    }

    fn draw_tip(&mut self, c: &mut Canvas, (w, h): (f32, f32)) {
        let Some(hot) = self.tip.filter(|hot| self.ui.over == Some(*hot)) else { return };
        let Some(words) = tip_of(hot, self) else { return };
        let area = self.ui.area(hot);
        let words = self.ui.text.fit(&words, SMALL, w - 60.0);
        let wide = self.ui.text.width(&words, SMALL) + 20.0;
        let beside = matches!(hot, Hot::Tool(_));
        let (x, y) = if beside { (area.right() + 10.0, area.centre().1 - 13.0) } else { (area.centre().0 - wide / 2.0, area.bottom() + 7.0) };
        let y = if y + 30.0 > h { area.y - 33.0 } else { y };
        let card = Rect::new(x.clamp(6.0, (w - wide - 6.0).max(6.0)), y, wide, 26.0);
        c.shadow(card, 8.0, 10.0, kit::rgba(0x000000, 40));
        c.fill(card, 8.0, theme::raised());
        c.stroke(card, 8.0, 1.0, theme::line());
        self.ui.text.draw(c, &words, SMALL, card.centre(), Align::Centre, theme::ink());
    }

    pub fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        self.ui.begin(dt);
        c.clear(theme::page());
        let top = HEADER + ROW;
        let body = Rect::new(EDGE, top, w - EDGE * 2.0, h - top - FOOTER);
        let mut moving = self.glide(dt);
        self.canvas(c, Rect::new(body.x + TOOLS + EDGE, body.y, body.w - TOOLS - WIDE - EDGE * 2.0, body.h));
        self.tools(c, Rect::new(body.x, body.y, TOOLS, 384.0));
        let side = Rect::new(body.right() - WIDE, body.y, WIDE, body.h);
        if self.panel.is_some() {
            let high = match &self.panel {
                Some(Panel::Form(_)) => side.h.min(420.0),
                _ => side.h,
            };
            self.draw_panel(c, Rect { h: high, ..side });
        } else {
            // Low windows need the room for the layers.
            let colours = Self::COLOURS - (660.0 - side.h).clamp(0.0, 56.0).round();
            self.colours(c, Rect { h: colours, ..side });
            let rest = side.h - colours - EDGE;
            let history = if rest < 330.0 { 0.0 } else { (rest * 0.42).min(300.0) };
            let layers = rest - if history > 0.0 { history + EDGE } else { 0.0 };
            if layers > 120.0 {
                self.layers(c, Rect::new(side.x, side.y + colours + EDGE, WIDE, layers));
            }
            if history > 0.0 {
                self.history(c, Rect::new(side.x, side.bottom() - history, WIDE, history));
            }
        }
        self.settings(c, Rect::new(EDGE + 4.0, HEADER - 2.0, w - EDGE * 2.0, ROW));
        self.footer(c, Rect::new(EDGE + 4.0, h - FOOTER, w - EDGE * 2.0 - 4.0, FOOTER));
        self.header(c, w);
        moving |= self.draw_question(c, (w, h), dt);
        self.draw_tip(c, (w, h));
        moving | self.ui.moving
    }

    fn tick(&mut self, win: Win) {
        let editor = &self.tabs[self.at].editor;
        let wanted = match () {
            _ if !self.active || win.minimised() => None,
            _ if editor.picture.state.chosen.is_some() => Some(LINE),
            _ if editor.is_writing() => Some(CARET),
            _ => None,
        };
        if wanted != self.ticking {
            self.ticking = wanted;
            match wanted {
                Some(each) => win.timer(ANTS, each, 20),
                None => win.stop_timer(ANTS),
            }
        }
    }

    /// What another start of the program asks for: a path in each line.
    pub fn handed(&mut self, win: Win, text: &str) {
        text.lines().filter(|line| !line.is_empty()).for_each(|path| self.open(win, path.as_ref()));
        kit::window::switch_to(win.hwnd);
    }

    fn name_window(&self, win: Win) {
        win.title(&format!("{} - Paint", self.tabs[self.at].editor.picture.name));
    }
}

/// A circle of one pixel, which costs no more when it is large.
fn ring(c: &mut Canvas, area: Rect, (x, y): Point, radius: f32, color: kit::Color) {
    if radius < 200.0 {
        return c.stroke(Rect::around(x, y, radius * 2.0, radius * 2.0), radius, 1.0, color);
    }
    const STEPS: i32 = 180;
    let points: Vec<Point> = (0..=STEPS).map(|i| (i as f32 / STEPS as f32 * std::f32::consts::TAU).sin_cos()).map(|(sin, cos)| (x - area.x + cos * radius, y - area.y + sin * radius)).collect();
    draw_line(c, area, &points, 1.0, color);
}

impl kit::View for Paint {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => self.name_window(win),
            Event::User(READY, ..) => self.effect_ready(win),
            Event::User(WM_COPYDATA, _, data) => {
                if let Some(text) = kit::window::handed(data) {
                    self.handed(win, &text);
                }
            }
            Event::User(WM_ENDSESSION, ..) => return self.keep(),
            Event::User(..) => return,
            Event::Timer(ANTS) => self.ticks = self.ticks.wrapping_add(1),
            Event::Timer(TIP) => {
                win.stop_timer(TIP);
                self.tip = self.ui.over;
            }
            Event::Active(on) => self.active = on,
            Event::Move(x, y) => {
                self.moved(x, y);
                let over = self.ui.at(x, y);
                if over != self.ui.over {
                    self.ui.over = over;
                    const PATIENCE: u32 = 550;
                    if self.tip.take().is_some() && over.is_some_and(|hot| tip_of(hot, self).is_some()) {
                        self.tip = over;
                    } else {
                        win.timer(TIP, PATIENCE, 30);
                    }
                } else if over != Some(Hot::Stage) && self.ui.held.is_none() {
                    return;
                }
            }
            Event::Leave => (self.ui.over, self.mouse, self.tip) = (None, (-1.0, -1.0), None),
            Event::Down(button, x, y) => self.down(win, button, x, y, false),
            Event::Double(x, y) => self.down(win, Button::Left, x, y, true),
            Event::Up(_, x, y) => self.up(win, x, y),
            Event::Wheel(turns) => self.wheel(turns),
            Event::Key(key) => self.key(win, key),
            Event::Char(letter) => {
                if let Some((_, input)) = &mut self.ui.typing {
                    input.char(letter);
                    self.typed();
                } else if self.tabs[self.at].editor.is_writing() && !letter.is_control() && self.panel.is_none() {
                    self.tabs[self.at].editor.write(&self.taste.options, letter.encode_utf8(&mut [0; 4]));
                } else {
                    return;
                }
            }
            Event::Dropped(handle) => dropped(handle).iter().for_each(|path| self.open(win, path)),
            Event::Resized => {
                if !win.maximised() && !win.minimised() {
                    self.taste.size = win.outer_size();
                }
            }
            Event::Shown(false) => return kit::window::trim_memory(),
            Event::Close => self.quit(win),
            _ => return,
        }
        if std::mem::take(&mut self.effect_changed) {
            self.run_effect(win);
        }
        if self.tabs.get(self.at).is_some_and(|tab| tab.id != self.seen_step.0) {
            self.name_window(win);
        }
        self.tick(win);
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.maximised = win.maximised();
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.ui.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < HEADER && self.question.is_none() => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn over_text(&self) -> bool {
        self.pointer() == Pointer::Text
    }

    fn pointer(&self) -> Pointer {
        let (x, y) = self.mouse;
        if self.question.is_some() {
            return Pointer::Arrow;
        }
        if self.panning.is_some() {
            return Pointer::Everywhere;
        }
        if self.ui.typing.as_ref().is_some_and(|(own, _)| Some(*own) == self.ui.over) {
            return Pointer::Text;
        }
        if self.ui.over != Some(Hot::Stage) && self.drawing.is_none() {
            return Pointer::Arrow;
        }
        if self.panel.is_some() {
            return if self.spot().is_some() { Pointer::Cross } else { Pointer::Arrow };
        }
        let tool = self.taste.options.tool;
        if key_down(VK_SPACE) && !self.tabs[self.at].editor.is_writing() || tool == Tool::Hand {
            return Pointer::Hand;
        }
        match self.tabs[self.at].editor.over(tool, self.picture_at(x, y)) {
            Some((Grip::All, _)) => Pointer::Everywhere,
            Some((Grip::Turn, _)) => Pointer::Hand,
            Some((Grip::Side(across, down), angle)) => {
                let turn = (down as f32).atan2(across as f32) + angle;
                match (turn / std::f32::consts::FRAC_PI_4).round().rem_euclid(4.0) as i32 {
                    0 => Pointer::Across,
                    1 => Pointer::Falling,
                    2 => Pointer::Down,
                    _ => Pointer::Rising,
                }
            }
            None if tool == Tool::Text => Pointer::Text,
            None => Pointer::Cross,
        }
    }

    fn least(&self) -> (i32, i32) {
        (860, 560)
    }
}

/// `--shot FILE LAYOUT OUT`: draws the window into a picture.
pub fn shot(path: &str, layout: &str, out: &str) {
    kit::settings::Settings::load();
    let win = Win { hwnd: HWND::default() };
    let mut paint = Paint::new(Taste::default());
    let mut canvas = Canvas::new(1320, 840);
    paint.draw(&mut canvas, 0.0);
    if !path.is_empty() {
        paint.open(win, path.as_ref());
    }
    paint.draw(&mut canvas, 0.0);
    if let Some(which) = layout.strip_prefix("menu ").and_then(|which| which.parse().ok()) {
        let _ = popup::picture(paint.menu_items(which), None, Some("Artistic")).save(out);
        return;
    }
    script(&mut paint, win, layout);
    for _ in 0..200 {
        paint.draw(&mut canvas, 1.0 / 60.0);
        if let Some(Panel::Effect(_)) = paint.panel {
            std::thread::sleep(std::time::Duration::from_millis(5));
            paint.effect_ready(win);
        }
    }
    let _ = canvas.save(out);
}

/// Steps for such a picture: words with a comma between them.
fn script(paint: &mut Paint, win: Win, steps: &str) {
    let mut canvas = Canvas::new(1320, 840);
    for step in steps.split(',').filter(|step| !step.is_empty()) {
        let words: Vec<&str> = step.split(' ').collect();
        let n = |at: usize| words.get(at).and_then(|word| word.parse::<f32>().ok()).unwrap_or(0.0);
        match words[0] {
            "tool" => paint.taste.options.tool = Tool::ALL[n(1) as usize].0,
            "set" => {
                if let Some(set) = Set::ALL.iter().find(|set| format!("{set:?}") == words[1]) {
                    paint.put(*set, n(2));
                }
            }
            "drag" => {
                paint.event_at(win, Event::Move(n(1), n(2)));
                paint.event_at(win, Event::Down(Button::Left, n(1), n(2)));
                (1..=12).map(|i| i as f32 / 12.0).for_each(|t| paint.event_at(win, Event::Move(n(1) + (n(3) - n(1)) * t, n(2) + (n(4) - n(2)) * t)));
                paint.event_at(win, Event::Up(Button::Left, n(3), n(4)));
            }
            "click" => {
                paint.event_at(win, Event::Move(n(1), n(2)));
                paint.event_at(win, Event::Down(Button::Left, n(1), n(2)));
                paint.event_at(win, Event::Up(Button::Left, n(1), n(2)));
            }
            "move" => paint.event_at(win, Event::Move(n(1), n(2))),
            "type" => step[5..].chars().for_each(|letter| paint.event_at(win, Event::Char(letter))),
            "effect" => {
                if let Some(effect) = crate::effect::find(&step[7..]) {
                    paint.start_effect(win, effect);
                }
            }
            "work" => paint.work_named(win, &step[5..]),
            "zoom" => paint.zoom_to(n(1), None),
            "front" => paint.taste.options.front = 0xFF00_0000 | u32::from_str_radix(words[1], 16).unwrap_or(0),
            "tip" => paint.tip = paint.ui.over,
            _ => {}
        }
        for _ in 0..30 {
            paint.draw(&mut canvas, 1.0 / 60.0);
        }
    }
}

impl Paint {
    fn event_at(&mut self, win: Win, event: Event) {
        kit::View::event(self, win, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect;
    use crate::work::Do;
    use std::time::{Duration, Instant};

    const NOWHERE: Win = Win { hwnd: HWND(std::ptr::null_mut()) };

    fn wait(paint: &mut Paint) {
        let start = Instant::now();
        while matches!(&paint.panel, Some(Panel::Effect(running)) if !running.is_done) && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(1));
            paint.effect_ready(NOWHERE);
        }
    }

    #[test]
    fn nothing_that_is_clicked_or_typed_breaks_it() {
        let quiet = [Do::AddLayer, Do::Double, Do::Remove, Do::Merge, Do::Up, Do::Lower, Do::Undo, Do::Undo, Do::Redo, Do::All, Do::Nothing, Do::Invert, Do::Grow, Do::Shrink, Do::Feather, Do::Crop, Do::Resize, Do::Canvas, Do::Trim, Do::Across, Do::Down, Do::Right, Do::Left, Do::Half, Do::Straighten, Do::Flatten, Do::LayerAcross, Do::LayerDown, Do::Rename, Do::Repeat, Do::In, Do::Out, Do::Fit, Do::Full, Do::Grid, Do::Ruler, Do::New, Do::Erase, Do::Fill];
        for seed in 1..=8u32 {
            let mut state = seed;
            let mut dice = |count: usize| {
                state = state.wrapping_mul(0x915F_77F5).wrapping_add(0x3C6E_F372);
                ((state >> 12) as usize) % count
            };
            let mut paint = Paint::new(Taste::default());
            paint.tabs[0] = Tab::new(0, Picture::blank(60 + dice(200), 40 + dice(200), 0xFFFF_FFFF));
            let mut canvas = Canvas::new(1000, 700);
            paint.draw(&mut canvas, 0.0);
            for step in 0..2500 {
                let (x, y) = if dice(3) == 0 { (dice(1040) as f32 - 20.0, dice(740) as f32 - 20.0) } else { (110.0 + dice(620) as f32, 95.0 + dice(560) as f32) };
                // These would open windows, write files or touch what the user has copied.
                let is_quiet = !matches!(paint.ui.at(x, y), Some(Hot::Menu(_) | Hot::List(_) | Hot::LayerHow | Hot::KnobList(_) | Hot::Minimise | Hot::Maximise | Hot::Close | Hot::CloseTab(_) | Hot::Answer(_)));
                let saves = matches!(&paint.panel, Some(Panel::Form(asked)) if asked.form == Form::Save);
                match dice(16) {
                    0..=3 => paint.event_at(NOWHERE, Event::Move(x, y)),
                    4..=6 if is_quiet => paint.event_at(NOWHERE, Event::Down(if dice(5) == 0 { Button::Right } else { Button::Left }, x, y)),
                    7..=9 if is_quiet || paint.drawing.is_some() => paint.event_at(NOWHERE, Event::Up(Button::Left, x, y)),
                    10 => paint.event_at(NOWHERE, Event::Wheel(dice(3) as f32 - 1.0)),
                    11 if !saves => {
                        let keys = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_DELETE, VK_BACK, VK_RETURN, VK_ESCAPE, VK_TAB, VK_HOME, VK_END, VK_B, VK_E, VK_T, VK_OEM_4, VK_OEM_6];
                        paint.event_at(NOWHERE, Event::Key(keys[dice(keys.len())].0));
                    }
                    12 => paint.event_at(NOWHERE, Event::Char(char::from(b' ' + dice(90) as u8))),
                    13 => {
                        paint.take_tool(Tool::ALL[dice(19)].0);
                        let set = Set::ALL[dice(Set::ALL.len())];
                        if let Kind::Number(from, to, ..) = set.kind() {
                            paint.put(set, from + (to - from) * dice(100) as f32 / 600.0);
                        } else {
                            paint.put(set, dice(6) as f32);
                        }
                    }
                    14 => {
                        let work = quiet[dice(quiet.len())];
                        paint.work(NOWHERE, work);
                        let is_large = paint.tabs[paint.at].editor.picture.state.w.max(paint.tabs[paint.at].editor.picture.state.h) > 3000;
                        if is_large || paint.tabs.len() > 5 {
                            paint = Paint::new(Taste::default());
                        }
                    }
                    15 if step % 3 == 0 => {
                        let all: Vec<_> = effect::all().collect();
                        paint.start_effect(NOWHERE, all[dice(all.len())]);
                        if dice(2) == 0 {
                            wait(&mut paint);
                        }
                        if dice(2) == 0 {
                            paint.apply_effect(NOWHERE);
                        }
                    }
                    _ => {}
                }
                paint.question = None;
                paint.draw(&mut canvas, 0.016);
                let tab = &mut paint.tabs[paint.at];
                let picture = &tab.editor.picture;
                assert!(picture.state.at < picture.state.layers.len() && tab.aim.zoom.is_finite() && tab.aim.left.is_finite(), "seed {seed} step {step}");
                assert!(picture.state.layers.iter().all(|layer| (layer.plane.w, layer.plane.h) == (picture.state.w, picture.state.h)), "seed {seed} step {step}");
                assert_eq!(picture.before().layers.len(), picture.state.layers.len(), "seed {seed} step {step}: something was not kept as a step");
            }
        }
    }

    #[test]
    fn effects_are_shown_and_can_be_taken_back() {
        let px: Vec<u32> = (0..80 * 50).map(|i| 0xFF00_0000 | i * 997 % 0xFF_FFFF).collect();
        let mut paint = Paint::new(Taste::default());
        paint.tabs[0] = Tab::new(0, Picture::from_pixels(80, 50, &px, "a"));
        let now = |paint: &Paint| paint.tabs[0].editor.picture.state.merged(Area::of(80, 50));
        let invert = effect::find("Invert colors").unwrap();
        paint.start_effect(NOWHERE, invert);
        assert!(paint.panel.is_none() && now(&paint)[5] == px[5] ^ 0xFF_FFFF, "without settings it is done at once");
        paint.work(NOWHERE, Do::Undo);
        assert_eq!(now(&paint), px);
        paint.choose("part", |_, _| Some(crate::mask::Mask::full(Area::new(10, 10, 30, 30))));
        paint.start_effect(NOWHERE, effect::find("Posterize").unwrap());
        wait(&mut paint);
        let shown = now(&paint);
        assert!(shown[12 * 80 + 12] != px[12 * 80 + 12] && shown[0] == px[0] && shown[40 * 80 + 40] == px[40 * 80 + 40]);
        paint.click_knob(Hot::Preview);
        assert_eq!(now(&paint), px, "the picture as it was, to compare");
        paint.leave_panel();
        assert_eq!(now(&paint), px);
        paint.start_effect(NOWHERE, effect::find("Posterize").unwrap());
        paint.apply_effect(NOWHERE);
        assert!(paint.panel.is_some(), "waits for the last round");
        wait(&mut paint);
        assert!(paint.panel.is_none() && now(&paint) == shown);
        paint.work(NOWHERE, Do::Undo);
        assert_eq!(now(&paint), px);
    }

    #[test]
    fn forms_do_what_they_say() {
        let mut paint = Paint::new(Taste::default());
        let size = |paint: &Paint| (paint.tabs[paint.at].editor.picture.state.w, paint.tabs[paint.at].editor.picture.state.h);
        paint.work(NOWHERE, Do::Resize);
        paint.write_in(Hot::Field(0), "640");
        paint.typed();
        paint.form_done(NOWHERE);
        assert_eq!(size(&paint), (640, 360), "the height follows");
        paint.work(NOWHERE, Do::Canvas);
        paint.set_field(1, 400.0);
        paint.form_done(NOWHERE);
        assert_eq!(size(&paint), (640, 400));
        assert_eq!(paint.tabs[0].editor.picture.state.layer().plane.at(5, 5) >> 24, 0);
        assert_eq!(paint.tabs[0].editor.picture.state.layer().plane.at(5, 25), 0xFFFF_FFFF);
        paint.work(NOWHERE, Do::Straighten);
        paint.set_field(0, 10.0);
        let turned = paint.tabs[0].editor.picture.state.layer().plane.at(320, 200);
        paint.leave_panel();
        assert_eq!((turned, size(&paint), paint.tabs[0].editor.picture.steps().count()), (0xFFFF_FFFF, (640, 400), 3));
        paint.work(NOWHERE, Do::Trim);
        assert_eq!(size(&paint), (640, 360));
        paint.work(NOWHERE, Do::New);
        paint.write_in(Hot::Field(1), "44");
        paint.commit();
        paint.write_in(Hot::Field(0), "33");
        paint.form_done(NOWHERE);
        assert_eq!((paint.tabs.len(), size(&paint)), (2, (33, 44)));
    }

    #[test]
    #[ignore]
    fn speed() {
        let mut paint = Paint::new(Taste::default());
        let px: Vec<u32> = (0..3840 * 2160u32).map(|i| 0xFF00_0000 | i % 3840 * 255 / 3840 << 16 | i / 3840 * 255 / 2160).collect();
        paint.add_tab(Picture::from_pixels(3840, 2160, &px, "4K"));
        let mut canvas = Canvas::new(2560, 1400);
        paint.draw(&mut canvas, 0.0);
        paint.fit();
        paint.put(Set::Size, 40.0);
        let mut time = |name: &str, paint: &mut Paint, count: usize, mut each: Box<dyn FnMut(&mut Paint, usize)>| {
            let mut longest = Duration::ZERO;
            let start = Instant::now();
            for i in 0..count {
                let own = Instant::now();
                each(paint, i);
                paint.draw(&mut canvas, 0.006);
                longest = longest.max(own.elapsed());
            }
            println!("{name:<28} {:>7.2} ms, longest {:>7.2}", start.elapsed().as_secs_f32() * 1000.0 / count as f32, longest.as_secs_f32() * 1000.0);
        };
        time("only drawing", &mut paint, 100, Box::new(|_, _| ()));
        paint.event_at(NOWHERE, Event::Move(400.0, 400.0));
        paint.event_at(NOWHERE, Event::Down(Button::Left, 400.0, 400.0));
        time("a stroke with the brush", &mut paint, 300, Box::new(|paint, i| paint.event_at(NOWHERE, Event::Move(400.0 + i as f32 * 4.0, 500.0 + (i as f32 / 9.0).sin() * 200.0))));
        paint.event_at(NOWHERE, Event::Up(Button::Left, 400.0, 400.0));
        time("zooming", &mut paint, 100, Box::new(|paint, i| paint.zoom_to(if i < 50 { 3.0 } else { 0.4 }, Some((600.0, 500.0)))));
        time("moving the view", &mut paint, 100, Box::new(|paint, i| paint.pan((i % 7) as f32, 3.0)));
        paint.work(NOWHERE, Do::AddLayer);
        paint.work(NOWHERE, Do::Undo);
        paint.work(NOWHERE, Do::Double);
        time("strength of a layer", &mut paint, 50, Box::new(|paint, i| paint.strength(i as f32 / 50.0)));
        time("choosing a colour", &mut paint, 100, Box::new(|paint, i| paint.drag_colour(Hot::Hue, 2300.0 + i as f32, 300.0)));
    }
}
