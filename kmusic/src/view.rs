//! The window around the page: what shows before it is there, and when it cannot be reached.

use crate::look::Look;
use crate::page::{self, Page};
use kit::{theme, Align, Button, Canvas, Event, Hit, Rect, Style, Text, View, Win};
use std::path::PathBuf;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const OPEN: u32 = WM_APP + 1;
const PICTURE: usize = 1;
const TRIM: usize = 2;
/// A strip above the page that belongs to the window, so its top edge can be dragged.
const EDGE: i32 = 5;
const HEADER: f32 = 64.0;

#[derive(Clone, Copy, PartialEq)]
enum Hot {
    Close,
    Maximise,
    Minimise,
    Again,
}

#[derive(PartialEq)]
enum State {
    Starting,
    Showing,
    Lost,
}

pub struct Player {
    address: String,
    folder: PathBuf,
    picture: Option<String>,
    page: Option<Page>,
    look: Look,
    state: State,
    text: Text,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    turn: f32,
}

impl Player {
    pub fn new(address: &str, folder: PathBuf) -> Self {
        Self {
            address: address.to_string(),
            folder,
            picture: None,
            page: None,
            look: Look::load(kit::settings::Settings::load().text("spotify theme")),
            state: State::Starting,
            text: Text::new(),
            hot: Vec::new(),
            over: None,
            turn: 0.0,
        }
    }

    pub fn saving_to(self, path: &str) -> Self {
        Self { picture: Some(path.to_string()), ..self }
    }

    fn open(&mut self, win: Win) {
        self.state = State::Starting;
        match &self.page {
            Some(page) => page.go(&self.address),
            None => page::open(win, &self.folder, &self.look),
        }
        win.redraw();
    }

    fn fit(&self, win: Win) {
        let mut area = RECT::default();
        let _ = unsafe { GetClientRect(win.hwnd, &mut area) };
        if !win.maximised() {
            area.top = (EDGE as f32 * win.scale()).round() as i32;
        }
        if let Some(page) = self.page.as_ref().filter(|_| area.bottom > area.top) {
            page.place(area);
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => win.post(WM_CLOSE, 0, 0),
            Hot::Maximise => win.command(if win.maximised() { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Again => {
                // The engine itself may be what stopped, so it starts afresh too.
                self.page.take().into_iter().for_each(Page::close);
                self.open(win);
            }
        }
    }

    fn told(&mut self, win: Win, message: u32) {
        match message {
            OPEN => self.open(win),
            page::READY => {
                self.page = page::take();
                self.fit(win);
                self.open(win);
            }
            page::LOADED => {
                self.state = State::Showing;
                if let Some(page) = &self.page {
                    page.show(!win.minimised());
                    page.focus();
                }
                if self.picture.is_some() {
                    win.timer(PICTURE, 6000, 0);
                }
            }
            page::LOST => {
                self.state = State::Lost;
                self.page.iter().for_each(|page| page.show(false));
                if self.picture.is_some() {
                    win.post(WM_CLOSE, 0, 0);
                }
            }
            page::MINIMISE => self.press(win, Hot::Minimise),
            page::MAXIMISE => self.press(win, Hot::Maximise),
            WM_MOVE => return self.page.iter().for_each(Page::moved),
            _ => return,
        }
        win.redraw();
    }
}

impl View for Player {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(message, ..) => self.told(win, message),
            Event::Resized => {
                self.fit(win);
                if let Some(page) = self.page.as_ref().filter(|_| self.state == State::Showing) {
                    page.show(true);
                    page.rest(false);
                }
            }
            Event::Shown(false) => {
                if let Some(page) = &self.page {
                    page.show(false);
                    page.rest(true);
                    // The engine tidies up by itself first.
                    win.timer(TRIM, 15000, 2000);
                }
            }
            Event::Timer(TRIM) => {
                win.stop_timer(TRIM);
                if let Some(page) = self.page.as_ref().filter(|_| win.minimised()) {
                    page.trim();
                    kit::window::trim_memory();
                }
            }
            Event::Active(on) => {
                if let Some(page) = self.page.as_ref().filter(|_| !win.minimised()) {
                    page.rest(!on);
                    if on {
                        page.focus();
                    }
                }
            }
            Event::Timer(PICTURE) => {
                win.stop_timer(PICTURE);
                if let (Some(page), Some(path)) = (&self.page, self.picture.take()) {
                    page.picture(path, move || win.post(WM_CLOSE, 0, 0));
                }
            }
            Event::Move(x, y) => {
                let over = self.at(x, y);
                if over != self.over {
                    self.over = over;
                    win.redraw();
                }
            }
            Event::Leave => {
                self.over = None;
                win.redraw();
            }
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.at(x, y) {
                    self.press(win, hot);
                }
            }
            Event::Close => {
                self.page.take().or_else(page::take).into_iter().for_each(Page::close);
                kit::window::quit();
            }
            _ => {}
        }
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        let Look { back, ink, .. } = self.look;
        c.clear(back);
        self.hot.clear();
        if self.state == State::Showing {
            return false;
        }
        let (w, h) = (c.w as f32, c.h as f32);
        for (i, (hot, glyph)) in
            [(Hot::Close, "\u{E8BB}"), (Hot::Maximise, "\u{E922}"), (Hot::Minimise, "\u{E921}")].into_iter().enumerate()
        {
            let area = Rect::around(w - 30.0 - i as f32 * 36.0, 37.0, 32.0, 32.0);
            self.button(c, area, 10.0, hot, back);
            self.text.draw(c, glyph, Style::icon(11.0), area.centre(), Align::Centre, ink);
        }
        let (x, y) = (w / 2.0, h / 2.0);
        if self.state == State::Starting {
            self.turn = (self.turn + dt * 0.9) % 1.0;
            for dot in 0..8 {
                let part = dot as f32 / 8.0;
                let (sin, cos) = (part * std::f32::consts::TAU).sin_cos();
                let strength = 1.0 - (self.turn - part).rem_euclid(1.0);
                c.fill(Rect::around(x + cos * 13.0, y + sin * 13.0, 5.0, 5.0), 2.5, theme::accent().fade(0.15 + 0.85 * strength));
            }
            return true;
        }
        self.text.draw(c, "Can't reach Spotify", Style::ui(20.0, 600), (x, y - 40.0), Align::Centre, ink);
        self.text.draw(c, "Check your internet connection.", Style::ui(13.5, 400), (x, y - 12.0), Align::Centre, ink.fade(0.6));
        let again = Rect::around(x, y + 32.0, 116.0, 36.0);
        self.button(c, again, 18.0, Hot::Again, ink.fade(0.08));
        self.text.draw(c, "Try again", Style::ui(13.5, 500), (again.centre().0, again.centre().1 - 0.5), Align::Centre, ink);
        false
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if y < HEADER && self.at(x, y).is_none() { Hit::Drag } else { Hit::Client }
    }

    fn rows(&self) -> i32 {
        if self.state == State::Showing { EDGE } else { i32::MAX }
    }
}

impl Player {
    fn button(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot, color: kit::Color) {
        c.fill(area, radius, color);
        if self.over == Some(hot) {
            c.fill(area, radius, self.look.ink.fade(0.06));
        }
        self.hot.push((area, hot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Set KMUSIC_PICTURES to a folder to look at the results.
    #[test]
    fn waiting_and_lost_can_be_seen_and_pressed() {
        let win = Win { hwnd: Default::default() };
        for (name, state, buttons) in [("starting", State::Starting, 3), ("lost", State::Lost, 4)] {
            let mut player = Player { state, over: Some(Hot::Close), turn: 0.3, ..Player::new("", PathBuf::new()) };
            let mut canvas = Canvas::new(1240, 800);
            assert_eq!(player.frame(win, &mut canvas, 0.01), name == "starting");
            assert_eq!(player.hot.len(), buttons);
            assert!(player.at(1210.0, 37.0) == Some(Hot::Close) && player.hit(1210.0, 37.0) == Hit::Client && player.hit(300.0, 30.0) == Hit::Drag);
            assert!(canvas.pixels().iter().any(|p| *p != canvas.pixels()[0]));
            if let Ok(folder) = std::env::var("KMUSIC_PICTURES") {
                canvas.save(&format!("{folder}/{name}.bmp")).unwrap();
            }
        }
    }
}
