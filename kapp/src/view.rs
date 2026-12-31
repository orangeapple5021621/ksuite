//! The window: what the app is, who made it, what it may do, and how far it is with being installed.

use crate::install::{self, News};
use crate::pack::{self, Pack};
use kit::window::key_down;
use kit::{icon, theme, Align, Button, Canvas, Color, Event, Hit, Rect, Spring, Sprite, Style, Text, Win};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 80;
const HEADER: f32 = 48.0;
const EDGE: f32 = 24.0;
const ICON: f32 = 72.0;
const ROW: f32 = 34.0;
const LINE: f32 = 20.0;
const PLAIN: Style = Style::ui(13.5, 450);
const SMALL: Style = Style::ui(12.5, 450);
const STRONG: Style = Style::ui(14.0, 600);

/// What Windows calls a right, and what it means.
const RIGHTS: [(&[&str], &str, &str); 14] = [
    (&["runFullTrust", "unvirtualizedResources", "packagedServices", "localSystemServices"], "\u{E7EF}", "Everything that other programs can do"),
    (&["allowElevation"], "\u{EA18}", "Ask for the rights of an administrator"),
    (&["broadFileSystemAccess"], "\u{E8B7}", "Read and change all your files"),
    (&["documentsLibrary"], "\u{E8A5}", "Your documents"),
    (&["picturesLibrary"], "\u{E8B9}", "Your pictures"),
    (&["videosLibrary"], "\u{E8B2}", "Your videos"),
    (&["musicLibrary"], "\u{E8D6}", "Your music"),
    (&["webcam"], "\u{E722}", "Your camera"),
    (&["microphone"], "\u{E720}", "Your microphone"),
    (&["location"], "\u{E81D}", "Where you are"),
    (&["contacts", "contactsSystem"], "\u{E77B}", "Your contacts"),
    (&["appointments", "appointmentsSystem"], "\u{E787}", "Your calendar"),
    (&["bluetooth", "usb", "humaninterfacedevice", "serialcommunication"], "\u{E702}", "Devices that are connected"),
    (&["internetClient", "internetClientServer", "privateNetworkClientServer"], "\u{E774}", "The internet and your network"),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Main,
    Other,
}

#[derive(Clone, PartialEq, Debug)]
enum State {
    /// Nothing was done yet; the version that is there already.
    Asks(Option<[u16; 4]>),
    Going(u32),
    Done,
    Failed(String),
}

pub struct View {
    file: PathBuf,
    pack: Option<Pack>,
    icon: Option<Sprite>,
    state: State,
    news: Arc<Mutex<Vec<News>>>,
    shown: Spring,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    text: Text,
}

impl View {
    pub fn new(file: PathBuf) -> Self {
        let pack = pack::read(&file).ok();
        let there = pack.as_ref().filter(|pack| !pack.family.is_empty()).and_then(install::installed);
        Self::of(file, pack, State::Asks(there))
    }

    fn of(file: PathBuf, pack: Option<Pack>, state: State) -> Self {
        // Twice as large, for a screen that shows everything larger.
        let icon = pack.as_ref().and_then(|pack| pack.icon.as_ref()).and_then(|file| icon::thumbnail(&file.to_string_lossy(), ICON as i32 * 2));
        Self { file, pack, icon, state, news: Arc::default(), shown: Spring::default(), over: None, held: None, hot: Vec::new(), glow: HashMap::new(), text: Text::new() }
    }

    /// What the two buttons say.
    fn buttons(&self) -> (Option<&'static str>, &'static str) {
        let starts = self.pack.as_ref().is_some_and(|pack| !pack.starts.is_empty());
        let Some(pack) = &self.pack else { return (None, "Close") };
        match &self.state {
            State::Asks(None) => (Some("Install"), "Cancel"),
            State::Asks(Some(there)) if *there < pack.version => (Some("Update"), "Cancel"),
            State::Asks(Some(_)) | State::Done => (starts.then_some("Open"), "Close"),
            State::Going(_) => (None, "Hide"),
            State::Failed(_) => (Some("Try again"), "Close"),
        }
    }

    fn press(&mut self, win: Win, hot: Hot) {
        let is_going = matches!(self.state, State::Going(_));
        match (hot, self.buttons().0) {
            // Windows goes on with it by itself, but then nobody would hear how it ended.
            (Hot::Close | Hot::Other, _) if is_going => win.command(SC_MINIMIZE),
            (Hot::Close | Hot::Other, _) => kit::window::quit(),
            (Hot::Main, Some("Open")) => {
                self.open();
                kit::window::quit();
            }
            (Hot::Main, Some(_)) => {
                self.state = State::Going(0);
                self.shown = Spring::default();
                let (news, window) = (self.news.clone(), win.hwnd.0 as isize);
                install::start(self.file.clone(), move |one| {
                    news.lock().unwrap().push(one);
                    let _ = unsafe { PostMessageW(Some(windows::Win32::Foundation::HWND(window as _)), START, Default::default(), Default::default()) };
                });
            }
            _ => {}
        }
    }

    fn open(&self) {
        let Some(pack) = &self.pack else { return };
        kit::app::open(&format!("{}!{}", pack.family, pack.starts), "");
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn hear(&mut self) {
        for news in std::mem::take(&mut *self.news.lock().unwrap()) {
            self.state = match news {
                News::Going(percent) => State::Going(percent),
                News::Done => State::Done,
                News::Failed(reason) => State::Failed(reason),
            };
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
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => self.held = self.at(x, y),
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    return self.pressed(win, hot);
                }
            }
            Event::Key(key) => match VIRTUAL_KEY(key) {
                VK_ESCAPE => return self.pressed(win, Hot::Close),
                VK_W if key_down(VK_CONTROL) => return self.pressed(win, Hot::Close),
                VK_RETURN => return self.pressed(win, Hot::Main),
                _ => return,
            },
            Event::User(START, ..) => self.hear(),
            Event::Close => return self.pressed(win, Hot::Close),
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
}

/// How it looks.
impl View {
    fn pressed(&mut self, win: Win, hot: Hot) {
        self.press(win, hot);
        win.redraw();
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
        if let State::Going(percent) = self.state {
            self.shown.to = percent as f32 / 100.0;
            moving |= self.shown.step(dt, 0.3, 1.0);
        }
        c.clear(theme::page());
        self.hot.clear();
        let close = Rect::around(w - 26.0, HEADER / 2.0, 32.0, 32.0);
        self.hover(c, close, 9.0, Hot::Close);
        self.text.draw(c, "\u{E8BB}", Style::icon(10.5), close.centre(), Align::Centre, theme::ink());

        let button = |right: f32, wide: f32| Rect::new(right - wide, h - EDGE - 40.0, wide, 40.0);
        let (main, other) = self.buttons();
        let mut right = w - EDGE;
        if let Some(name) = main {
            let area = button(right, self.text.width(name, STRONG).max(60.0) + 44.0);
            c.fill(area, 13.0, theme::accent());
            self.hover(c, area, 13.0, Hot::Main);
            self.text.draw(c, name, STRONG, area.centre(), Align::Centre, theme::WHITE);
            right = area.x - 8.0;
        }
        let area = button(right, self.text.width(other, STRONG).max(60.0) + 36.0);
        c.fill(area, 13.0, theme::card());
        self.hover(c, area, 13.0, Hot::Other);
        self.text.draw(c, other, STRONG, area.centre(), Align::Centre, theme::ink());

        let Some(pack) = self.pack.clone() else {
            self.text.draw(c, "This package cannot be read", Style::ui(17.0, 600), (w / 2.0, h / 2.0 - 40.0), Align::Centre, theme::ink());
            return moving;
        };
        let mut y = self.draw_head(c, w, &pack);
        let host = pack.from.split("://").nth(1).and_then(|rest| rest.split('/').next());
        let about = host.map_or(pack.about.clone(), |host| format!("Windows gets it from {host}, and looks there for updates."));
        if !about.is_empty() {
            y = self.draw_words(c, (EDGE, y), w - 2.0 * EDGE, (&about, 3), theme::ink()) + 14.0;
        }
        let low = area.y - 16.0;
        let from = self.draw_state(c, Rect::new(EDGE, y, w - 2.0 * EDGE, low - y));
        self.draw_rights(c, Rect::new(EDGE, y, w - 2.0 * EDGE, from - y - 12.0), &pack);
        moving
    }

    fn draw_head(&mut self, c: &mut Canvas, w: f32, pack: &Pack) -> f32 {
        let place = Rect::new(EDGE, HEADER, ICON, ICON);
        match &self.icon {
            Some(icon) => c.sprite(icon, place, 1.0),
            None => {
                c.fill(place, 18.0, theme::card());
                self.text.draw(c, "\u{E7B8}", Style::icon(30.0), place.centre(), Align::Centre, theme::muted());
            }
        }
        let (x, wide) = (place.right() + 18.0, w - EDGE - place.right() - 18.0);
        self.text.draw_fit(c, &pack.name, Style::ui(20.0, 650), (x, place.y + 16.0), wide, theme::ink());
        self.text.draw_fit(c, &pack.maker, PLAIN, (x, place.y + 41.0), wide, theme::muted());
        let version = pack.version.map(|part| part.to_string()).join(".");
        let there = match &self.state {
            State::Asks(Some(there)) if *there == pack.version => ", is there already".to_string(),
            State::Asks(Some(there)) if *there > pack.version => ", a newer one is there already".to_string(),
            State::Asks(Some(there)) => format!(", instead of {}", there.map(|part| part.to_string()).join(".")),
            _ => String::new(),
        };
        self.text.draw_fit(c, &format!("Version {version}{there}"), SMALL, (x, place.y + 61.0), wide, theme::faint());
        place.bottom() + 20.0
    }

    /// How far it is, or why it failed. Returns where that begins.
    fn draw_state(&mut self, c: &mut Canvas, area: Rect) -> f32 {
        let (words, ink) = match &self.state {
            State::Asks(_) => return area.bottom() + 12.0,
            State::Going(percent) => (format!("Installing\u{2026} {percent} %"), theme::muted()),
            State::Done => ("It is installed".to_string(), theme::ink()),
            State::Failed(reason) => (reason.clone(), theme::danger()),
        };
        let lines = self.text.rows(&words, PLAIN, area.w).len().min(4);
        let is_going = matches!(self.state, State::Going(_));
        let from = area.bottom() - lines as f32 * LINE - if is_going { 16.0 } else { 0.0 };
        self.draw_words(c, (area.x, from), area.w, (&words, lines), ink);
        if is_going {
            let track = Rect::new(area.x, area.bottom() - 6.0, area.w, 6.0);
            c.fill(track, 3.0, theme::shade(30));
            c.fill(Rect { w: (track.w * self.shown.x.clamp(0.0, 1.0)).max(6.0), ..track }, 3.0, theme::accent());
        }
        from
    }

    /// Writes at most so many lines. Returns where they end.
    fn draw_words(&mut self, c: &mut Canvas, (x, mut y): (f32, f32), wide: f32, (words, most): (&str, usize), ink: Color) -> f32 {
        let starts = self.text.rows(words, PLAIN, wide);
        let ends = starts.iter().skip(1).copied().chain([words.len() as u32]);
        for (from, to) in starts.iter().zip(ends).take(most) {
            self.text.draw(c, words[*from as usize..to as usize].trim_end(), PLAIN, (x, y + LINE / 2.0), Align::Left, ink);
            y += LINE;
        }
        y
    }

    fn draw_rights(&mut self, c: &mut Canvas, area: Rect, pack: &Pack) {
        let mut rows = rights(pack);
        let fits = ((area.h - 44.0) / ROW).floor().max(0.0) as usize;
        rows.truncate(fits);
        if rows.is_empty() {
            return;
        }
        let card = Rect { h: rows.len() as f32 * ROW + 44.0, ..area };
        c.fill(card, 14.0, theme::card());
        self.text.draw(c, "It may use", Style::ui(12.5, 600), (card.x + 16.0, card.y + 20.0), Align::Left, theme::muted());
        for (i, (glyph, words)) in rows.iter().enumerate() {
            let y = card.y + 36.0 + (i as f32 + 0.5) * ROW;
            self.text.draw(c, glyph, Style::icon(15.0), (card.x + 26.0, y), Align::Centre, theme::ink());
            self.text.draw_fit(c, words, PLAIN, (card.x + 48.0, y), card.w - 64.0, theme::ink());
        }
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held == Some(hot) && self.over == Some(hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow.get(&hot).map_or(0.0, |glow| glow.x)));
        self.hot.push((area, hot));
    }
}

/// What it may do, in plain words and each thing once.
fn rights(pack: &Pack) -> Vec<(&'static str, &'static str)> {
    let asks = |names: &[&str]| pack.rights.iter().any(|right| names.iter().any(|name| name.eq_ignore_ascii_case(right)));
    RIGHTS.iter().filter(|(names, ..)| asks(names)).map(|(_, glyph, words)| (*glyph, *words)).collect()
}

/// How it looks, for checks.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let pack = Pack { name: "Photo Tools".into(), maker: "Contoso".into(), about: "Makes your pictures a little better".into(), version: [2, 10, 0, 4], family: "x".into(), starts: "App".into(), rights: ["runFullTrust", "internetClient", "picturesLibrary"].map(String::from).to_vec(), ..Pack::default() };
    let mut view = match kind {
        "going" => View::of(PathBuf::new(), Some(pack), State::Going(42)),
        "done" => View::of(PathBuf::new(), Some(pack), State::Done),
        "failed" => View::of(PathBuf::new(), Some(pack), State::Failed("This PC does not know who made it. If you do, open the certificate that came with it and allow its apps.".into())),
        "update" => View::of(PathBuf::new(), Some(pack), State::Asks(Some([1, 0, 0, 0]))),
        "broken" => View::of(PathBuf::new(), None, State::Asks(None)),
        "link" => View::of(PathBuf::new(), Some(Pack { from: "https://apps.example/a.msix".into(), rights: Vec::new(), about: String::new(), ..pack }), State::Asks(None)),
        "new" => View::of(PathBuf::new(), Some(pack), State::Asks(None)),
        file => View::new(PathBuf::from(file)),
    };
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    for _ in 0..30 {
        view.draw(&mut canvas, 0.1);
    }
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_says_what_happens() {
        let main = |state, version| View::of(PathBuf::new(), Some(Pack { version, starts: "App".into(), ..Pack::default() }), state).buttons().0;
        assert_eq!(main(State::Asks(None), [1, 0, 0, 0]), Some("Install"));
        assert_eq!(main(State::Asks(Some([1, 0, 0, 0])), [1, 2, 0, 0]), Some("Update"));
        assert_eq!(main(State::Asks(Some([1, 2, 0, 0])), [1, 2, 0, 0]), Some("Open"));
        assert_eq!(main(State::Going(3), [1, 0, 0, 0]), None);
    }

    #[test]
    fn rights_are_told_once() {
        let pack = Pack { rights: ["internetClient", "privateNetworkClientServer", "RUNFULLTRUST", "somethingNew"].map(String::from).to_vec(), ..Pack::default() };
        assert_eq!(rights(&pack).iter().map(|(_, words)| *words).collect::<Vec<_>>(), ["Everything that other programs can do", "The internet and your network"]);
    }

    #[test]
    fn every_look_can_be_drawn() {
        for kind in ["new", "going", "done", "failed", "update", "broken", "link"] {
            picture(kind, 460, 520, 1.0);
        }
    }
}
