//! Switches, buttons and fields below each other: for plugins, and for the program's own choices.

use crate::brush::{edge, Brush, Hot};
use crate::model::{Id, Person};
use kcord_plugin::raw::{Click, Flip};
use kit::{theme, Input, Rect, Spring, Style};
use std::collections::HashMap;

/// What happens when something is clicked. The number is what the plugin wants to get back.
#[derive(Clone, Copy, Default)]
pub enum Act {
    /// The program itself knows what to do, or there is nothing to do.
    #[default]
    None,
    Click(Click, usize),
    Flip(Flip, usize),
}

pub enum Kind {
    Header { title: String, below: String },
    Label(String),
    Switch { label: String, below: String, is_on: bool },
    Button(String),
    Field { place: String, input: Input },
    /// Somebody or something, and a button for what can be done with it.
    Row { face: Option<(Id, Person)>, title: String, below: String, more: Option<(&'static str, u32)>, opens: bool },
    /// Small samples to choose one from: a name, its colours, and whether it is the chosen one.
    Looks(Vec<(&'static str, [kit::Color; 3], bool)>),
    Line,
}

pub struct Piece {
    /// Tells it from everything else on any panel.
    pub id: u32,
    pub kind: Kind,
    pub act: Act,
}

#[derive(Default)]
pub struct Panel {
    pub space: f32,
    pub edge: f32,
    pub pieces: Vec<Piece>,
}

/// How far each switch has moved. Panels themselves stand still.
pub type Knobs = HashMap<u32, Spring>;

const TITLE: Style = Style::ui(16.0, 650);
const TEXT: Style = Style::ui(14.0, 500);
const BELOW: Style = Style::ui(12.5, 450);
/// The same with how far its lines are apart.
const TEXTS: (Style, f32) = (Style::ui(14.0, 450), 20.0);
const BELOWS: (Style, f32) = (BELOW, 17.0);
/// Samples beside each other.
const COLUMNS: usize = 4;

/// Text over as many lines as it takes. Returns how high it is.
fn wrapped(b: &mut Brush, text: &str, (style, line): (Style, f32), (x, y): (f32, f32), width: f32, color: kit::Color, draws: bool) -> f32 {
    let mut top = y;
    for part in text.lines() {
        let starts = b.text.rows(part, style, width);
        for (i, start) in starts.iter().enumerate() {
            let end = starts.get(i + 1).map_or(part.len(), |end| *end as usize);
            if draws {
                b.say(part[*start as usize..end].trim_end(), style, (x, top + line / 2.0), color);
            }
            top += line;
        }
        if starts.is_empty() {
            top += line;
        }
    }
    top - y
}

pub fn switch(b: &mut Brush, x: f32, y: f32, on: f32) {
    let track = Rect::around(x, y, 38.0, 22.0);
    b.c.fill(track, 11.0, theme::shade(34));
    b.c.fill(track, 11.0, theme::accent().fade(on.clamp(0.0, 1.0)));
    let knob = Rect::around(x - 8.0 + 16.0 * on, y, 18.0, 18.0);
    b.c.shadow(knob, 9.0, 3.0, theme::shadow(40));
    b.c.fill(knob, 9.0, theme::WHITE);
}

impl Panel {
    pub fn new(space: f32, edge: f32) -> Self {
        Self { space, edge, pieces: Vec::new() }
    }

    pub fn add(&mut self, id: u32, kind: Kind, act: Act) {
        self.pieces.push(Piece { id, kind, act });
    }

    /// Draws everything into `area`, moved up by `scrolled`, and returns how high it is. `focus` is the field that is
    /// written into.
    pub fn draw(&self, b: &mut Brush, area: Rect, scrolled: f32, focus: u32, knobs: &mut Knobs) -> f32 {
        let (x, wide) = (area.x + self.edge, area.w - self.edge * 2.0);
        let begin = area.y + self.edge - scrolled;
        let mut y = begin;
        // Buttons stand beside each other as long as there is room.
        let mut row = None::<f32>;
        for piece in &self.pieces {
            let is_button = matches!(piece.kind, Kind::Button(_));
            if !is_button && row.take().is_some() {
                y += 32.0 + self.space;
            }
            let hot = Hot::Piece(piece.id);
            match &piece.kind {
                Kind::Header { title, below } => {
                    b.fit(title, TITLE, (x, y + 11.0), wide, theme::ink());
                    y += 24.0;
                    if !below.is_empty() {
                        y += wrapped(b, below, BELOWS, (x, y), wide, theme::muted(), true);
                    }
                    y += self.space;
                }
                Kind::Label(text) => y += wrapped(b, text, TEXTS, (x, y), wide, theme::ink(), true) + self.space,
                Kind::Switch { label, below, is_on } => {
                    let room = wide - 56.0;
                    let high = if below.is_empty() { 0.0 } else { wrapped(b, below, BELOWS, (x, 0.0), room, theme::muted(), false) };
                    let place = Rect::new(x - 8.0, y - 4.0, wide + 16.0, 28.0 + high);
                    if b.is_over(&hot) {
                        b.c.fill(place, 8.0, theme::hover());
                    }
                    b.fit(label, TEXT, (x, y + 10.0), room, theme::ink());
                    wrapped(b, below, BELOWS, (x, y + 21.0), room, theme::muted(), true);
                    let knob = knobs.entry(piece.id).or_insert_with(|| Spring::at(*is_on as u8 as f32));
                    knob.to = *is_on as u8 as f32;
                    b.moving |= knob.step(b.dt, 0.22, 0.9);
                    switch(b, x + wide - 19.0, y + 10.0 + high / 2.0, knob.x);
                    b.hot.push((place, hot));
                    y += 22.0 + high + self.space;
                }
                Kind::Button(label) => {
                    let w = (b.text.width(label, TEXT) + 28.0).min(wide);
                    let mut left = row.unwrap_or(x);
                    if left > x && left + w > x + wide {
                        (left, y) = (x, y + 32.0 + 8.0);
                    }
                    let place = Rect::new(left, y, w, 32.0);
                    let give = b.give(&hot);
                    let seen = Rect::around(place.centre().0, place.centre().1, w * give, 32.0 * give);
                    b.c.fill(seen, 8.0, if b.is_over(&hot) { theme::press() } else { theme::shade(14) });
                    b.c.stroke(seen, 8.0, 1.0, edge());
                    let label = b.text.fit(label, TEXT, w - 20.0);
                    b.middle(&label, TEXT, (seen.centre().0, seen.centre().1 - 0.5), theme::ink());
                    b.hot.push((place, hot));
                    row = Some(left + w + 8.0);
                }
                Kind::Field { place: hint, input } => {
                    let place = Rect::new(x, y, wide, 34.0);
                    let is_open = focus == piece.id;
                    b.c.fill(place, 8.0, theme::side());
                    b.c.stroke(place, 8.0, if is_open { 1.5 } else { 1.0 }, if is_open { theme::accent() } else { edge() });
                    let inner = Rect::new(x + 11.0, y, wide - 22.0, 34.0);
                    if input.is_empty() {
                        b.fit(hint, TEXT, (inner.x + 2.0, y + 16.5), inner.w, theme::faint());
                    }
                    if is_open {
                        input.draw(b.c, b.text, TEXT, inner, theme::ink());
                    } else {
                        b.fit(input.text(), TEXT, (inner.x, y + 16.5), inner.w, theme::ink());
                    }
                    b.hot.push((place, hot));
                    y += 34.0 + self.space;
                }
                Kind::Row { face, title, below, more, opens } => {
                    let place = Rect::new(x - 8.0, y - 4.0, wide + 16.0, 44.0);
                    let middle = place.centre().1;
                    let is_seen = place.bottom() > area.y && place.y < area.bottom();
                    if *opens && b.is_over(&hot) {
                        b.c.fill(place, 8.0, theme::hover());
                    }
                    if *opens {
                        b.hot.push((place, hot));
                    }
                    if is_seen {
                        let mut left = x;
                        if let Some((who, person)) = face {
                            b.face(*who, person, x + 15.0, middle, 30.0, 1.0);
                            left += 42.0;
                        }
                        let room = x + wide - left - if more.is_some() { 40.0 } else { 0.0 };
                        b.fit(title, TEXT, (left, middle - if below.is_empty() { 0.5 } else { 8.5 }), room, theme::ink());
                        if !below.is_empty() {
                            let line = b.text.fit(&below.replace('\n', " "), BELOW, room);
                            b.say(&line, BELOW, (left, middle + 9.0), theme::muted());
                        }
                        if let Some((glyph, id)) = more {
                            b.knob(Rect::around(x + wide - 14.0, middle, 32.0, 32.0), glyph, 13.0, false, Hot::Piece(*id));
                        }
                    }
                    y += 40.0 + self.space * 0.5;
                }
                Kind::Looks(looks) => {
                    let sample = (wide - 12.0 * (COLUMNS - 1) as f32) / COLUMNS as f32;
                    for (i, (name, colours, is_chosen)) in looks.iter().enumerate() {
                        let hot = Hot::Look(i);
                        let give = b.give(&hot);
                        let place = Rect::new(x + (i % COLUMNS) as f32 * (sample + 12.0), y + (i / COLUMNS) as f32 * 84.0, sample, 56.0);
                        let seen = Rect::around(place.centre().0, place.centre().1, sample * give, 56.0 * give);
                        b.c.fill(seen, 10.0, colours[0]);
                        b.c.stroke(seen, 10.0, 1.0, edge());
                        b.c.fill(Rect::new(seen.x + 10.0, seen.y + 12.0, 34.0, 6.0), 3.0, colours[1]);
                        b.c.fill(Rect::new(seen.x + 10.0, seen.y + 24.0, 22.0, 6.0), 3.0, colours[1].fade(0.5));
                        b.c.fill(Rect::around(seen.right() - 16.0, seen.bottom() - 15.0, 14.0, 14.0), 7.0, colours[2]);
                        if *is_chosen {
                            b.c.stroke(seen.inset(-3.5), 13.0, 2.0, theme::accent());
                        }
                        b.middle(name, BELOW, (place.centre().0, place.bottom() + 13.0), if *is_chosen { theme::ink() } else { theme::muted() });
                        b.hot.push((place, hot));
                    }
                    y += looks.len().div_ceil(COLUMNS) as f32 * 84.0 - 4.0 + self.space;
                }
                Kind::Line => {
                    b.c.fill(Rect::new(x, y, wide, 1.0), 0.0, edge());
                    y += 1.0 + self.space;
                }
            }
        }
        if row.is_some() {
            y += 32.0 + self.space;
        }
        y - begin - self.space + self.edge * 2.0
    }
}
