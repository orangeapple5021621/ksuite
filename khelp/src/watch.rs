//! The window of the one who helps, with the other PC's screen in it.

use crate::news::{self, listen, News, NEWS};
use crate::view::{Page, View as Form};
use kit::{theme, Align, Button, Canvas, Event, Hit, Rect, Spring, Style, Text, View, Win};
use std::collections::HashMap;
use windows::core::{w, Interface, Result, BSTR, PCWSTR};
use windows::Win32::Foundation::{HWND, VARIANT_TRUE};
use windows::Win32::System::DesktopSharing::*;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

/// `RDPViewer`.
const VIEWER: PCWSTR = w!("{32BE5ED2-5C86-480F-A914-0FF8885A1B3F}");
const HEADER: f32 = 48.0;
const LABEL: Style = Style::ui(13.0, 600);
const WORDS: Style = Style::ui(13.5, 450);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Maximise,
    Minimise,
    Ask,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Reaching,
    /// The code is right, and they are asked now.
    Waits,
    Sees,
    Asks,
    Uses,
    /// They do not want to show it for a while.
    Hidden,
}

impl State {
    fn words(self) -> &'static str {
        match self {
            State::Reaching => "Looking for the other PC\u{2026}",
            State::Waits => "They are asked whether you may see their screen\u{2026}",
            State::Sees => "You only look",
            State::Asks => "They are asked for their mouse and keyboard\u{2026}",
            State::Uses => "You use their mouse and keyboard",
            State::Hidden => "They hide their screen for now",
        }
    }

    fn ask(self) -> Option<&'static str> {
        match self {
            State::Sees => Some("Ask for mouse and keyboard"),
            State::Asks => Some("Never mind"),
            State::Uses => Some("Give it back"),
            _ => None,
        }
    }
}

struct Watch {
    invitation: String,
    code: String,
    name: String,
    viewer: Option<(HWND, IRDPSRAPIViewer)>,
    /// How large the screen over there is.
    size: (i32, i32),
    state: State,
    maximised: bool,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    text: Text,
}

/// Goes to the other PC, and comes back with the form when it is over.
pub fn open(invitation: String, code: String, name: String) {
    let watch = Watch { invitation, code, name, viewer: None, size: (0, 0), state: State::Reaching, maximised: false, over: None, held: None, hot: Vec::new(), glow: HashMap::new(), text: Text::new() };
    let Ok(win) = Win::framed("Quick Help", 1180, 760, Box::new(watch)) else { return };
    win.show(SW_SHOWNORMAL);
    win.focus();
    win.tell(Event::User(crate::START, 0, 0));
}

impl Watch {
    fn begin(&mut self, win: Win) -> Result<()> {
        let (host, control) = kit::guest::seat(win.hwnd, VIEWER)?;
        let viewer: IRDPSRAPIViewer = control.cast()?;
        listen(&control, win.hwnd)?;
        unsafe {
            viewer.SetSmartSizing(VARIANT_TRUE)?;
            viewer.Connect(&BSTR::from(&self.invitation), &BSTR::from(&self.name), &BSTR::from(&self.code))?;
        }
        self.code.clear();
        self.viewer = Some((host, viewer));
        self.fit(win);
        Ok(())
    }

    /// The picture takes the room under the header, as far as its shape allows.
    fn fit(&self, win: Win) {
        let Some((host, _)) = &self.viewer else { return };
        let ((w, h), top) = (win.real_size(), (HEADER * win.scale()).round() as i32);
        let (x, y, w, h) = inside((w, (h - top).max(0)), self.size);
        let _ = unsafe { SetWindowPos(*host, None, x, top + y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }

    fn turn(&mut self, state: State) {
        self.state = state;
        if let Some((host, _)) = &self.viewer {
            let is_seen = matches!(state, State::Sees | State::Asks | State::Uses);
            let _ = unsafe { ShowWindow(*host, if is_seen { SW_SHOWNA } else { SW_HIDE }) };
        }
    }

    fn hear(&mut self, win: Win) {
        match news::next() {
            Some(News::Known) if self.state == State::Reaching => self.turn(State::Waits),
            Some(News::May(level)) => match level {
                CTRL_LEVEL_INTERACTIVE => {
                    self.turn(State::Uses);
                    self.give_keys();
                }
                CTRL_LEVEL_VIEW => self.turn(State::Sees),
                CTRL_LEVEL_NONE if self.state.ask().is_some() => self.turn(State::Hidden),
                _ => {}
            },
            Some(News::Size(w, h)) => {
                self.size = (w, h);
                self.fit(win);
            }
            Some(News::NotReached) => self.leave(win, "The other PC does not answer. Maybe the invitation is not good anymore, both are not in the same network, or a firewall is in between."),
            Some(News::Over) => match self.state {
                State::Reaching => self.leave(win, "The code is wrong, or the invitation is not good anymore."),
                State::Waits => self.part(win, "They said no. For another try you need a new invitation."),
                _ => self.part(win, "It is over. They ended it, or the connection was lost."),
            },
            _ => {}
        }
    }

    /// What is typed goes to the picture.
    fn give_keys(&self) {
        if let Some((host, _)) = &self.viewer {
            let _ = unsafe { SetFocus(GetWindow(*host, GW_CHILD).ok().or(Some(*host))) };
        }
    }

    fn ask(&mut self) {
        let Some((_, viewer)) = &self.viewer else { return };
        let (level, next) = match self.state {
            State::Sees => (CTRL_LEVEL_INTERACTIVE, State::Asks),
            State::Asks | State::Uses => (CTRL_LEVEL_VIEW, State::Sees),
            _ => return,
        };
        if unsafe { viewer.RequestControl(level) }.is_ok() {
            self.state = next;
        }
    }

    /// Lets go of the other PC.
    fn end(&mut self) {
        if let Some((host, viewer)) = self.viewer.take() {
            unsafe {
                let _ = viewer.Disconnect();
                drop(viewer);
                let _ = DestroyWindow(host);
            }
        }
    }

    /// It did not even begin: back to the form, with the reason.
    fn leave(&mut self, win: Win, problem: &str) {
        let form = Form::again(std::mem::take(&mut self.invitation), &self.name, problem.into());
        self.follow_with(win, form);
    }

    /// It was good, and is over.
    fn part(&mut self, win: Win, words: &str) {
        self.follow_with(win, Form::new(Page::Over(words.into())));
    }

    fn follow_with(&mut self, win: Win, form: Form) {
        self.end();
        kit::window::later(move || crate::open(form));
        win.close();
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => win.ask_to_close(),
            Hot::Maximise => win.command(if self.maximised { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Ask => self.ask(),
        }
    }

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
        let y = HEADER / 2.0;
        for (i, (hot, glyph)) in [(Hot::Close, "\u{E8BB}"), (Hot::Maximise, if self.maximised { "\u{E923}" } else { "\u{E922}" }), (Hot::Minimise, "\u{E921}")].into_iter().enumerate() {
            let area = Rect::around(w - 26.0 - i as f32 * 34.0, y, 32.0, 32.0);
            self.hover(c, area, 9.0, hot);
            self.text.draw(c, glyph, Style::icon(10.5), area.centre(), Align::Centre, theme::ink());
        }
        self.text.draw(c, "Quick Help", Style::ui(15.0, 600), (20.0, y), Align::Left, theme::ink());
        let is_seen = self.state.ask().is_some();
        if let Some(label) = self.state.ask() {
            let wide = self.text.width(label, LABEL) + 28.0;
            let area = Rect::new(w - 26.0 - 3.0 * 34.0 - wide, y - 16.0, wide, 32.0);
            let is_main = self.state == State::Sees;
            c.fill(area, 16.0, if is_main { theme::accent() } else { theme::shade(24) });
            self.hover(c, area, 16.0, Hot::Ask);
            self.text.draw(c, label, LABEL, area.centre(), Align::Centre, if is_main { theme::WHITE } else { theme::ink() });
            self.text.draw_fit(c, self.state.words(), WORDS, (116.0, y), area.x - 130.0, theme::muted());
        }
        if !is_seen {
            self.text.draw(c, self.state.words(), Style::ui(17.0, 550), (w / 2.0, (h + HEADER) / 2.0 - 12.0), Align::Centre, theme::ink());
        }
        moving
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held == Some(hot) && self.over == Some(hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow.get(&hot).map_or(0.0, |glow| glow.x)));
        self.hot.push((area, hot));
    }
}

impl View for Watch {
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
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => self.held = self.at(x, y),
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                }
            }
            Event::Active(true) if self.state == State::Uses => self.give_keys(),
            Event::Resized => {
                self.maximised = win.maximised();
                self.fit(win);
            }
            Event::User(crate::START, ..) => if let Err(problem) = self.begin(win) {
                self.leave(win, &format!("Windows cannot show other screens right now. {}", problem.message()));
                return;
            },
            Event::User(NEWS, ..) => self.hear(win),
            Event::Close => {
                self.end();
                return kit::window::quit();
            }
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < HEADER => Hit::Drag,
            _ => Hit::Client,
        }
    }
}

/// Where something of this `size` goes in a room: as large as it fits, in the middle.
fn inside(room: (i32, i32), size: (i32, i32)) -> (i32, i32, i32, i32) {
    if size.0 <= 0 || size.1 <= 0 {
        return (0, 0, room.0, room.1);
    }
    let zoom = (room.0 as f32 / size.0 as f32).min(room.1 as f32 / size.1 as f32);
    let (w, h) = ((size.0 as f32 * zoom).round() as i32, (size.1 as f32 * zoom).round() as i32);
    ((room.0 - w) / 2, (room.1 - h) / 2, w, h)
}

/// How it looks, for checks.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let state = [("reaching", State::Reaching), ("waits", State::Waits), ("asked", State::Asks), ("used", State::Uses), ("hidden", State::Hidden)].into_iter().find(|(name, _)| *name == kind).map_or(State::Sees, |(_, state)| state);
    let mut watch = Watch { invitation: String::new(), code: String::new(), name: String::new(), viewer: None, size: (0, 0), state, maximised: false, over: None, held: None, hot: Vec::new(), glow: HashMap::new(), text: Text::new() };
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    watch.draw(&mut canvas, 1.0);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_shape() {
        assert_eq!(inside((1000, 500), (1920, 1080)), (55, 0, 889, 500));
        assert_eq!(inside((400, 900), (800, 600)), (0, 300, 400, 300));
        assert_eq!(inside((400, 900), (0, 0)), (0, 0, 400, 900));
    }

    #[test]
    fn every_look_can_be_drawn() {
        for kind in ["reaching", "waits", "seen", "asked", "used", "hidden"] {
            picture(kind, 900, 400, 1.0);
        }
    }
}
