//! The window: who needs help, the invitation, the question whether somebody may look, and the end.

use crate::bar::{Bar, Order, Sign, ORDER, ORDERS};
use crate::news::{self, News, NEWS};
use crate::pass;
use crate::router::{Trouble, Way};
use crate::share::Share;
use kit::window::{key_down, Pointer};
use kit::{theme, wall, Align, Button, Canvas, Color, Event, Hit, Input, Rect, Spring, Style, Text, Win};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};
use std::thread::JoinHandle;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::DesktopSharing::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNORMAL, WM_APP, WM_HOTKEY};

pub const SIZE: (i32, i32) = (460, 620);
const HEADER: f32 = 48.0;
const EDGE: f32 = 20.0;
const FIELD: f32 = 46.0;
const SMALL: Style = Style::ui(12.5, 450);
const PLAIN: Style = Style::ui(13.5, 450);
const STRONG: Style = Style::ui(14.0, 600);
const HEAD: Style = Style::ui(19.0, 650);
const CODE: Style = Style::ui(30.0, 650);
const WARNING: &str = "Only let in somebody you know. Nobody from Microsoft, a bank or the police asks for this. If a stranger called you about your PC, close this.";
const REACH: &str = "It goes straight from one PC to the other, and through nobody's server.";
/// The router has answered.
const ROUTER: u32 = WM_APP + 5;
/// Nobody came for this long: the door closes again.
const PATIENCE: u32 = 30 * 60 * 1000;
const EXPIRED: usize = 1;
/// The name on the button for the invitation comes back.
const COPIED: usize = 2;
/// Shift + Esc ends it wherever the mouse is.
const STOP_KEY: i32 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Back,
    Get,
    Give,
    Near,
    Far,
    Copy,
    Wall,
    Yes,
    No,
    Paste,
    Field(usize),
    Connect,
    Again,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Page {
    Start,
    /// Waits for the one who helps.
    Get,
    /// Somebody is at the door.
    Ask(String),
    /// They see the screen, and the bar is there instead of this window.
    Shown,
    Give,
    Over(String),
}

/// Where the one who helps is.
enum Place {
    /// In the same network, or in one with it over a VPN.
    Near,
    /// Elsewhere, and the router is asked to let them through.
    Asking(Receiver<Result<Way, Trouble>>),
    Far(Way),
    /// Elsewhere, but there is no way.
    Barred(Trouble),
}

pub struct View {
    page: Page,
    share: Option<Share>,
    /// The invitation as Windows made it, and the code that goes with it.
    own: String,
    code: String,
    place: Place,
    /// What is still going on with the router. None of it may be cut short, or a way stays open there.
    errands: Vec<JoinHandle<()>>,
    bar: Option<Win>,
    sign: Sign,
    is_walled: bool,
    is_copied: bool,
    /// What the helper pasted.
    invitation: Option<String>,
    problem: Option<String>,
    /// The code, and the name that the other side sees.
    fields: [Input; 2],
    typing: usize,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    text: Text,
}

impl View {
    pub fn new(page: Page) -> Self {
        Self {
            page,
            share: None,
            own: String::new(),
            code: String::new(),
            place: Place::Near,
            errands: Vec::new(),
            bar: None,
            sign: Sign::default(),
            is_walled: false,
            is_copied: false,
            invitation: None,
            problem: None,
            fields: [Input::new("", 0), Input::new(&std::env::var("USERNAME").unwrap_or_default(), 0)],
            typing: 0,
            over: None,
            held: None,
            hot: Vec::new(),
            glow: HashMap::new(),
            text: Text::new(),
        }
    }

    /// The form of the helper once more, with the reason why it did not work.
    pub fn again(invitation: String, name: &str, problem: String) -> Self {
        Self { invitation: Some(invitation), problem: Some(problem), fields: [Input::new("", 0), Input::new(name, 0)], ..Self::new(Page::Give) }
    }

    fn go(&mut self, win: Win, page: Page) {
        self.end(win);
        self.problem = None;
        self.page = page;
        match self.page {
            Page::Get => self.wait(win),
            Page::Give => self.look_for_one(),
            _ => {}
        }
    }

    fn wait(&mut self, win: Win) {
        match Share::open(win.hwnd) {
            Ok((share, own, code)) => {
                (self.share, self.own, self.code) = (Some(share), own, code);
                self.is_walled = !wall::is_open();
                win.timer(EXPIRED, PATIENCE, 1000);
            }
            Err(problem) => self.page = Page::Over(format!("Windows cannot share the screen right now. {}", problem.message())),
        }
    }

    /// The invitation as it is sent, once there is a way for it.
    fn word(&self) -> Option<String> {
        match &self.place {
            Place::Near => Some(pass::wrap(&self.own)),
            Place::Far(way) => Some(pass::wrap(&pass::for_elsewhere(&self.own, way.address, way.port))),
            Place::Asking(_) | Place::Barred(_) => None,
        }
    }

    fn ask_router(&mut self, win: Win) {
        let Some((own, port)) = pass::door(&self.own, pass::own_address()) else {
            self.place = Place::Barred(Trouble::Nobody);
            return;
        };
        let (send, answer) = channel();
        self.place = Place::Asking(answer);
        let window = win.hwnd.0 as isize;
        self.errands.push(std::thread::spawn(move || {
            // If nobody waits for it anymore, the way is shut again right here.
            let _ = send.send(Way::open(own, port));
            Win { hwnd: HWND(window as *mut _) }.post(ROUTER, 0, 0);
        }));
    }

    /// Needs no way through the router anymore. Shutting it can take a moment, so nobody waits here.
    fn stay_near(&mut self) {
        if let Place::Far(way) = std::mem::replace(&mut self.place, Place::Near) {
            self.errands.push(std::thread::spawn(move || drop(way)));
        }
    }

    fn hear_router(&mut self) {
        if let Place::Asking(answer) = &self.place {
            if let Ok(answer) = answer.try_recv() {
                self.place = answer.map_or_else(Place::Barred, Place::Far);
            }
        }
    }

    /// Takes an invitation that was copied just before.
    fn look_for_one(&mut self) {
        if let Some(found) = kit::input::paste().and_then(|text| pass::unwrap(&text)) {
            self.invitation = Some(found);
            self.problem = None;
        }
    }

    /// Nobody sees or reaches this PC from here on.
    fn end(&mut self, win: Win) {
        self.share = None;
        self.is_copied = false;
        win.stop_timer(EXPIRED);
        let _ = unsafe { UnregisterHotKey(Some(win.hwnd), STOP_KEY) };
        if let Some(bar) = self.bar.take() {
            bar.close();
        }
        self.sign = Sign::default();
        self.stay_near();
    }

    /// The same, and says so.
    fn over(&mut self, win: Win, words: String) {
        self.end(win);
        self.page = Page::Over(words);
        win.show(SW_SHOWNORMAL);
        win.focus();
    }

    fn gone(&self) -> String {
        format!("{} is gone. Nobody sees your screen anymore.", self.sign.name)
    }

    fn hear(&mut self, win: Win) {
        match news::next() {
            Some(News::Came(guest)) => {
                let Some(name) = self.share.as_mut().and_then(|share| share.meet(guest)) else { return };
                win.stop_timer(EXPIRED);
                self.sign = Sign { name: name.clone(), ..Sign::default() };
                self.page = Page::Ask(name);
                win.show(SW_SHOWNORMAL);
                win.focus();
            }
            Some(News::Left(who)) if self.share.as_ref().is_some_and(|share| share.is_guest(who)) => self.over(win, self.gone()),
            Some(News::Asks(level)) if self.page == Page::Shown && !self.sign.is_hidden => {
                if level == CTRL_LEVEL_INTERACTIVE || level == CTRL_LEVEL_REQCTRL_INTERACTIVE {
                    self.sign.asks = !self.sign.uses;
                } else {
                    // Giving it back needs no question.
                    (self.sign.asks, self.sign.uses) = (false, false);
                    self.share.iter().for_each(|share| _ = share.allow(CTRL_LEVEL_VIEW));
                }
                self.change_bar();
            }
            _ => {}
        }
    }

    fn change_bar(&self) {
        self.bar.iter().for_each(|bar| Bar::change(*bar, &self.sign));
    }

    /// They may look from now on.
    fn show_screen(&mut self, win: Win) {
        self.bar = Bar::show(win, self.sign.clone());
        // Without the bar nobody would know that somebody looks.
        if self.bar.is_none() || !self.share.as_ref().is_some_and(|share| share.allow(CTRL_LEVEL_VIEW)) {
            return self.over(win, "That did not work. Nobody sees your screen.".into());
        }
        let _ = unsafe { RegisterHotKey(Some(win.hwnd), STOP_KEY, MOD_SHIFT | MOD_NOREPEAT, VK_ESCAPE.0 as u32) };
        self.page = Page::Shown;
        win.hide();
    }

    fn follow(&mut self, win: Win, order: Order) {
        let Some(share) = self.share.as_ref().filter(|_| self.page == Page::Shown) else { return };
        match order {
            Order::Allow => (self.sign.asks, self.sign.uses) = (false, share.allow(CTRL_LEVEL_INTERACTIVE)),
            Order::Refuse => self.sign.asks = false,
            Order::TakeBack => self.sign.uses = !share.allow(CTRL_LEVEL_VIEW),
            // Nothing at all, and the mouse and the keyboard come back too.
            Order::Hide => if share.allow(CTRL_LEVEL_NONE) {
                (self.sign.is_hidden, self.sign.uses) = (true, false);
            },
            Order::ShowAgain => self.sign.is_hidden = !share.allow(CTRL_LEVEL_VIEW),
            Order::Stop => return self.over(win, "Stopped. Nobody sees your screen anymore.".into()),
        }
        self.change_bar();
    }

    fn may_connect(&self) -> bool {
        self.invitation.is_some() && pass::typed(self.fields[0].text()).len() == pass::LETTERS_OF_A_CODE && !self.fields[1].text().trim().is_empty()
    }

    fn connect(&mut self, win: Win) {
        let Some(invitation) = self.invitation.clone().filter(|_| self.may_connect()) else { return };
        let (code, name) = (pass::typed(self.fields[0].text()), self.fields[1].text().trim().to_string());
        // Both windows are of this program, and this one may only go once it is out of its own event.
        kit::window::later(move || crate::watch::open(invitation, code, name));
        win.close();
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => win.ask_to_close(),
            Hot::Back | Hot::Again => self.go(win, Page::Start),
            Hot::Get => self.go(win, Page::Get),
            Hot::Give => self.go(win, Page::Give),
            Hot::Near => {
                self.stay_near();
                self.is_copied = false;
            }
            Hot::Far if matches!(self.place, Place::Near | Place::Barred(_)) => {
                self.is_copied = false;
                self.ask_router(win);
            }
            Hot::Far => {}
            Hot::Copy => if let Some(word) = self.word() {
                kit::input::copy(&word);
                self.is_copied = true;
                win.timer(COPIED, 2500, 100);
            },
            Hot::Wall => self.is_walled = !(kit::window::modal(wall::open) && wall::is_open()),
            Hot::Yes => self.show_screen(win),
            Hot::No => self.over(win, format!("{} was sent away and saw nothing. For another try there is a new invitation.", self.sign.name)),
            Hot::Paste => {
                self.look_for_one();
                if self.invitation.is_none() {
                    self.problem = Some("What was copied last is no invitation. It starts with \u{201C}khelp:\u{201D}.".into());
                }
            }
            Hot::Connect => self.connect(win),
            Hot::Field(_) => {}
        }
    }

    fn key(&mut self, win: Win, key: u16) {
        match VIRTUAL_KEY(key) {
            VK_W if key_down(VK_CONTROL) => win.ask_to_close(),
            VK_ESCAPE if self.page == Page::Start => win.ask_to_close(),
            // A question needs an answer, not a way around it.
            VK_ESCAPE if !matches!(self.page, Page::Ask(_)) => self.go(win, Page::Start),
            _ if self.page != Page::Give => {}
            VK_RETURN => self.connect(win),
            VK_TAB => {
                self.typing = 1 - self.typing;
                let length = self.fields[self.typing].text().len();
                self.fields[self.typing].go(0, false);
                self.fields[self.typing].go(length, true);
            }
            VK_V if key_down(VK_CONTROL) && kit::input::paste().is_some_and(|text| pass::unwrap(&text).is_some()) => self.look_for_one(),
            _ => _ = self.fields[self.typing].key(key),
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
            Event::Key(key) => self.key(win, key),
            Event::Char(c) if !c.is_control() && self.page == Page::Give => self.fields[self.typing].char(c),
            // Windows asks about its firewall too, and the answer may have changed.
            Event::Active(true) if self.page == Page::Get => self.is_walled = !wall::is_open(),
            Event::Active(true) if self.page == Page::Give && self.invitation.is_none() => self.look_for_one(),
            Event::Timer(EXPIRED) if self.page == Page::Get => self.over(win, "Nobody came within half an hour, so the invitation is not good anymore.".into()),
            Event::Timer(COPIED) => {
                win.stop_timer(COPIED);
                self.is_copied = false;
            }
            Event::User(NEWS, ..) => self.hear(win),
            Event::User(ROUTER, ..) => self.hear_router(),
            Event::User(ORDER, order, _) => if let Some(order) = ORDERS.get(order) {
                self.follow(win, *order);
            },
            Event::User(WM_HOTKEY, ..) => self.follow(win, Order::Stop),
            Event::User(crate::START, ..) => match self.page {
                Page::Get => self.wait(win),
                Page::Give if self.invitation.is_none() => self.look_for_one(),
                _ => {}
            },
            Event::Close => {
                self.end(win);
                self.errands.retain(|errand| !errand.is_finished());
                if !self.errands.is_empty() {
                    win.hide();
                }
                self.errands.drain(..).for_each(|errand| _ = errand.join());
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
        if self.at(x, y).is_none() && y < HEADER { Hit::Drag } else { Hit::Client }
    }

    fn pointer(&self) -> Pointer {
        if matches!(self.over, Some(Hot::Field(_))) { Pointer::Text } else { Pointer::Arrow }
    }
}

/// How it looks.
impl View {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let w = c.w as f32;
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
        let mut x = EDGE;
        if !matches!(self.page, Page::Start | Page::Ask(_)) {
            let back = Rect::around(EDGE + 10.0, HEADER / 2.0, 32.0, 32.0);
            self.hover(c, back, 9.0, Hot::Back);
            self.text.draw(c, "\u{E72B}", Style::icon(13.0), back.centre(), Align::Centre, theme::ink());
            x += 34.0;
        }
        self.text.draw(c, "Quick Help", Style::ui(15.0, 600), (x, HEADER / 2.0), Align::Left, theme::ink());
        let close = Rect::around(w - 26.0, HEADER / 2.0, 32.0, 32.0);
        self.hover(c, close, 9.0, Hot::Close);
        self.text.draw(c, "\u{E8BB}", Style::icon(10.5), close.centre(), Align::Centre, theme::ink());
        let area = Rect::new(EDGE, HEADER, w - 2.0 * EDGE, c.h as f32 - HEADER - EDGE);
        match self.page.clone() {
            Page::Start => self.draw_start(c, area),
            Page::Get => self.draw_get(c, area),
            Page::Ask(name) => self.draw_ask(c, area, &name),
            Page::Give => self.draw_give(c, area),
            Page::Over(words) => self.draw_over(c, area, &words),
            Page::Shown => {}
        }
        moving
    }

    fn draw_start(&mut self, c: &mut Canvas, area: Rect) {
        let mut y = area.y + 6.0;
        for (glyph, name, note, hot) in [
            ("\u{E7F4}", "Get help", "Somebody you know sees your screen and, if you allow it, uses your mouse and keyboard.", Hot::Get),
            ("\u{E8AF}", "Help somebody", "See the screen of another PC. You need the invitation and the code from there.", Hot::Give),
        ] {
            let card = Rect::new(area.x, y, area.w, 112.0);
            c.fill(card, 16.0, theme::card());
            self.hover(c, card, 16.0, hot);
            let round = Rect::around(card.x + 42.0, card.centre().1, 48.0, 48.0);
            c.fill(round, 24.0, theme::tint(0.18));
            self.text.draw(c, glyph, Style::icon(21.0), round.centre(), Align::Centre, theme::accent());
            let left = card.x + 82.0;
            self.text.draw(c, name, Style::ui(16.0, 620), (left, card.y + 29.0), Align::Left, theme::ink());
            self.words(c, (left, card.y + 45.0), card.right() - left - 18.0, note, PLAIN, theme::muted());
            y += card.h + 10.0;
        }
        self.words(c, (area.x + 2.0, y + 8.0), area.w - 4.0, REACH, SMALL, theme::muted());
    }

    fn draw_get(&mut self, c: &mut Canvas, area: Rect) {
        let mut y = area.y + 2.0;
        let is_near = matches!(self.place, Place::Near);
        let half = (area.w - 8.0) / 2.0;
        for (i, (label, hot, is_it)) in [("They are in my network", Hot::Near, is_near), ("They are somewhere else", Hot::Far, !is_near)].into_iter().enumerate() {
            let pill = Rect::new(area.x + i as f32 * (half + 8.0), y, half, 36.0);
            c.fill(pill, 18.0, if is_it { theme::tint(0.24) } else { theme::card() });
            self.hover(c, pill, 18.0, hot);
            self.text.draw(c, label, Style::ui(13.0, 550), pill.centre(), Align::Centre, if is_it { theme::ink() } else { theme::muted() });
        }
        y += 42.0;
        let (words, ink) = match &self.place {
            Place::Near => ("Also right over a VPN. It goes straight from PC to PC.", theme::muted()),
            Place::Asking(_) => ("Asking your router to let them through\u{2026}", theme::muted()),
            Place::Far(_) => ("Your router lets them through to Quick Help, and shuts that way again when this is over.", theme::muted()),
            Place::Barred(trouble) => (trouble.words(), theme::danger()),
        };
        y = self.words(c, (area.x + 2.0, y), area.w - 4.0, words, SMALL, ink) + 10.0;
        let card = Rect::new(area.x, y, area.w, 104.0);
        c.fill(card, 16.0, theme::card());
        self.text.draw(c, "1.  Send the invitation to the one who helps you", STRONG, (card.x + 16.0, card.y + 24.0), Align::Left, theme::ink());
        let label = if self.is_copied { "Copied. Paste it into a message to them." } else { "Copy the invitation" };
        let place = Rect::new(card.x + 14.0, card.y + 46.0, card.w - 28.0, 44.0);
        if matches!(self.place, Place::Near | Place::Far(_)) {
            self.button(c, place, label, Hot::Copy, true);
        } else {
            c.fill(place, 14.0, theme::shade(30));
            self.text.draw(c, label, STRONG, place.centre(), Align::Centre, theme::muted());
        }
        y += card.h + 10.0;
        let card = Rect::new(area.x, y, area.w, 118.0);
        c.fill(card, 16.0, theme::card());
        self.text.draw(c, "2.  Tell them this code, best on the phone", STRONG, (card.x + 16.0, card.y + 24.0), Align::Left, theme::ink());
        self.text.draw(c, &pass::shown(&self.code), CODE, (card.centre().0, card.y + 65.0), Align::Centre, theme::accent());
        self.text.draw(c, "Never in the same message as the invitation", SMALL, (card.centre().0, card.y + 98.0), Align::Centre, theme::muted());
        y += card.h + 10.0;
        if self.is_walled {
            let card = Rect::new(area.x, y, area.w, 92.0);
            c.fill(card, 16.0, theme::card());
            self.words(c, (card.x + 16.0, card.y + 10.0), card.w - 32.0, "Windows' firewall still keeps others away from Quick Help.", SMALL, theme::ink());
            self.button(c, Rect::new(card.x + 14.0, card.y + 42.0, card.w - 28.0, 38.0), "Let them reach it", Hot::Wall, false);
            y += card.h + 10.0;
        }
        c.fill(Rect::around(area.x + 9.0, y + 16.0, 8.0, 8.0), 4.0, theme::accent());
        self.text.draw(c, "Waiting for them. You are asked before anybody sees anything.", SMALL, (area.x + 22.0, y + 16.0), Align::Left, theme::ink());
        self.words(c, (area.x + 2.0, y + 34.0), area.w - 4.0, WARNING, SMALL, theme::muted());
    }

    fn draw_ask(&mut self, c: &mut Canvas, area: Rect, name: &str) {
        let middle = area.centre().0;
        let round = Rect::around(middle, area.y + 64.0, 76.0, 76.0);
        c.fill(round, 38.0, theme::tint(0.18));
        self.text.draw(c, "\u{E77B}", Style::icon(32.0), round.centre(), Align::Centre, theme::accent());
        let y = self.centred(c, (middle, area.y + 122.0), area.w - 20.0, &format!("{name} wants to see your screen"), HEAD, theme::ink());
        let y = self.centred(c, (middle, y + 8.0), area.w - 40.0, "This is the name that they gave themselves. They have your invitation and the code. For now they only look: your mouse and keyboard stay yours until you allow more.", PLAIN, theme::muted());
        self.centred(c, (middle, y + 10.0), area.w - 40.0, "A bar at the top shows that they look. Its button \u{201C}Stop\u{201D} ends it at once, and so does Shift + Esc.", PLAIN, theme::muted());
        self.centred(c, (middle, area.bottom() - 174.0), area.w - 24.0, WARNING, SMALL, theme::muted());
        let y = area.bottom() - 100.0;
        self.button(c, Rect::new(area.x, y, area.w, 46.0), "Let them see it", Hot::Yes, true);
        self.button(c, Rect::new(area.x, y + 54.0, area.w, 46.0), "No, send them away", Hot::No, false);
    }

    fn draw_give(&mut self, c: &mut Canvas, area: Rect) {
        let mut y = area.y;
        if let Some(problem) = self.problem.clone() {
            y = self.words(c, (area.x + 2.0, y), area.w - 4.0, &problem, SMALL, theme::danger()) + 8.0;
        }
        self.text.draw(c, "The invitation", STRONG, (area.x + 2.0, y + 12.0), Align::Left, theme::ink());
        y += 30.0;
        let card = Rect::new(area.x, y, area.w, 62.0);
        c.fill(card, 14.0, theme::card());
        let leads = self.invitation.as_ref().map(|invitation| pass::places(invitation).first().map_or("It leads to a PC".into(), |place| format!("It leads to the PC at {place}")));
        let (glyph, ink) = if leads.is_some() { ("\u{E73E}", theme::accent()) } else { ("\u{E715}", theme::muted()) };
        self.text.draw(c, glyph, Style::icon(17.0), (card.x + 26.0, card.centre().1), Align::Centre, ink);
        let words = leads.unwrap_or("Copy it from the message you got".into());
        let label = if self.invitation.is_some() { "Another one" } else { "Paste" };
        let wide = self.text.width(label, STRONG) + 34.0;
        self.text.draw_fit(c, &words, PLAIN, (card.x + 48.0, card.centre().1), card.w - 48.0 - wide - 24.0, theme::ink());
        self.button(c, Rect::new(card.right() - wide - 12.0, card.y + 12.0, wide, 38.0), label, Hot::Paste, false);
        y += card.h + 16.0;
        for (i, name) in ["The code they tell you", "Your name, as they see it"].into_iter().enumerate() {
            self.text.draw(c, name, STRONG, (area.x + 2.0, y + 8.0), Align::Left, theme::ink());
            let field = Rect::new(area.x, y + 24.0, area.w, FIELD);
            c.fill(field, 12.0, theme::card());
            self.hot.push((field, Hot::Field(i)));
            let inner = Rect { x: field.x + 14.0, w: field.w - 28.0, ..field };
            if self.fields[i].is_empty() {
                self.text.draw(c, ["ABCD 2345", "Name"][i], STRONG, (inner.x + 2.0, field.centre().1), Align::Left, theme::faint());
            }
            if self.typing == i {
                self.fields[i].draw(c, &mut self.text, STRONG, inner, theme::ink());
            } else {
                self.text.draw_fit(c, self.fields[i].text(), STRONG, (inner.x, field.centre().1), inner.w, theme::ink());
            }
            y += FIELD + 36.0;
        }
        self.words(c, (area.x + 2.0, y), area.w - 4.0, REACH, SMALL, theme::muted());
        let button = Rect::new(area.x, area.bottom() - 46.0, area.w, 46.0);
        if self.may_connect() {
            self.button(c, button, "Go to their screen", Hot::Connect, true);
        } else {
            c.fill(button, 14.0, theme::shade(30));
            self.text.draw(c, "Go to their screen", STRONG, button.centre(), Align::Centre, theme::muted());
        }
    }

    fn draw_over(&mut self, c: &mut Canvas, area: Rect, words: &str) {
        let middle = area.centre().0;
        let round = Rect::around(middle, area.y + 110.0, 76.0, 76.0);
        c.fill(round, 38.0, theme::shade(20));
        self.text.draw(c, "\u{E73E}", Style::icon(28.0), round.centre(), Align::Centre, theme::muted());
        self.centred(c, (middle, area.y + 172.0), area.w - 40.0, words, Style::ui(15.0, 500), theme::ink());
        self.button(c, Rect::new(area.x, area.bottom() - 46.0, area.w, 46.0), "Back to the start", Hot::Again, false);
    }

    fn button(&mut self, c: &mut Canvas, area: Rect, label: &str, hot: Hot, is_main: bool) {
        c.fill(area, 14.0, if is_main { theme::accent() } else { theme::shade(24) });
        self.hover(c, area, 14.0, hot);
        self.text.draw(c, label, STRONG, area.centre(), Align::Centre, if is_main { theme::WHITE } else { theme::ink() });
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held == Some(hot) && self.over == Some(hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow.get(&hot).map_or(0.0, |glow| glow.x)));
        self.hot.push((area, hot));
    }

    /// Writes several lines. Returns where they end.
    fn words(&mut self, c: &mut Canvas, (x, mut y): (f32, f32), wide: f32, words: &str, style: Style, ink: Color) -> f32 {
        for line in self.text.in_lines(words, style, wide, 6) {
            self.text.draw(c, &line, style, (x, y + 9.0), Align::Left, ink);
            y += 19.0;
        }
        y
    }

    fn centred(&mut self, c: &mut Canvas, (x, mut y): (f32, f32), wide: f32, words: &str, style: Style, ink: Color) -> f32 {
        let step = if style == HEAD { 26.0 } else { 20.0 };
        for line in self.text.in_lines(words, style, wide, 6) {
            self.text.draw(c, &line, style, (x, y + step / 2.0), Align::Centre, ink);
            y += step;
        }
        y
    }
}

/// How it looks, for checks.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let mut view = match kind {
        "get" | "walled" => View { code: "K7PM42XD".into(), is_walled: kind == "walled", ..View::new(Page::Get) },
        "barred" => View { code: "K7PM42XD".into(), is_walled: true, place: Place::Barred(Trouble::Shared), ..View::new(Page::Get) },
        "ask" => View::new(Page::Ask("Kim".into())),
        "give" => View { fields: [Input::new("", 0), Input::new("Kim", 0)], ..View::new(Page::Give) },
        "ready" => View::again(r#"<E><C><T><L P="1" N="192.0.2.17"/></T></C></E>"#.into(), "Kim", "The other PC does not answer. Maybe the invitation is too old, or a firewall is in between.".into()),
        "over" => View::new(Page::Over("Kim is gone. Nobody sees your screen anymore.".into())),
        _ => View::new(Page::Start),
    };
    if kind == "ready" {
        view.fields[0] = Input::new("ABCD 2345", 0);
    }
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    view.draw(&mut canvas, 1.0);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_needs_everything() {
        let mut view = View::again("<E></E>".into(), "Kim", String::new());
        assert!(!view.may_connect());
        view.fields[0] = Input::new("abcd-2345", 0);
        assert!(view.may_connect());
        view.fields[1] = Input::new("  ", 0);
        assert!(!view.may_connect());
        view.fields[1] = Input::new("Kim", 0);
        view.invitation = None;
        assert!(!view.may_connect());
    }

    #[test]
    fn every_look_can_be_drawn() {
        for kind in ["start", "get", "walled", "barred", "ask", "give", "ready", "over"] {
            picture(kind, SIZE.0, SIZE.1, 1.0);
        }
    }
}
