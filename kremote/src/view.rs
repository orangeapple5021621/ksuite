//! The form: which PC, as whom, and what both share.

use crate::wish::Wish;
use kit::window::{key_down, Pointer};
use kit::{far, theme, Align, Button, Canvas, Event, Hit, Input, Rect, Spring, Style, Text, Win};
use std::collections::HashMap;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const HEADER: f32 = 48.0;
const EDGE: f32 = 20.0;
const FIELD: f32 = 46.0;
const ROW: f32 = 46.0;
const SMALL: Style = Style::ui(12.5, 450);
const STRONG: Style = Style::ui(14.0, 600);
/// So many of the PCs from before fit beside each other.
const MOST: usize = 6;

/// A name, what it means, and what it switches.
type Choice = (&'static str, &'static str, fn(&mut Wish) -> &mut bool);
const CHOICES: [Choice; 6] = [
    ("Fill the screen", "", |wish| &mut wish.fills_screen),
    ("Its sound comes out here", "", |wish| &mut wish.has_sound),
    ("It hears my microphone", "", |wish| &mut wish.has_microphone),
    ("Copy here, paste there", "It can also read what you copy here", |wish| &mut wish.shares_copies),
    ("It sees my drives", "And can change what is on them", |wish| &mut wish.shares_drives),
    ("It prints on my printers", "", |wish| &mut wish.shares_printers),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Field(usize),
    Known(usize),
    Choice(usize),
    Connect,
}

pub struct View {
    wish: Wish,
    problem: Option<String>,
    /// The PC, and the name there.
    fields: [Input; 2],
    typing: usize,
    known: Vec<String>,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    text: Text,
}

impl View {
    pub fn new(wish: Wish, problem: Option<String>) -> Self {
        let problem = problem.or_else(|| wish.is_program.then(|| "This file is for a single program of another PC, which only Windows' own Remote Desktop can show".into()));
        let mut known = far::before();
        known.truncate(MOST);
        let mut view = Self {
            fields: [&wish.pc, &wish.user].map(|text| Input::new(text, 0)),
            typing: 0,
            wish,
            problem,
            known,
            over: None,
            held: None,
            hot: Vec::new(),
            glow: HashMap::new(),
            text: Text::new(),
        };
        if view.wish.pc.is_empty() && view.wish.file.is_empty() {
            if let Some(last) = view.known.first().cloned() {
                view.take(&last);
            }
        }
        view
    }

    fn take(&mut self, pc: &str) {
        self.fields = [Input::new(pc, pc.len()), Input::new(&far::user(pc), 0)];
        self.typing = 0;
    }

    fn may_connect(&self) -> bool {
        far::is_address(self.fields[0].text().trim()) && !self.wish.is_program
    }

    fn connect(&mut self, win: Win) {
        if !self.may_connect() {
            return;
        }
        let [pc, user] = [0, 1].map(|i| self.fields[i].text().trim().to_string());
        let wish = Wish { pc, user, ..self.wish.clone() };
        wish.keep();
        // Both windows are of this program, and this one may only go once it is out of its own event.
        kit::window::later(move || crate::begin(wish));
        win.close();
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => win.ask_to_close(),
            Hot::Connect => self.connect(win),
            Hot::Known(at) => {
                let pc = self.known[at].clone();
                self.take(&pc);
            }
            Hot::Choice(at) => {
                let part = CHOICES[at].2(&mut self.wish);
                *part = !*part;
            }
            Hot::Field(_) => {}
        }
    }
}

impl kit::View for View {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => {
                let over = self.at(x, y);
                if over == self.over {
                    return;
                }
                self.over = over;
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.held = self.at(x, y);
                if let Some(Hot::Field(at)) = self.held {
                    self.typing = at;
                    if let Some((area, _)) = self.hot.iter().find(|(_, hot)| *hot == Hot::Field(at)).copied() {
                        self.fields[at].click(&mut self.text, STRONG, area.x + 14.0, x);
                    }
                }
            }
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                    if matches!(hot, Hot::Close | Hot::Connect) {
                        return;
                    }
                }
            }
            Event::Key(key) => match VIRTUAL_KEY(key) {
                VK_ESCAPE => return win.ask_to_close(),
                VK_W if key_down(VK_CONTROL) => return win.ask_to_close(),
                VK_RETURN => return self.connect(win),
                VK_TAB => {
                    self.typing = 1 - self.typing;
                    let length = self.fields[self.typing].text().len();
                    self.fields[self.typing].go(0, false);
                    self.fields[self.typing].go(length, true);
                }
                _ => _ = self.fields[self.typing].key(key),
            },
            Event::Char(c) if !c.is_control() => self.fields[self.typing].char(c),
            Event::Close => return kit::window::quit(),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if self.at(x, y).is_none() && y < HEADER { Hit::Drag } else { Hit::Client }
    }

    fn pointer(&self) -> Pointer {
        if matches!(self.over, Some(Hot::Field(_))) { Pointer::Text } else { Pointer::Arrow }
    }
}

/// How it looks.
impl View {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        for hot in [self.over, self.held].into_iter().flatten() {
            self.glow.entry(hot).or_default();
        }
        let (over, mut moving) = (self.over, false);
        self.glow.iter_mut().for_each(|(hot, glow)| {
            glow.to = (over == Some(*hot)) as u8 as f32;
            moving |= glow.step(dt, 0.14, 1.0);
        });
        c.clear(theme::page());
        self.hot.clear();
        self.text.draw(c, "Remote Desktop", Style::ui(15.0, 600), (EDGE, HEADER / 2.0), Align::Left, theme::ink());
        let close = Rect::around(w - 26.0, HEADER / 2.0, 32.0, 32.0);
        self.hover(c, close, 9.0, Hot::Close);
        self.text.draw(c, "\u{E8BB}", Style::icon(10.5), close.centre(), Align::Centre, theme::ink());

        let wide = w - 2.0 * EDGE;
        let mut y = HEADER;
        if let Some(problem) = self.problem.clone() {
            y = self.draw_words(c, (EDGE, y), wide, &problem, theme::danger()) + 10.0;
        } else if !self.wish.file.is_empty() {
            let words = format!("{} asks for this. Only go on if you know who it is from.", self.wish.file);
            y = self.draw_words(c, (EDGE, y), wide, &words, theme::muted()) + 10.0;
        }
        for (i, hint) in ["Name or address of the other PC", "Your name there"].into_iter().enumerate() {
            let field = Rect::new(EDGE, y, wide, FIELD);
            c.fill(field, 12.0, theme::card());
            self.hot.push((field, Hot::Field(i)));
            let inner = Rect { x: field.x + 14.0, w: field.w - 28.0, ..field };
            if self.fields[i].is_empty() {
                self.text.draw(c, hint, STRONG, (inner.x + 2.0, field.centre().1), Align::Left, theme::faint());
            }
            if self.typing == i {
                self.fields[i].draw(c, &mut self.text, STRONG, inner, theme::ink());
            } else {
                self.text.draw_fit(c, self.fields[i].text(), STRONG, (inner.x, field.centre().1), inner.w, theme::ink());
            }
            y += FIELD + 8.0;
        }
        y = self.draw_known(c, Rect::new(EDGE, y, wide, 0.0));
        let card = Rect::new(EDGE, y, wide, ROW * CHOICES.len() as f32 + 8.0);
        c.fill(card, 14.0, theme::card());
        for (i, (name, note, part)) in CHOICES.into_iter().enumerate() {
            let row = Rect::new(card.x + 4.0, card.y + 4.0 + i as f32 * ROW, card.w - 8.0, ROW);
            self.hover(c, row, 11.0, Hot::Choice(i));
            let middle = row.centre().1;
            self.text.draw(c, name, Style::ui(13.5, 500), (row.x + 12.0, middle - if note.is_empty() { 0.0 } else { 8.0 }), Align::Left, theme::ink());
            if !note.is_empty() {
                self.text.draw(c, note, Style::ui(11.5, 450), (row.x + 12.0, middle + 10.0), Align::Left, theme::muted());
            }
            let is_on = *part(&mut self.wish);
            let track = Rect::around(row.right() - 34.0, middle, 44.0, 24.0);
            c.fill(track, 12.0, if is_on { theme::accent() } else { theme::shade(46) });
            c.fill(Rect::around(track.centre().0 + if is_on { 10.0 } else { -10.0 }, middle, 18.0, 18.0), 9.0, theme::WHITE);
        }
        let button = Rect::new(EDGE, h - EDGE - 44.0, wide, 44.0);
        let is_ready = self.may_connect();
        c.fill(button, 14.0, if is_ready { theme::accent() } else { theme::shade(30) });
        if is_ready {
            self.hover(c, button, 14.0, Hot::Connect);
        }
        self.text.draw(c, "Connect", STRONG, button.centre(), Align::Centre, if is_ready { theme::WHITE } else { theme::muted() });
        moving
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held == Some(hot) && self.over == Some(hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow.get(&hot).map_or(0.0, |glow| glow.x)));
        self.hot.push((area, hot));
    }

    /// Writes several lines. Returns where they end.
    fn draw_words(&mut self, c: &mut Canvas, (x, mut y): (f32, f32), wide: f32, words: &str, ink: kit::Color) -> f32 {
        let starts = self.text.rows(words, SMALL, wide);
        let ends = starts.iter().skip(1).copied().chain([words.len() as u32]);
        for (from, to) in starts.iter().zip(ends).take(4) {
            self.text.draw(c, words[*from as usize..to as usize].trim_end(), SMALL, (x, y + 9.0), Align::Left, ink);
            y += 19.0;
        }
        y
    }

    /// The PCs from before, as many as fit into one line.
    fn draw_known(&mut self, c: &mut Canvas, area: Rect) -> f32 {
        if self.known.is_empty() || !self.wish.file.is_empty() {
            return area.y;
        }
        let mut x = area.x;
        for (i, pc) in self.known.clone().iter().enumerate() {
            let wide = (self.text.width(pc, SMALL) + 26.0).min(area.w);
            if x + wide > area.right() {
                break;
            }
            let pill = Rect::new(x, area.y, wide, 28.0);
            let is_it = self.fields[0].text() == pc;
            c.fill(pill, 14.0, if is_it { theme::tint(0.22) } else { theme::card() });
            self.hover(c, pill, 14.0, Hot::Known(i));
            self.text.draw_fit(c, pc, SMALL, (pill.x + 13.0, pill.centre().1), wide - 24.0, if is_it { theme::ink() } else { theme::muted() });
            x += wide + 6.0;
        }
        area.y + 38.0
    }
}

/// How it looks, for checks.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let wish = Wish { pc: "office-pc".into(), user: "kim".into(), has_sound: true, shares_copies: true, ..Wish::default() };
    let mut view = match kind {
        "empty" => View::new(Wish { file: String::new(), ..Wish::default() }, None),
        "problem" => View::new(wish, Some("The other PC cannot be found. Look whether it is switched on and allows this.".into())),
        "file" => View::new(Wish { file: "Office.rdp".into(), shares_drives: true, ..wish }, None),
        _ => View::new(wish, None),
    };
    view.known = if kind == "empty" { Vec::new() } else { vec!["office-pc".into(), "192.0.2.17".into(), "living room".into()] };
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    view.draw(&mut canvas, 1.0);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_pc_can_be_connected_to() {
        let mut view = View::new(Wish { pc: "office".into(), ..Wish::default() }, None);
        assert!(view.may_connect());
        view.fields[0] = Input::new("/shadow:1", 0);
        assert!(!view.may_connect());
        assert!(!View::new(Wish { pc: "office".into(), is_program: true, ..Wish::default() }, None).may_connect());
    }

    #[test]
    fn every_look_can_be_drawn() {
        for kind in ["empty", "problem", "file", "usual"] {
            picture(kind, 460, 560, 1.0);
        }
    }
}
