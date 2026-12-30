//! Discord's own app in the window, for accounts that Discord doesn't let in anywhere else. Kcord adds the window's
//! upper edge, its colours, notifications, and rest while nobody looks.

use crate::brush::{Brush, Hot};
use crate::cover::waves;
use crate::dress;
use crate::native;
use crate::page::{self, Page, Said, What};
use crate::post::Post;
use crate::side::TOP;
use kit::popup::{self, Item, Mark};
use kit::{rgb, theme, Color, Rect, Style, Win};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT;

/// A click on a notification leads to its message for this long.
const FRESH: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Copy, PartialEq)]
enum State {
    Coming,
    There,
    Lost,
}

/// What the menu leaves to the window.
pub enum Wish {
    /// To Kcord's own view, which needs a sign-in of its own.
    Native,
    Forget,
    Quit,
    /// The new version, right away.
    Renew,
}

/// What the page's words leave to the window.
pub enum Then {
    Nothing,
    Saved(PathBuf),
    Close,
    /// The page may rest now, or may not any more.
    Rests,
    /// Another page is on its way.
    Coming,
}

pub struct App {
    page: Option<Page>,
    state: State,
    back: Color,
    is_inside: bool,
    is_calling: bool,
    is_away: bool,
    /// Nobody has touched the page for a while.
    is_quiet: bool,
    is_light: bool,
    /// The colours that the page was told last.
    worn: String,
    latest: Option<(u32, Instant)>,
    /// How the window was before something took the whole screen.
    before: Option<WINDOWPLACEMENT>,
}

impl App {
    pub fn open(win: Win, post: Post) -> Self {
        let is_away = !win.visible();
        let mut app = Self { page: None, state: State::Coming, back: native::app_colour().map_or_else(theme::page, rgb), is_inside: false, is_calling: false, is_away, is_quiet: false, is_light: false, worn: String::new(), latest: None, before: None };
        app.load(win, post);
        app
    }

    pub fn load(&mut self, win: Win, post: Post) {
        // The engine itself may be what stopped, so it starts afresh too.
        self.page = None;
        (self.state, self.is_quiet) = (State::Coming, false);
        let page = Page::open(win, self.area(win), post, What::Whole);
        page.away(self.is_away);
        self.page = Some(page);
        self.worn.clear();
        self.wear();
    }

    /// Tells the page its colours if they are others than before: another look, or light, dark or a highlight of the suite.
    pub fn wear(&mut self) {
        let style = dress::style(native::app_look());
        if style != self.worn {
            self.order(&format!("wear {style}"));
            self.worn = style;
        }
    }

    /// A key that was pressed while another program was in front.
    pub fn key(&mut self, id: usize) {
        match id {
            native::MUTE => self.order("press M"),
            native::DEAFEN => self.order("press D"),
            _ => {}
        }
    }

    /// The part of the window that is the page's, in real pixels.
    fn area(&self, win: Win) -> RECT {
        let ((w, h), top) = (win.real_size(), if self.before.is_some() { 0 } else { (TOP * win.scale()).round() as i32 });
        RECT { left: 0, top, right: w, bottom: h }
    }

    pub fn lay(&self, win: Win) {
        self.page.iter().for_each(|page| page.lay(self.area(win)));
    }

    pub fn look(&self, post: &Post) {
        self.page.iter().for_each(|page| page.look(post));
    }

    pub fn shown(&mut self) {
        self.state = State::There;
        self.focus();
    }

    pub fn lost(&mut self) {
        (self.page, self.state, self.is_calling, self.is_quiet) = (None, State::Lost, false, false);
    }

    pub fn focus(&mut self) {
        if self.state == State::There && !self.is_away {
            self.order("focus");
        }
    }

    fn order(&self, words: &str) {
        self.page.iter().for_each(|page| page.order(words));
    }

    pub fn is_calling(&self) -> bool {
        self.is_calling
    }

    /// Takes the keys for muting and deafening from every program, but only as long as they are of use.
    pub fn hear_keys(&self, win: Win) {
        native::hear_keys(win, self.is_calling && native::hears_keys());
    }

    pub fn is_coming(&self) -> bool {
        self.state == State::Coming
    }

    /// Whether there is a reason to stay without a window: messages that can still come.
    pub fn may_stay(&self) -> bool {
        self.state == State::There && self.is_inside
    }

    /// Whether nobody would notice the page giving back what it doesn't need: no one sees it, or no one has touched
    /// it for a while.
    pub fn rests(&self) -> bool {
        self.is_away || self.is_quiet
    }

    /// Nobody sees the window, or somebody does again. Says whether the page may rest now, or may not any more.
    pub fn away(&mut self, is_away: bool) -> bool {
        let rested = self.rests();
        self.page.iter().for_each(|page| page.away(is_away));
        self.is_away = is_away;
        self.rests() != rested
    }

    /// Lets the page throw away what it only keeps to be quicker. Nobody hears that in a call.
    pub fn tidy(&self) {
        if self.rests() {
            self.order("tidy");
        }
    }

    /// Gives back what the page doesn't need right now. A call goes on behind the scenes and needs what it has.
    pub fn rest(&self) {
        if self.rests() && !self.is_calling {
            self.order("rest");
        }
    }

    /// Leads to what the latest notification was about.
    pub fn follow_latest(&mut self) {
        if let Some((id, _)) = self.latest.take().filter(|(_, at)| at.elapsed() < FRESH) {
            self.order(&format!("click {id}"));
        }
    }

    pub fn forget_latest(&mut self) {
        self.latest = None;
    }

    pub fn told(&mut self, win: Win, said: Said) -> Then {
        match said {
            Said::Inside(is_inside) => self.is_inside = is_inside,
            Said::Call(is_calling) => self.is_calling = is_calling,
            Said::Light(is_light) => self.is_light = is_light,
            Said::Colour(colour) => {
                self.back = rgb(colour);
                native::set_app_colour(colour);
            }
            Said::Notice { id, title, text } => {
                native::notify(&title, &text);
                self.latest = Some((id, Instant::now()));
            }
            Said::Full(on) => {
                match self.before.take() {
                    Some(before) if !on => win.leave_screen(&before),
                    None if on => self.before = Some(win.fill_screen()),
                    before => self.before = before,
                }
                self.lay(win);
            }
            Said::Saved(path) => return Then::Saved(path),
            Said::Close => return Then::Close,
            Said::Quiet(is_quiet) => {
                let rested = self.rests();
                self.is_quiet = is_quiet;
                return if self.rests() == rested { Then::Nothing } else { Then::Rests };
            }
            Said::Gone => {
                (self.state, self.is_calling, self.is_quiet) = (State::Coming, false, false);
                return Then::Coming;
            }
        }
        Then::Nothing
    }

    /// Whether the page hides everything but the upper edge.
    pub fn covers(&self) -> bool {
        self.state == State::There
    }

    pub fn is_full(&self) -> bool {
        self.before.is_some()
    }

    pub fn menu(&mut self, win: Win, fresh: Option<&str>) -> Option<Wish> {
        const NOTICES: u32 = 1;
        const STAYS: u32 = 2;
        const HIDDEN: u32 = 3;
        const AGAIN: u32 = 4;
        const NATIVE: u32 = 5;
        const FORGET: u32 = 6;
        const QUIT: u32 = 7;
        const KEYS: u32 = 8;
        const RENEW: u32 = 9;
        const LOOKS: u32 = 100;
        let tick = |id, name: &str, on| Item::new(id, name).mark(Mark::Tick, on);
        let worn = native::app_look();
        let looks = dress::names().enumerate().map(|(i, name)| Item::new(LOOKS + i as u32, name).mark(Mark::Dot, i == worn).off(self.is_light && i > dress::SUITES));
        let mut looks: Vec<_> = looks.collect();
        if self.is_light {
            looks.extend([Item::line(), Item::new(0, "The others need Discord's dark theme").off(true)]);
        }
        let mut items = vec![
            Item::new(0, "Look").glyph("\u{E790}").with(looks),
            tick(NOTICES, "Notifications", native::may_notify()),
            tick(STAYS, "Stay when the window is closed", native::stays()),
            tick(HIDDEN, "Hide from screen sharing", native::is_hidden()),
            tick(KEYS, "Mute and deafen from other programs too", native::hears_keys()).keys("Ctrl+Shift+M, D"),
            Item::line(),
            Item::new(AGAIN, "Load again").glyph("\u{E72C}").keys("Ctrl+R"),
            Item::new(NATIVE, "Use Kcord's own view\u{2026}").glyph("\u{E8A7}"),
            Item::line(),
            Item::new(FORGET, "Forget this sign-in"),
            Item::new(QUIT, "Quit"),
        ];
        if let Some(version) = fresh {
            items.splice(..0, [Item::new(RENEW, format!("Update to {version}")).glyph("\u{E896}"), Item::line()]);
        }
        match popup::show(win, kit::window::pointer(), items)? {
            RENEW => return Some(Wish::Renew),
            NOTICES => native::set_notify(!native::may_notify()),
            STAYS => native::set_stays(!native::stays()),
            HIDDEN => {
                native::set_hidden(!native::is_hidden());
                native::hide_from_screens(win);
            }
            KEYS => {
                native::set_hears_keys(!native::hears_keys());
                self.hear_keys(win);
            }
            look if look >= LOOKS => {
                native::set_app_look((look - LOOKS) as usize);
                self.wear();
            }
            AGAIN => self.order("reload"),
            NATIVE => return Some(Wish::Native),
            FORGET => return Some(Wish::Forget),
            QUIT => return Some(Wish::Quit),
            _ => {}
        }
        None
    }

    /// Closes it with everything it kept.
    pub fn forget(mut self) {
        match self.page.take() {
            Some(page) => page.forget(),
            None => page::forget(),
        }
    }

    /// Dark writing on a light page and the other way round.
    fn ink(&self) -> Color {
        let [_, r, g, b] = self.back.rgb.to_be_bytes().map(u32::from);
        if r * 299 + g * 587 + b * 114 > 140_000 { rgb(0x1D1D1F) } else { rgb(0xF2F2F4) }
    }

    /// Everything that isn't the page's. `word` is what the program has to say, and how much of it is there.
    pub fn draw(&self, b: &mut Brush, (word, there): (&str, f32), is_grown: bool, w: f32, h: f32) {
        let ink = self.ink();
        b.c.fill(Rect::new(0.0, 0.0, w, h), 0.0, self.back);
        if self.is_full() {
            return;
        }
        let knobs = [(17.0, "\u{E8BB}", 10.0, Hot::Close), (52.0, if is_grown { "\u{E923}" } else { "\u{E922}" }, 10.0, Hot::Maximise), (88.0, "\u{E921}", 10.0, Hot::Minimise), (124.0, "\u{E712}", 13.0, Hot::AppMenu)];
        for (right, glyph, size, hot) in knobs {
            let (area, is_over, closes) = (Rect::around(w - right, TOP / 2.0, 32.0, TOP - 4.0), b.is_over(&hot), hot == Hot::Close);
            if is_over {
                b.c.fill(area, 8.0, if closes { theme::danger() } else { ink.fade(0.1) });
            }
            b.middle(glyph, Style::icon(size * b.give(&hot)), area.centre(), if is_over && closes { theme::WHITE } else { ink.fade(0.85) });
            b.hot.push((area, hot));
        }
        if there > 0.01 {
            let style = Style::ui(12.5, 500);
            let word = b.text.fit(word, style, w - 340.0);
            let area = Rect::around(w / 2.0, TOP / 2.0 + 1.0, b.text.width(&word, style) + 24.0, TOP - 6.0);
            b.c.fill(area, area.h / 2.0, ink.fade(0.1 * there));
            b.middle(&word, style, (area.centre().0, area.centre().1 - 0.5), ink.fade(there));
            b.hot.push((area, Hot::Word));
        }
        let (x, y) = (w / 2.0, h / 2.0);
        match self.state {
            State::There => {}
            State::Coming => waves(b, (x, y)),
            State::Lost => {
                b.middle("Discord didn't come up", Style::ui(22.0, 700), (x, y - 52.0), ink);
                b.middle("Is the internet on? Kcord needs Tangerine for it too.", Style::ui(13.5, 400), (x, y - 22.0), ink.fade(0.65));
                let button = Rect::around(x, y + 26.0, 124.0, 36.0);
                b.c.fill(button, 12.0, theme::accent().fade(if b.is_over(&Hot::App) { 0.86 } else { 1.0 }));
                b.middle("Try again", Style::ui(13.5, 600), (button.centre().0, button.centre().1 - 0.5), theme::WHITE);
                b.hot.push((button, Hot::App));
            }
        }
    }
}
