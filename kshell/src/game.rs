//! Win+G without the Game Bar: takes a picture or a film of the game, shows what the PC is busy with, and sets how loud
//! every program is. Gone again as soon as something else is clicked.

use crate::status::{mixer, Channel, Reader, Status};
use crate::volume;
use kit::window::{monitor_at_cursor, screen_at, switch_to};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Rect, Spring, Style, Text, View, Win};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "kshell game";
/// A second Win+G closes it. Carries 1 for a picture before that, and 2 for a film.
const LEAVE: u32 = WM_APP + 1;
const TICK: usize = 1;
const SHADE: f32 = 34.0;
const WIDE: f32 = 460.0;
const EDGE: f32 = 20.0;
const HEAD: f32 = 52.0;
const LOADS: f32 = 54.0;
const BUTTONS: f32 = 56.0;
const SLIDER: f32 = 36.0;
const FOOT: f32 = 36.0;
/// More programs than this rarely make a sound at once.
const MOST: usize = 5;
const NAME: f32 = 130.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Close,
    Picture,
    Film,
    /// The first one is for everything, the others for one program each.
    Volume(usize),
}

struct Game {
    /// The window that was in front, which is taken a picture of and gets the keys back.
    back: HWND,
    name: String,
    is_filming: bool,
    reader: Option<Reader>,
    status: Status,
    channels: Vec<Channel>,
    levels: Vec<f32>,
    text: Text,
    seen: Spring,
    loads: [Spring; 3],
    over: Option<Spot>,
    held: Option<Spot>,
    /// What to do once it is out of the picture.
    after: Option<Spot>,
}

pub fn show() {
    if let Ok(open) = unsafe { FindWindowW(None, &HSTRING::from(TITLE)) } {
        return Win { hwnd: open }.post(LEAVE, 0, 0);
    }
    kit::window::init();
    let settings = kit::settings::Settings::load();
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut game = Game::new(unsafe { GetForegroundWindow() });
    game.reader = Some(Reader::new(&settings, true));
    game.channels = mixer().unwrap_or_default();
    game.channels.truncate(MOST);
    game.look();
    let (w, h) = (WIDE + SHADE * 2.0, game.tall() + SHADE * 2.0);
    let Ok(win) = Win::overlay(TITLE, WS_EX_TOPMOST, Box::new(game)) else { return };
    let screen = monitor_at_cursor();
    let (area, scale) = screen_at(POINT { x: screen.centre().0 as i32, y: screen.centre().1 as i32 }, true);
    win.lay(Rect::new((area.x + (area.w - w) / 2.0).round(), area.y - SHADE + 14.0, w, h), scale);
    win.show(SW_SHOWNORMAL);
    win.focus();
    win.timer(TICK, 1000, 100);
    kit::window::run();
}

/// Takes a picture or a film of the window in front. The panel steps aside for the one behind it.
pub fn take_front(is_film: bool) {
    match unsafe { FindWindowW(None, &HSTRING::from(TITLE)) } {
        Ok(open) => Win { hwnd: open }.post(LEAVE, 1 + is_film as usize, 0),
        Err(_) => take(unsafe { GetForegroundWindow() }, is_film),
    }
}

fn take(window: HWND, is_film: bool) {
    let Some(program) = kit::sibling(crate::apps::SNIPPING) else { return };
    let what = if is_film { "--film-of" } else { "--picture-of" };
    let _ = std::process::Command::new(program).args([what, &(window.0 as isize).to_string()]).spawn();
}

impl Game {
    fn new(back: HWND) -> Self {
        let mut title = [0u16; 200];
        let long = unsafe { GetWindowTextW(back, &mut title) } as usize;
        let name = if long == 0 || kit::sight::is_desktop_part(back) { "Desktop".into() } else { String::from_utf16_lossy(&title[..long]) };
        Self {
            back,
            name,
            is_filming: false,
            reader: None,
            status: Status::default(),
            channels: Vec::new(),
            levels: Vec::new(),
            text: Text::new(),
            seen: Spring { to: 1.0, ..Default::default() },
            loads: Default::default(),
            over: None,
            held: None,
            after: None,
        }
    }

    /// Reads everything that changes by itself.
    fn look(&mut self) {
        if let Some(reader) = &mut self.reader {
            self.status = reader.read(false);
        }
        for (load, now) in self.loads.iter_mut().zip([self.status.cpu, self.status.gpu, self.status.memory]) {
            load.to = now as f32 / 100.0;
        }
        self.is_filming = unsafe { FindWindowW(w!("ksuite"), w!("ksnip film")) }.is_ok();
        if !matches!(self.held, Some(Spot::Volume(_))) {
            let (all, is_muted) = volume::read();
            let others = self.channels.iter().map(|channel| unsafe { channel.control.GetMasterVolume() }.unwrap_or(0.0));
            self.levels = std::iter::once(if is_muted { 0.0 } else { all }).chain(others).collect();
        }
    }

    fn tall(&self) -> f32 {
        HEAD + LOADS + BUTTONS + self.levels.len() as f32 * SLIDER + FOOT
    }

    fn card(&self) -> Rect {
        Rect::new(SHADE, SHADE, WIDE, self.tall())
    }

    fn spots(&self) -> Vec<(Rect, Spot)> {
        let card = self.card();
        let (x, wide, buttons) = (card.x + EDGE, (WIDE - EDGE * 2.0 - 10.0) / 2.0, card.y + HEAD + LOADS);
        let mut spots = vec![
            (Rect::around(card.right() - 28.0, card.y + HEAD / 2.0, 34.0, 34.0), Spot::Close),
            (Rect::new(x, buttons, wide, 40.0), Spot::Picture),
            (Rect::new(x + wide + 10.0, buttons, wide, 40.0), Spot::Film),
        ];
        let line = |i: usize| Rect::new(x, buttons + BUTTONS + i as f32 * SLIDER, WIDE - EDGE * 2.0, SLIDER);
        spots.extend((0..self.levels.len()).map(|i| (line(i), Spot::Volume(i))));
        spots
    }

    fn at(&self, x: f32, y: f32) -> Option<Spot> {
        let (place, spot) = self.spots().into_iter().find(|(place, _)| place.has(x, y))?;
        (!matches!(spot, Spot::Volume(_)) || x > track(place).x - 10.0).then_some(spot)
    }

    fn set_volume(&mut self, i: usize, x: f32) {
        let Some((line, _)) = self.spots().into_iter().find(|(_, spot)| *spot == Spot::Volume(i)) else { return };
        let track = track(line);
        let level = ((x - track.x) / track.w).clamp(0.0, 1.0);
        self.levels[i] = level;
        match i.checked_sub(1) {
            None => volume::set(level),
            Some(channel) => _ = unsafe { self.channels[channel].control.SetMasterVolume(level, std::ptr::null()) },
        }
    }

    /// Goes, and does `after` once nothing of it is on the screen anymore.
    fn leave(&mut self, after: Option<Spot>) {
        if self.seen.to > 0.0 {
            (self.seen.to, self.after) = (0.0, after);
        }
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let seen = self.seen.x.clamp(0.0, 1.0);
        let card = self.card();
        c.shadow(Rect { y: card.y + 8.0, ..card }, 20.0, 20.0, rgba(0x000000, 90).fade(seen));
        c.fill(card, 20.0, theme::pick(rgb(0xFBFBFD), theme::panel()).fade(seen));
        c.stroke(card, 20.0, 1.0, theme::shade(26).fade(seen));
        self.text.draw_fit(c, &self.name, Style::ui(15.0, 650), (card.x + EDGE, card.y + HEAD / 2.0), WIDE - 80.0, theme::ink().fade(seen));
        self.draw_loads(c, card, seen);
        for (place, spot) in self.spots() {
            let is_over = self.over == Some(spot) || self.held == Some(spot);
            let (x, y) = place.centre();
            match spot {
                Spot::Close => {
                    if is_over {
                        c.fill(place, 17.0, theme::shade(26).fade(seen));
                    }
                    self.text.draw(c, "\u{E711}", Style::icon(12.0), (x, y), Align::Centre, theme::muted().fade(seen));
                }
                Spot::Picture => self.draw_button(c, place, "\u{E722}", "Take a picture", theme::shade(if is_over { 36 } else { 22 }).fade(seen), theme::ink().fade(seen)),
                Spot::Film => {
                    let (glyph, words, ground) = if self.is_filming { ("\u{E71A}", "End the film", theme::danger()) } else { ("\u{E714}", "Film this window", theme::accent()) };
                    self.draw_button(c, place, glyph, words, ground.fade(if is_over { seen } else { 0.9 * seen }), theme::WHITE.fade(seen));
                }
                Spot::Volume(i) => self.draw_volume(c, place, i, is_over, seen),
            }
        }
        let foot = "Win + Alt + R films at once, Win + Alt + Print Screen takes a picture";
        self.text.draw(c, foot, Style::ui(12.0, 450), (card.centre().0, card.bottom() - FOOT / 2.0 - 2.0), Align::Centre, theme::faint().fade(seen));
    }

    fn draw_loads(&mut self, c: &mut Canvas, card: Rect, seen: f32) {
        const GAP: f32 = 18.0;
        let wide = (WIDE - EDGE * 2.0 - GAP * 2.0) / 3.0;
        for (i, name) in ["Processor", "Graphics", "Memory"].into_iter().enumerate() {
            let (x, y) = (card.x + EDGE + i as f32 * (wide + GAP), card.y + HEAD);
            let load = self.loads[i].x.clamp(0.0, 1.0);
            self.text.draw(c, name, Style::ui(12.5, 450), (x, y + 10.0), Align::Left, theme::muted().fade(seen));
            self.text.draw(c, &format!("{:.0} %", self.loads[i].to * 100.0), Style::ui(12.5, 600), (x + wide, y + 10.0), Align::Right, theme::ink().fade(seen));
            c.fill(Rect::new(x, y + 24.0, wide, 5.0), 2.5, theme::shade(26).fade(seen));
            if load > 0.01 {
                c.fill(Rect::new(x, y + 24.0, (wide * load).max(5.0), 5.0), 2.5, theme::accent().fade(seen));
            }
        }
    }

    fn draw_button(&mut self, c: &mut Canvas, place: Rect, glyph: &str, words: &str, ground: kit::Color, ink: kit::Color) {
        const LABEL: Style = Style::ui(13.5, 600);
        c.fill(place, 20.0, ground);
        let wide = self.text.width(words, LABEL);
        let (x, y) = (place.centre().0 - wide / 2.0, place.centre().1);
        self.text.draw(c, glyph, Style::icon(15.0), (x - 6.0, y), Align::Centre, ink);
        self.text.draw(c, words, LABEL, (x + 11.0, y - 0.5), Align::Left, ink);
    }

    fn draw_volume(&mut self, c: &mut Canvas, line: Rect, i: usize, is_over: bool, seen: f32) {
        let (level, track, y) = (self.levels[i], track(line), line.centre().1);
        let name = i.checked_sub(1).map_or("Everything", |i| self.channels[i].name.as_str());
        self.text.draw_fit(c, name, Style::ui(13.0, if i == 0 { 600 } else { 450 }), (line.x, y), NAME - 14.0, theme::ink().fade(seen));
        c.fill(track, 2.5, theme::shade(26).fade(seen));
        c.fill(Rect { w: track.w * level, ..track }, 2.5, theme::accent().fade(seen));
        let knob = if is_over { 16.0 } else { 12.0 };
        c.fill(Rect::around(track.x + track.w * level, y, knob, knob), knob / 2.0, theme::accent().fade(seen));
        self.text.draw(c, &format!("{:.0}", level * 100.0), Style::ui(12.5, 600), (line.right(), y), Align::Right, theme::muted().fade(seen));
    }
}

fn track(line: Rect) -> Rect {
    Rect::new(line.x + NAME, line.centre().1 - 2.5, line.w - NAME - 42.0, 5.0)
}

impl View for Game {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(LEAVE, 1, _) => self.leave(Some(Spot::Picture)),
            Event::User(LEAVE, 2, _) => self.leave(Some(Spot::Film)),
            Event::User(LEAVE, ..) | Event::Close => self.leave(Some(Spot::Close)),
            Event::Key(key) if VIRTUAL_KEY(key) == VK_ESCAPE => self.leave(Some(Spot::Close)),
            Event::Timer(TICK) => self.look(),
            Event::Active(false) => self.leave(None),
            Event::Leave => self.over = None,
            Event::Move(x, y) => {
                self.over = self.at(x, y);
                if let Some(Spot::Volume(i)) = self.held {
                    self.set_volume(i, x);
                }
            }
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.held = self.at(x, y);
                if let Some(Spot::Volume(i)) = self.held {
                    win.capture(true);
                    self.set_volume(i, x);
                }
            }
            Event::Up(Button::Left, x, y) => {
                win.capture(false);
                let held = self.held.take();
                if held == self.at(x, y) && !matches!(held, None | Some(Spot::Volume(_))) {
                    self.leave(held);
                }
            }
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let mut moving = self.seen.step(dt, 0.2, 0.9);
        for load in &mut self.loads {
            moving |= load.step(dt, 0.4, 1.0);
        }
        self.draw(canvas);
        if self.seen.to == 0.0 && self.seen.x < 0.03 {
            win.hide();
            if self.after.is_some() {
                switch_to(self.back);
            }
            if let Some(what @ (Spot::Picture | Spot::Film)) = self.after {
                take(self.back, what == Spot::Film);
            }
            kit::window::quit();
        }
        moving
    }
}

/// `--shot-game`
pub fn shot(scene: &str, path: &str) -> std::io::Result<()> {
    kit::settings::Settings::load();
    let mut game = Game::new(HWND::default());
    (game.name, game.is_filming) = ("A game with a rather long name that goes on and on and on".into(), scene == "films");
    game.levels = vec![0.62];
    game.seen.jump(1.0);
    for (load, now) in game.loads.iter_mut().zip([0.34, 0.92, 0.51]) {
        load.jump(now);
    }
    let mut canvas = Canvas::new((WIDE + SHADE * 2.0) as i32, (game.tall() + SHADE * 2.0) as i32);
    game.draw(&mut canvas);
    canvas.save(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_has_a_place_of_its_own() {
        let mut game = Game::new(HWND::default());
        game.levels = vec![0.5; 1 + MOST];
        let (card, spots) = (game.card(), game.spots());
        assert_eq!(spots.len(), 3 + game.levels.len());
        for (i, (a, _)) in spots.iter().enumerate() {
            assert!(a.x >= card.x && a.right() <= card.right() && a.y >= card.y && a.bottom() <= card.bottom() - FOOT + 1.0, "{a:?}");
            assert!(spots[i + 1..].iter().all(|(b, _)| a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y + 0.1 || b.bottom() <= a.y + 0.1), "{a:?}");
        }
    }

    #[test]
    fn it_only_goes_once() {
        let mut game = Game::new(HWND::default());
        game.leave(Some(Spot::Film));
        game.leave(None);
        assert_eq!(game.after, Some(Spot::Film), "losing the focus while it goes changes nothing");
    }
}
