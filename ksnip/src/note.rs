//! A short word at the top of the screen, and the clock that counts down to a picture.

use kit::window::{pointer, screen_at};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Rect, Spring, Style, Text, View, Win};
use std::time::Instant;
use windows::core::{w, Result};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::*;

const SHADE: f32 = 26.0;
const HIGH: f32 = 42.0;
const LEAVE: usize = 1;
const STAYS: u32 = 1900;
const WORDS: Style = Style::ui(13.0, 500);

pub struct Note {
    words: String,
    colour: Option<u32>,
    glyph: &'static str,
    text: Text,
    seen: Spring,
    after: Option<Box<dyn FnOnce()>>,
}

impl Note {
    /// Shows it and runs `after` once it is gone.
    pub fn show(glyph: &'static str, words: impl Into<String>, colour: Option<u32>, after: impl FnOnce() + 'static) -> Result<()> {
        let mut note = Self::new(glyph, words.into(), colour);
        note.after = Some(Box::new(after));
        note.seen.to = 1.0;
        let wide = note.wide() + SHADE * 2.0;
        let win = Win::overlay("ksnip card", WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, Box::new(note))?;
        win.sign(w!("ksnip card"));
        let (area, scale) = screen_at(pointer(), true);
        win.lay(Rect::new((area.x + (area.w - wide) / 2.0).round(), area.y, wide, HIGH + SHADE + 14.0), scale);
        win.show(SW_SHOWNA);
        win.timer(LEAVE, STAYS, 50);
        Ok(())
    }

    fn new(glyph: &'static str, words: String, colour: Option<u32>) -> Self {
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        Self { words, colour, glyph, text: Text::new(), seen: Spring::default(), after: None }
    }

    fn wide(&mut self) -> f32 {
        self.words = self.text.fit(&self.words, WORDS, 420.0);
        (self.text.width(&self.words, WORDS) + 62.0).ceil()
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let seen = self.seen.x.clamp(0.0, 1.0);
        let pill = Rect::new(SHADE, 12.0 - 12.0 * (1.0 - self.seen.x), c.w as f32 - SHADE * 2.0, HIGH);
        c.shadow(Rect { y: pill.y + 5.0, ..pill }, HIGH / 2.0, 14.0, rgba(0x000000, 60).fade(seen));
        c.fill(pill, HIGH / 2.0, theme::pick(rgb(0xFBFBFD), theme::panel()).fade(seen));
        c.stroke(pill, HIGH / 2.0, 1.0, theme::shade(22).fade(seen));
        let y = pill.centre().1;
        match self.colour {
            Some(colour) => {
                let dot = Rect::around(pill.x + 25.0, y, 20.0, 20.0);
                c.fill(dot, 10.0, rgb(colour & 0xFF_FFFF).fade(seen));
                c.stroke(dot, 10.0, 1.0, theme::shade(50).fade(seen));
            }
            None => _ = self.text.draw(c, self.glyph, Style::icon(16.0), (pill.x + 25.0, y), Align::Centre, theme::accent().fade(seen)),
        }
        self.text.draw(c, &self.words, WORDS, (pill.x + 44.0, y - 0.5), Align::Left, theme::ink().fade(seen));
    }
}

impl View for Note {
    fn event(&mut self, win: Win, event: Event) {
        if matches!(event, Event::Timer(LEAVE) | Event::Close | Event::User(WM_COPYDATA, ..)) {
            win.stop_timer(LEAVE);
            self.seen.to = 0.0;
            win.redraw();
        }
    }

    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let moving = self.seen.step(dt, 0.26, 0.85);
        self.draw(canvas);
        if self.seen.to == 0.0 && self.seen.x < 0.02 {
            if let Some(after) = self.after.take() {
                win.hide();
                kit::window::later(after);
            }
            return false;
        }
        moving
    }
}

/// Counts the seconds down. A click or Escape calls it off.
pub struct Clock {
    begin: Instant,
    seconds: u32,
    text: Text,
    seen: Spring,
    after: Option<Box<dyn FnOnce(bool)>>,
}

const DIAL: f32 = 68.0;

impl Clock {
    /// Runs `after` when the time has come, or with false when it was called off.
    pub fn start(seconds: u32, after: impl FnOnce(bool) + 'static) -> Result<()> {
        let clock = Self { begin: Instant::now(), seconds, text: Text::new(), seen: Spring { to: 1.0, ..Default::default() }, after: Some(Box::new(after)) };
        let win = Win::overlay("ksnip card", WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(clock))?;
        win.sign(w!("ksnip card"));
        let (area, scale) = screen_at(pointer(), true);
        let long = DIAL + SHADE * 2.0;
        win.lay(Rect::new(area.right() - long, area.bottom() - long, long, long), scale);
        win.show(SW_SHOWNA);
        Ok(())
    }

    fn end(&mut self, win: Win, comes: bool) {
        if let Some(after) = self.after.take() {
            win.hide();
            kit::window::later(move || {
                // Gone from the screen before that is looked at.
                crate::native::settle();
                after(comes)
            });
        }
    }

    fn draw(&mut self, c: &mut Canvas, left: f32) {
        c.clear(rgba(0, 0));
        let (seen, middle) = (self.seen.x.clamp(0.0, 1.0), SHADE + DIAL / 2.0);
        let dial = Rect::around(middle, middle, DIAL * (0.85 + 0.15 * self.seen.x), DIAL * (0.85 + 0.15 * self.seen.x));
        c.shadow(Rect { y: dial.y + 5.0, ..dial }, dial.h / 2.0, 14.0, rgba(0x000000, 70).fade(seen));
        c.fill(dial, dial.h / 2.0, theme::pick(rgb(0xFBFBFD), theme::panel()).fade(seen));
        c.ring(middle, middle, dial.w / 2.0 - 5.0, 3.5, 1.0, theme::shade(26).fade(seen));
        c.ring(middle, middle, dial.w / 2.0 - 5.0, 3.5, left / self.seconds.max(1) as f32, theme::accent().fade(seen));
        self.text.draw(c, &format!("{}", left.ceil().max(1.0)), Style::ui(23.0, 600), (middle, middle - 1.0), Align::Centre, theme::ink().fade(seen));
    }
}

impl View for Clock {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Up(Button::Left | Button::Right, ..) | Event::Close | Event::User(WM_COPYDATA, ..) => self.end(win, false),
            Event::Key(key) if key == VK_ESCAPE.0 => self.end(win, false),
            _ => {}
        }
    }

    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool {
        self.seen.step(dt, 0.26, 0.85);
        let left = self.seconds as f32 - self.begin.elapsed().as_secs_f32();
        self.draw(canvas, left.max(0.0));
        if left <= 0.0 {
            self.end(win, true);
        }
        left > 0.0
    }
}

/// `--shot note` and `--shot clock`
pub fn picture(clock: bool) -> Canvas {
    if clock {
        let mut clock = Clock { begin: Instant::now(), seconds: 5, text: Text::new(), seen: Spring::at(1.0), after: None };
        let mut canvas = Canvas::new((DIAL + SHADE * 2.0) as i32, (DIAL + SHADE * 2.0) as i32);
        clock.draw(&mut canvas, 3.4);
        return canvas;
    }
    let mut note = Note::new("", "#FF8A2B copied".into(), Some(0xFF8A2B));
    note.seen = Spring::at(1.0);
    let mut canvas = Canvas::new((note.wide() + SHADE * 2.0) as i32, (HIGH + SHADE + 14.0) as i32);
    note.draw(&mut canvas);
    canvas
}
