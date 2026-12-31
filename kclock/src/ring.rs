//! What is there while something rings: a card for each at the top of the screen. The bar starts it when the time has
//! come, also over a game.

use crate::{look, tune};
use kit::clock::{self, Due, MINUTE};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Rect, Spring, Style, Text, View, Win};
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Tells its window from the others of the suite.
const OWN: PCWSTR = w!("ksuite ring");
const CARD: (f32, f32) = (400.0, 92.0);
const GAP: f32 = 10.0;
const SHADE: f32 = 24.0;
const MORE: u32 = WM_APP + 80;
const REVEAL: u32 = WM_APP + 81;
const TICK: usize = 1;
/// Nobody is there then, and it goes on without a sound.
const PATIENCE: u128 = 5 * MINUTE as u128;
/// How many fit before the rest has to wait its turn.
const MOST: usize = 5;

#[derive(Clone, Copy, PartialEq)]
enum Hot {
    Stop(usize),
    Snooze(usize),
}

pub struct Ring {
    due: Vec<Due>,
    playing: Option<tune::Playing>,
    began: Instant,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    seen: Spring,
    text: Text,
}

/// Rings for what is due. If something rings already, that one takes it on.
pub fn run() {
    if kit::window::hand_over(OWN, "") {
        return;
    }
    let due = clock::change(|all| all.take_due(clock::now()));
    if due.is_empty() {
        return;
    }
    let ring = Ring::new(due);
    let Ok(win) = Win::overlay("Clock", WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(ring)) else { return };
    win.sign(OWN);
    win.tell(Event::User(MORE, 0, 0));
    kit::window::run();
}

impl Ring {
    pub fn new(due: Vec<Due>) -> Self {
        Self { due, playing: None, began: Instant::now(), over: None, held: None, hot: Vec::new(), seen: Spring::at(0.0), text: Text::new() }
    }

    fn shown(&self) -> usize {
        self.due.len().min(MOST)
    }

    pub fn size(&self) -> (f32, f32) {
        (CARD.0 + 2.0 * SHADE, SHADE + self.shown() as f32 * (CARD.1 + GAP) + SHADE)
    }

    /// What there is changed: the window follows, and the first that was not missed is heard.
    fn follow(&mut self, win: Win) {
        if self.due.is_empty() {
            self.playing = None;
            self.seen.to = 0.0;
            return win.redraw();
        }
        self.seen.to = 1.0;
        let (area, scale) = kit::window::screen_at(kit::window::pointer(), true);
        let (w, h) = self.size();
        win.lay(Rect::new(area.x + (area.w - w) / 2.0, area.y, w, h), scale);
        let heard = self.due.iter().find(|due| !due.is_missed).map(|due| due.tune);
        self.playing = heard.map(|which| tune::play(which, false));
        win.timer(TICK, 1000, 100);
        win.post(REVEAL, 0, 0);
        win.redraw();
    }

    fn answer(&mut self, win: Win, hot: Hot) {
        let (Hot::Stop(at) | Hot::Snooze(at)) = hot;
        let due = self.due.remove(at);
        if let (Hot::Snooze(_), Some((minute, snooze))) = (hot, due.alarm) {
            let again = clock::now() + snooze as u64 * MINUTE;
            clock::change(|all| {
                if let Some(alarm) = all.alarms.iter_mut().find(|alarm| alarm.minute == minute && alarm.name == due.name) {
                    alarm.again = Some(again);
                }
            });
        }
        self.began = Instant::now();
        self.follow(win);
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    pub fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        self.hot.clear();
        let seen = self.seen.x.clamp(0.0, 1.0);
        for i in 0..self.shown() {
            let due = self.due[i].clone();
            let card = Rect::new(SHADE, 12.0 + i as f32 * (CARD.1 + GAP) - 16.0 * (1.0 - self.seen.x), CARD.0, CARD.1);
            c.shadow(Rect { y: card.y + 6.0, ..card }, 18.0, 18.0, rgba(0x000000, 70).fade(seen));
            c.fill(card, 18.0, theme::pick(rgb(0xFBFBFD), theme::panel()).fade(seen));
            c.stroke(card, 18.0, 1.0, theme::shade(22).fade(seen));
            let (x, y) = (card.x + 38.0, card.centre().1);
            c.fill(Rect::around(x, y, 44.0, 44.0), 22.0, theme::tint(0.2).fade(seen));
            self.text.draw(c, if due.alarm.is_some() { "\u{EA8F}" } else { "\u{E916}" }, Style::icon(19.0), (x, y), Align::Centre, theme::accent().fade(seen));
            let (title, about) = said(&due);
            let is_put_off = due.alarm.is_some_and(|(_, snooze)| snooze > 0);
            let left = card.x + 72.0;
            let mut right = card.right() - 14.0;
            for (hot, name) in [(Hot::Stop(i), Some("Stop")), (Hot::Snooze(i), is_put_off.then_some("Snooze"))] {
                let Some(name) = name else { continue };
                let style = Style::ui(13.0, 600);
                let wide = self.text.width(name, style) + 30.0;
                let button = Rect::new(right - wide, y - 17.0, wide, 34.0);
                let is_main = hot == Hot::Stop(i);
                let (fill, ink) = if is_main { (theme::accent(), theme::WHITE) } else { (theme::shade(20), theme::ink()) };
                c.fill(button, 17.0, fill.fade(seen));
                if self.over == Some(hot) {
                    c.fill(button, 17.0, theme::hover().fade(seen));
                }
                self.text.draw(c, name, style, button.centre(), Align::Centre, ink.fade(seen));
                self.hot.push((button, hot));
                right = button.x - 8.0;
            }
            self.text.draw_fit(c, &title, Style::ui(17.0, 650), (left, y - 11.0), right - left, theme::ink().fade(seen));
            self.text.draw_fit(c, &about, Style::ui(12.5, 450), (left, y + 12.0), right - left, theme::muted().fade(seen));
        }
    }
}

/// The large line and the one below it.
fn said(due: &Due) -> (String, String) {
    let time = look::time_of(due.at);
    let title = |other: &str| if due.name.is_empty() { other.to_string() } else { due.name.clone() };
    match (due.alarm.is_some(), due.is_missed) {
        (true, false) => (title("Alarm"), time),
        (false, false) => (title("Time is up"), format!("Timer, {time}")),
        (true, true) => (title("Alarm"), format!("Missed at {time}")),
        (false, true) => (title("Timer"), format!("Was over at {time}")),
    }
}

impl View for Ring {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(MORE, ..) => self.follow(win),
            Event::User(WM_COPYDATA, ..) => {
                while win.handed().is_some() {}
                let more = clock::change(|all| all.take_due(clock::now()));
                if !more.is_empty() {
                    self.due.extend(more);
                    self.began = Instant::now();
                    self.follow(win);
                }
            }
            Event::User(REVEAL, ..) => win.show(SW_SHOWNA),
            Event::Timer(TICK) if self.playing.is_some() && self.began.elapsed().as_millis() > PATIENCE => {
                self.due.iter_mut().for_each(|due| due.is_missed = true);
                self.playing = None;
                win.redraw();
            }
            Event::Move(x, y) => {
                self.over = self.at(x, y);
                win.redraw();
            }
            Event::Leave => {
                self.over = None;
                win.redraw();
            }
            Event::Down(Button::Left, x, y) => self.held = self.at(x, y),
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.answer(win, hot);
                }
            }
            Event::Close => kit::window::quit(),
            _ => {}
        }
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        let moving = self.seen.step(dt, 0.28, 0.85);
        self.draw(c);
        if self.due.is_empty() && self.seen.x < 0.02 {
            kit::window::quit();
            return false;
        }
        moving || self.due.is_empty()
    }
}

/// How it looks, for checks.
pub fn picture(scale: f32) -> Canvas {
    let at = clock::now();
    let due = |name: &str, alarm, is_missed| Due { at, name: name.into(), tune: 0, alarm, is_missed };
    let mut ring = Ring::new(vec![due("Wake up", Some((450, 10)), false), due("", None, false), due("Take the bread out of the oven", Some((60, 10)), true)]);
    ring.seen.jump(1.0);
    let (w, h) = ring.size();
    let mut canvas = Canvas::with_margin(w as i32, h as i32, 0, scale);
    ring.draw(&mut canvas);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_it_is() {
        let due = |name: &str, alarm, is_missed| said(&Due { at: clock::now(), name: name.into(), tune: 0, alarm, is_missed });
        assert_eq!(due("Tea", None, false).0, "Tea");
        assert_eq!(due("", None, false).0, "Time is up");
        assert!(due("", Some((450, 10)), true).1.starts_with("Missed at "));
    }
}
