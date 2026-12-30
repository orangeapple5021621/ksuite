//! The window: a small Spotify that shows the look, and everything that can be changed about it.

mod draw;
mod plugins;
mod rows;

use crate::look::{self, about, Field, Group, Kind, Look, PAGES, READY};
use crate::plugins::{Plugin, Plugins};
use crate::preview::Preview;
use crate::weave::State;
use crate::work::{Job, News, Worker, NEWS};
use kit::hue::{hsv, to_hsv};
use kit::window::Pointer;
use kit::{Button, Canvas, Event, Hit, Input, Rect, Scroll, Spring, Stretch, Style, Text, View, Win};
use kpick::files::Wish;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{SC_MINIMIZE, SW_SHOWNORMAL};

pub const WIDTH: i32 = 1060;
pub const HEIGHT: i32 = 680;
const TOP: f32 = 62.0;
const SAVE: usize = 1;
const PLAIN: Style = Style::ui(13.0, 400);
const SMALL: Style = Style::ui(12.0, 400);
const STRONG: Style = Style::ui(13.0, 600);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Looks,
    Of(Group),
    Plugins,
    /// A list that the page about letters opens.
    Fonts,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Close,
    Minimise,
    Back,
    Go(usize),
    Slider(&'static str),
    Switch(&'static str),
    Choice(&'static str),
    Colour(&'static str),
    Usual(&'static str),
    Font,
    PickFont(usize),
    File(&'static str),
    Folder,
    Wear(usize),
    WearOwn(usize),
    DropOwn(usize),
    Keep,
    Name,
    Plugin(usize),
    AddPlugins,
    PluginFolder,
    Hue,
    Shade,
    Hex,
    /// The large button: puts the look on, or opens Spotify.
    Main,
    TakeOut,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Hex,
    Name,
}

struct Picker {
    name: &'static str,
    /// Colour, strength and light, from 0 to 1.
    hue: f32,
    full: f32,
    light: f32,
}

pub struct Window {
    text: Text,
    preview: Preview,
    worker: Option<Worker>,
    look: Look,
    kept: Vec<(String, Look)>,
    page: Page,
    marker: Stretch,
    arrive: Spring,
    scroll: Scroll,
    /// How high the page is, and how much of it can be seen.
    long: (f32, f32),
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    held: Option<Hot>,
    typing: Option<(What, Input)>,
    picker: Option<Picker>,
    knobs: HashMap<&'static str, Spring>,
    fonts: Vec<&'static str>,
    /// All plugins, each with its switch.
    plugins: Vec<(Plugin, Spring)>,
    news: News,
    busy: bool,
}

fn number_of(page: Page) -> usize {
    match page {
        Page::Looks => 0,
        Page::Plugins => PAGES.len() + 1,
        Page::Fonts => number_of(Page::Of(Group::Letters)),
        Page::Of(group) => PAGES.iter().position(|(known, ..)| *known == group).map_or(0, |i| i + 1),
    }
}

fn page_at(number: usize) -> Page {
    if number == PAGES.len() + 1 {
        return Page::Plugins;
    }
    number.checked_sub(1).and_then(|i| PAGES.get(i)).map_or(Page::Looks, |(group, ..)| Page::Of(*group))
}

impl Window {
    pub fn new(look: Look) -> Self {
        let mut marker = Stretch::default();
        marker.jump(0.0, 1.0);
        Self {
            text: Text::new(),
            preview: Preview::new(Default::default(), 0),
            worker: None,
            look,
            kept: look::kept(),
            page: Page::Looks,
            marker,
            arrive: Spring::at(1.0),
            scroll: Scroll::default(),
            long: (0.0, 0.0),
            hot: Vec::new(),
            over: None,
            held: None,
            typing: None,
            picker: None,
            knobs: HashMap::new(),
            fonts: Vec::new(),
            plugins: Vec::new(),
            news: News { state: State::Ours, is_current: true, version: String::new(), runs: false, problem: None },
            busy: true,
        }
    }

    fn begin(&mut self, win: Win) {
        self.preview = Preview::new(win.hwnd, NEWS);
        self.worker = Some(Worker::start(win.hwnd));
        self.ask(Job::See);
    }

    fn ask(&self, job: Job) {
        if let Some(worker) = &self.worker {
            worker.ask(job);
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn area_of(&self, hot: Hot) -> Rect {
        self.hot.iter().find(|(_, known)| *known == hot).map_or(Rect::default(), |(area, _)| *area)
    }

    fn most(&self) -> f32 {
        (self.long.0 - self.long.1).max(0.0)
    }

    fn go(&mut self, page: Page) {
        if self.page != page {
            let number = number_of(page) as f32;
            self.marker.go(number, number + 1.0);
            self.page = page;
            self.scroll = Scroll::default();
            self.arrive = Spring { x: 0.0, v: 0.0, to: 1.0 };
            self.knobs.clear();
        }
        if page == Page::Fonts && self.fonts.is_empty() {
            self.fonts = kit::text::families().into_iter().map(|name| &*name.leak()).collect();
        }
        if page == Page::Plugins {
            self.see_plugins();
        }
        (self.typing, self.picker) = (None, None);
    }

    fn see_plugins(&mut self) {
        self.plugins = Plugins::here().list().into_iter().map(|plugin| (Spring::at(plugin.is_on as u8 as f32), plugin)).map(|(knob, plugin)| (plugin, knob)).collect();
    }

    /// Shows a change at once, and lets Spotify follow when the hand rests for a moment.
    fn changed(&self, win: Win) {
        const PAUSE: u32 = 140;
        win.timer(SAVE, PAUSE, 0);
    }

    fn save(&self) {
        look::save(&self.look);
        self.ask(Job::Dress(self.look.clone()));
    }

    fn set(&mut self, win: Win, name: &str, value: &str) {
        if self.look.get(name) != value {
            self.look.set(name, value);
            self.changed(win);
        }
    }

    fn wear(&mut self, win: Win, look: Look) {
        (self.look, self.picker) = (look, None);
        self.knobs.clear();
        self.changed(win);
    }

    fn drag(&mut self, win: Win, held: Hot, x: f32, y: f32) {
        let area = self.area_of(held);
        let part = |from: f32, long: f32, at: f32| ((at - from) / long).clamp(0.0, 1.0);
        match held {
            Hot::Slider(name) => {
                let Some(Field { kind: Kind::Number(low, high, step, _), .. }) = about(name) else { return };
                let track = area.inset(8.0);
                let value = (low + ((high - low) * part(track.x, track.w, x) / step).round() * step).clamp(*low, *high);
                self.set(win, name, &format!("{value}"));
            }
            Hot::Hue | Hot::Shade => {
                let Some(picker) = &mut self.picker else { return };
                if held == Hot::Hue {
                    picker.hue = part(area.x, area.w, x).min(0.9999);
                } else {
                    (picker.full, picker.light) = (part(area.x, area.w, x), 1.0 - part(area.y, area.h, y));
                }
                let (name, colour) = (picker.name, hsv(picker.hue, picker.full, picker.light));
                self.typing = None;
                self.set(win, name, &format!("{colour:06X}"));
            }
            _ => {}
        }
    }

    fn down(&mut self, win: Win, x: f32, y: f32) {
        self.finish(win);
        let Some(hot) = self.at(x, y) else { return };
        match hot {
            Hot::Slider(_) | Hot::Hue | Hot::Shade => {
                self.held = Some(hot);
                win.capture(true);
                self.drag(win, hot, x, y);
            }
            Hot::Hex => {
                let value = self.picker.as_ref().map_or(String::new(), |picker| format!("{:06X}", hsv(picker.hue, picker.full, picker.light)));
                self.typing = Some((What::Hex, Input::new(&value, value.len())));
            }
            _ => {}
        }
    }

    fn click(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => return self.quit(win),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Go(number) => self.go(page_at(number)),
            Hot::Back => self.go(Page::Of(Group::Letters)),
            Hot::Switch(name) => {
                let value = if self.look.is(name) { "no" } else { "yes" };
                self.set(win, name, value);
            }
            Hot::Choice(name) => self.choose(win, name),
            Hot::Usual(name) => {
                self.picker = None;
                let usual = about(name).map_or("", |field| field.usual);
                self.set(win, name, usual);
            }
            Hot::Colour(name) => {
                let is_open = self.picker.as_ref().is_some_and(|picker| picker.name == name);
                let (hue, full, light) = to_hsv(self.colour(name));
                self.picker = (!is_open).then_some(Picker { name, hue, full, light });
            }
            Hot::Font => self.go(Page::Fonts),
            Hot::PickFont(i) => {
                let name = i.checked_sub(1).map_or("", |i| self.fonts[i]);
                self.set(win, "font", name);
            }
            Hot::File(name) => {
                let types: &[_] = if name == "picture" { &[("Pictures and films", "*.gif;*.png;*.jpg;*.jpeg;*.webp;*.avif;*.bmp;*.svg;*.mp4;*.webm;*.m4v;*.mov")] } else { &[("Style sheets", "*.css")] };
                self.choose_file(win, name, "open", types);
            }
            Hot::Folder => self.choose_file(win, "picture", "folder", &[]),
            Hot::Wear(i) => self.wear(win, Look::of(READY[i].1)),
            Hot::WearOwn(i) => self.wear(win, self.kept[i].1.clone()),
            Hot::DropOwn(i) => {
                look::drop(&self.kept[i].0);
                self.kept = look::kept();
            }
            Hot::Keep => self.typing = Some((What::Name, Input::new("My look", 7))),
            Hot::Plugin(i) => {
                if let Some((plugin, _)) = self.plugins.get_mut(i) {
                    plugin.is_on = Plugins::here().turn(&plugin.name, !plugin.is_on).is_ok() != plugin.is_on;
                    self.ask(Job::See);
                }
            }
            Hot::AddPlugins => {
                self.busy = true;
                self.ask(Job::AddPlugins(self.look.clone()));
            }
            Hot::PluginFolder => _ = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(Plugins::here().folder().as_path()), None, None, SW_SHOWNORMAL) },
            Hot::Main => self.main_button(),
            Hot::TakeOut => {
                self.busy = true;
                self.ask(Job::TakeOut);
            }
            Hot::Slider(_) | Hot::Hue | Hot::Shade | Hot::Hex | Hot::Name => {}
        }
    }

    fn main_button(&mut self) {
        match self.news.state {
            State::Missing => _ = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from("https://www.spotify.com/download/windows/"), None, None, SW_SHOWNORMAL) },
            State::Ours if self.news.is_current => self.ask(Job::Open(self.look.clone())),
            State::Ours | State::Plain | State::Others => {
                self.busy = true;
                self.ask(Job::PutOn(self.look.clone()));
            }
        }
    }

    fn choose(&mut self, win: Win, name: &'static str) {
        let Some(Field { kind: Kind::Choice(all), .. }) = about(name) else { return };
        let names: Vec<String> = all.iter().map(|value| upper(value)).collect();
        let entries: Vec<_> = names.iter().zip(*all).map(|(shown, value)| (shown.as_str(), *value == self.look.get(name))).collect();
        if let Some(i) = kit::menu::menu(win, kit::window::pointer(), &entries) {
            self.set(win, name, all[i]);
        }
        self.over = None;
    }

    fn choose_file(&mut self, win: Win, name: &'static str, mode: &str, types: &[(&str, &str)]) {
        let near = PathBuf::from(self.look.get(name));
        let title = if name == "picture" { "Background" } else { "Your own styles" };
        let wish = Wish { mode, title, near: Some(&near).filter(|near| near.is_absolute()).map(PathBuf::as_path), name: "", types, kind: 0 };
        if let Some(path) = kit::window::modal(|| wish.ask(win.hwnd)).pop() {
            self.use_file(win, &path);
        }
    }

    /// Takes a file that was chosen or dropped: a picture, a style sheet, or a look from somebody else.
    fn use_file(&mut self, win: Win, path: &Path) {
        let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let place = path.to_string_lossy();
        match kind.as_str() {
            "css" => {
                self.set(win, "own styles", &place);
                self.go(Page::Of(Group::Clean));
            }
            "json" => {
                let look = Look::read(&std::fs::read_to_string(path).unwrap_or_default());
                if look != Look::default() {
                    look::keep(&path.file_stem().unwrap_or_default().to_string_lossy(), &look);
                    self.kept = look::kept();
                    self.wear(win, look);
                    self.go(Page::Looks);
                }
            }
            "js" => {
                let _ = Plugins::here().add(path);
                self.go(Page::Plugins);
                self.ask(Job::See);
            }
            _ if path.is_dir() || look::is_picture(path) => {
                self.preview.forget(&place);
                self.look.set("behind", "my own");
                self.look.set("picture", &place);
                // Panels that are solid would hide it.
                if !self.look.is_own("solid") {
                    self.look.set("solid", "60");
                    self.look.set("frosted", "24");
                }
                self.changed(win);
                self.go(Page::Of(Group::Background));
            }
            _ => {}
        }
    }

    /// Takes over what was typed.
    fn finish(&mut self, win: Win) {
        let Some((what, input)) = self.typing.take() else { return };
        let value = input.text().trim().to_string();
        match what {
            What::Hex => {
                let value = value.trim_start_matches('#').to_uppercase();
                if let (Some(colour), Some(picker)) = (look::colour(&value), &mut self.picker) {
                    (picker.hue, picker.full, picker.light) = to_hsv(colour);
                    let name = picker.name;
                    self.set(win, name, &value);
                }
            }
            What::Name if !value.is_empty() => {
                look::keep(&value, &self.look);
                self.kept = look::kept();
            }
            What::Name => {}
        }
    }

    fn key(&mut self, win: Win, key: u16) {
        if let Some((_, input)) = &mut self.typing {
            match VIRTUAL_KEY(key) {
                VK_RETURN => self.finish(win),
                VK_ESCAPE => self.typing = None,
                _ => _ = input.key(key),
            }
            return;
        }
        match VIRTUAL_KEY(key) {
            VK_ESCAPE if self.picker.is_some() => self.picker = None,
            VK_ESCAPE if self.page == Page::Fonts => self.go(Page::Of(Group::Letters)),
            VK_TAB => {
                let step = if kit::window::key_down(VK_SHIFT) { PAGES.len() + 1 } else { 1 };
                self.go(page_at((number_of(self.page) + step) % (PAGES.len() + 2)));
            }
            _ => {}
        }
    }

    /// The colour a setting has now, even if the look decides about it.
    fn colour(&self, name: &str) -> u32 {
        let palette = crate::dress::palette(&self.look);
        let two = crate::dress::two_colours(&self.look);
        self.look.colour(name).unwrap_or(match name {
            "accent" => palette.accent,
            "page" => palette.page,
            "panels" => palette.card,
            "letters" => palette.ink,
            "quiet letters" => palette.quiet,
            "first colour" => two[0],
            _ => two[1],
        })
    }

    fn quit(&mut self, win: Win) {
        self.finish(win);
        win.stop_timer(SAVE);
        look::save(&self.look);
        // What was changed last still has to reach Spotify.
        let place = crate::weave::Place::here();
        if self.worker.is_some() && place.state() == State::Ours && !self.busy {
            let _ = crate::dress::put(&self.look, &place.ours());
        }
        kit::window::quit();
    }
}

fn upper(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// Starts the window's own work once Windows has made it.
pub fn begin(win: Win) {
    win.tell(Event::User(NEWS, 1, 0));
}

impl View for Window {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(NEWS, 1, _) => self.begin(win),
            Event::User(NEWS, ..) => {
                self.preview.arrived();
                if let Some(news) = self.worker.as_ref().and_then(Worker::news) {
                    (self.news, self.busy) = (news, false);
                    if self.page == Page::Plugins && self.plugins.is_empty() {
                        self.see_plugins();
                    }
                }
            }
            Event::Active(true) if !self.busy => self.ask(Job::See),
            Event::Timer(SAVE) => {
                win.stop_timer(SAVE);
                return self.save();
            }
            Event::Move(x, y) => {
                self.over = self.at(x, y);
                if let Some(held) = self.held {
                    self.drag(win, held, x, y);
                }
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => self.down(win, x, y),
            Event::Up(Button::Left, x, y) => {
                if self.held.take().is_some() {
                    win.capture(false);
                } else if let Some(hot) = self.at(x, y).filter(|hot| !self.busy || !matches!(hot, Hot::Main | Hot::TakeOut | Hot::AddPlugins | Hot::Plugin(_))) {
                    self.click(win, hot);
                }
            }
            Event::Wheel(turns) => {
                let most = self.most();
                self.scroll.wheel(-turns * 90.0, most);
            }
            Event::Key(key) => self.key(win, key),
            Event::Char(letter) if !letter.is_control() => match &mut self.typing {
                Some((_, input)) => input.char(letter),
                None => return,
            },
            Event::Dropped(files) => {
                if let [file, ..] = &kit::menu::dropped(files)[..] {
                    self.use_file(win, file);
                }
            }
            Event::Shown(false) => return kit::window::trim_memory(),
            Event::Close => return self.quit(win),
            Event::Active(_) | Event::Resized | Event::Shown(true) => {}
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if y < TOP && self.at(x, y).is_none() { Hit::Drag } else { Hit::Client }
    }

    fn pointer(&self) -> Pointer {
        if matches!(self.over, Some(Hot::Hex | Hot::Name)) { Pointer::Text } else { Pointer::Arrow }
    }

    fn least(&self) -> (i32, i32) {
        (900, 560)
    }
}

/// Draws a page into a file: `kmusic --shot Background out.bmp Glass`.
pub fn shot(page: &str, path: &str, look: &str) {
    kit::settings::Settings::load();
    let look = READY.iter().find(|(name, _)| *name == look).map_or_else(|| Look::read(&std::fs::read_to_string(look).unwrap_or_default()), |(_, changes)| Look::of(changes));
    let mut window = Window::new(look);
    let number = PAGES.iter().position(|(.., name)| *name == page).map_or(0, |i| i + 1);
    window.go(match page {
        "Fonts" => Page::Fonts,
        "Plugins" => Page::Plugins,
        _ => page_at(number),
    });
    window.news = News { state: if page == "Looks" { State::Others } else { State::Ours }, is_current: page != "Plugins", version: "1.2.88.484".into(), runs: true, problem: None };
    window.busy = false;
    window.preview.wait(&window.look.clone());
    if page == "Colours" {
        window.picker = Some(Picker { name: "accent", hue: 0.07, full: 0.9, light: 1.0 });
    }
    let mut canvas = Canvas::new(WIDTH, HEIGHT);
    while window.draw(&mut canvas, 1.0 / 60.0) {}
    let _ = canvas.save(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_draws_with_every_look() {
        let mut c = Canvas::new(WIDTH, HEIGHT);
        for (name, changes) in READY {
            let mut window = Window::new(Look::of(changes));
            for number in (0..=PAGES.len()).chain([PAGES.len() + 2]) {
                window.go(if number > PAGES.len() { Page::Fonts } else { page_at(number) });
                (0..3).for_each(|_| _ = window.draw(&mut c, 0.1));
                assert!(window.hot.iter().filter(|(area, _)| area.w > 2.0 && area.h > 2.0).count() > 10, "{name}, page {number}");
                let colours: Vec<_> = window.hot.iter().filter_map(|(_, hot)| if let Hot::Colour(name) = hot { Some(*name) } else { None }).collect();
                for name in colours {
                    window.picker = Some(Picker { name, hue: 0.5, full: 0.5, light: 0.5 });
                    window.draw(&mut c, 0.1);
                    assert!(window.area_of(Hot::Hex).w > 50.0 || window.most() > 0.0, "{name}");
                }
            }
        }
    }

    #[test]
    fn pages_know_their_numbers() {
        (0..=PAGES.len() + 1).for_each(|number| assert_eq!(number_of(page_at(number)), number));
        assert_eq!(page_at(99), Page::Looks);
    }

    #[test]
    fn everything_in_the_table_can_be_reached() {
        for (group, ..) in PAGES {
            assert!(look::FIELDS.iter().any(|field| field.group == group));
        }
    }
}
