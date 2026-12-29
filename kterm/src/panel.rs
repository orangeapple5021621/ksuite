//! The settings page that slides in beside the shell. What is changed on it shows at once.

use crate::glyphs;
use crate::keys::{Combo, ACTIONS, NONE};
use crate::look::{about, Book, Field, Group, Kind, Look, Values, COLOURS, FIELDS, LIKE_THE_SUITE, READY};
use crate::schemes::{self, mix, Scheme};
use crate::shells::Shell;
use kit::{rgb, theme, Align, Canvas, Input, Rect, Scroll, Spring, Style, Text};
use std::collections::HashMap;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const WIDE: f32 = 408.0;
const RAIL: f32 = 54.0;
const TOP: f32 = 64.0;
const EDGE: f32 = 18.0;
const TITLE: Style = Style::ui(17.0, 600);
const HEAD: Style = Style::ui(13.0, 600);
const PLAIN: Style = Style::ui(13.0, 400);
const SMALL: Style = Style::ui(12.0, 400);
const BUTTON: Style = Style::ui(12.5, 600);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Looks,
    Of(u8),
    Shells,
    Keys,
    /// Lists that a page opens.
    Fonts,
    Schemes,
}

const GROUPS: [Group; 7] = [Group::Text, Group::Colours, Group::Background, Group::Window, Group::Cursor, Group::Effects, Group::Working];
const RAILS: [(Page, &str, &str); 10] = [
    (Page::Looks, "\u{E771}", "Looks"),
    (Page::Of(0), "\u{E8D2}", "Letters"),
    (Page::Of(1), "\u{E790}", "Colours"),
    (Page::Of(2), "\u{E8B9}", "Background"),
    (Page::Of(3), "\u{E737}", "Window"),
    (Page::Of(4), "\u{E8AC}", "Cursor"),
    (Page::Of(5), "\u{E945}", "Effects"),
    (Page::Of(6), "\u{E713}", "How it works"),
    (Page::Shells, "\u{E756}", "Shells"),
    (Page::Keys, "\u{E765}", "Keys"),
];

#[derive(Clone, PartialEq, Debug)]
pub enum Hot {
    /// The sheet itself, so that clicks do not go through it.
    Sheet,
    Close,
    Back,
    Scope,
    Go(Page),
    Slider(&'static str),
    Switch(&'static str),
    Choice(&'static str),
    Colour(&'static str),
    Usual(&'static str),
    Font,
    Scheme,
    Picture,
    Folder,
    Words(&'static str),
    PickFont(usize),
    PickScheme(usize),
    Wear(usize),
    WearOwn(usize),
    DropOwn(usize),
    WearOld,
    Keep,
    Hue,
    Shade,
    Hex,
    Key(usize),
    ShellMenu(usize),
    NewShell,
    Text(What),
    Done,
}

/// Text that is being typed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Setting(&'static str),
    Hex,
    Look,
    ShellName,
    ShellCommand,
    ShellFolder,
}

/// What the window has to do for the page, because it needs Windows' menus or Files.
pub enum Wish {
    Nothing,
    Changed,
    Close,
    Scope,
    Choice(&'static str),
    Picture { folder: bool },
    ShellMenu(usize),
}

struct Picker {
    name: &'static str,
    /// Colour, strength and light, from 0 to 1.
    hue: f32,
    full: f32,
    light: f32,
}

/// A shell that is being written down.
#[derive(Default)]
struct Draft {
    /// The one that is changed; nothing for a new one.
    of: Option<String>,
    name: String,
    command: String,
    folder: String,
}

pub struct Panel {
    pub open: bool,
    slide: Spring,
    page: Page,
    /// The shell whose settings are changed; nothing for all of them.
    pub scope: String,
    scroll: Scroll,
    long: f32,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    held: Option<Hot>,
    typing: Option<(What, Input)>,
    picker: Option<Picker>,
    draft: Option<Draft>,
    /// The action that waits for its keys.
    waits: Option<usize>,
    knobs: HashMap<&'static str, Spring>,
    fonts: (Vec<&'static str>, usize),
    pub old: Option<Book>,
    area: Rect,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            open: false,
            slide: Spring::default(),
            page: Page::Looks,
            scope: String::new(),
            scroll: Scroll::default(),
            long: 0.0,
            hot: Vec::new(),
            over: None,
            held: None,
            typing: None,
            picker: None,
            draft: None,
            waits: None,
            knobs: HashMap::new(),
            fonts: Default::default(),
            old: None,
            area: Rect::default(),
        }
    }
}

fn hsv(hue: f32, full: f32, light: f32) -> u32 {
    let part = |n: f32| {
        let k = (n + hue * 6.0) % 6.0;
        ((light - light * full * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0 + 0.5) as u32
    };
    part(5.0) << 16 | part(3.0) << 8 | part(1.0)
}

fn to_hsv(color: u32) -> (f32, f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|shift| (color >> shift & 255) as f32 / 255.0);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let span = high - low;
    let hue = match () {
        _ if span == 0.0 => 0.0,
        _ if high == r => ((g - b) / span).rem_euclid(6.0),
        _ if high == g => (b - r) / span + 2.0,
        _ => (r - g) / span + 4.0,
    };
    (hue / 6.0, if high == 0.0 { 0.0 } else { span / high }, high)
}

fn upper(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// Text for a hint below a page or a setting.
fn note(name: &str) -> Option<&'static str> {
    Some(match name {
        "readable" => "Changes colours that could not be told from the background.",
        "picture" => "A picture, a GIF, or a folder with several of them. While this page is open you can also drop one on the window.",
        "rest in the background" => "Nothing moves while you use another window.",
        "frosted" => "Blurs what is behind the window. Needs less than 100 % solid.",
        "stay in the folder" => "New tabs start in the folder of the one before.",
        "copy at once" => "What you select is copied without pressing anything.",
        "words end at" => "Where a double click stops.",
        "sparks" => "Little lights fly up while you type.",
        _ => return None,
    })
}

fn shown(field: &Field, value: &str) -> String {
    match field.kind {
        Kind::Number(_, _, _, unit) => {
            if field.name == "next picture" && value == "0" {
                return "never".into();
            }
            if ["%", "°"].contains(&unit) && unit == "°" { format!("{value}{unit}") } else { format!("{value} {unit}").trim_end().into() }
        }
        _ => value.into(),
    }
}

impl Panel {
    pub fn show(&mut self) {
        self.open = true;
        self.slide.to = 1.0;
        if self.fonts.0.is_empty() {
            let (all, count) = glyphs::families();
            self.fonts = (all.into_iter().map(|name| &*name.leak()).collect(), count);
        }
        if self.old.is_none() {
            self.old = crate::import::windows_terminal();
        }
    }

    pub fn hide(&mut self) {
        self.open = false;
        self.slide.to = 0.0;
        (self.typing, self.picker, self.waits, self.held) = (None, None, None, None);
    }

    pub fn is_seen(&self) -> bool {
        self.open || self.slide.x > 0.001
    }

    pub fn has(&self, x: f32, y: f32) -> bool {
        self.open && self.area.has(x, y)
    }

    /// True while keys belong to the page.
    pub fn listens(&self) -> bool {
        self.open && (self.typing.is_some() || self.waits.is_some())
    }

    pub fn go(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.scroll = Scroll::default();
            self.knobs.clear();
        }
        (self.typing, self.picker, self.waits, self.draft) = (None, None, None, None);
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| hot.clone())
    }

    fn area_of(&self, hot: &Hot) -> Rect {
        self.hot.iter().find(|(_, known)| known == hot).map_or(Rect::default(), |(area, _)| *area)
    }

    pub fn over_text(&self) -> bool {
        matches!(self.over, Some(Hot::Text(_) | Hot::Words(_) | Hot::Hex))
    }

    /// The pointer moved. Returns what follows from dragging something.
    pub fn moved(&mut self, book: &mut Book, x: f32, y: f32) -> Wish {
        self.over = self.at(x, y);
        match self.held.clone() {
            Some(held) => self.drag(book, &held, x, y),
            None => Wish::Nothing,
        }
    }

    pub fn left(&mut self) {
        self.over = None;
    }

    pub fn wheel(&mut self, by: f32) {
        self.scroll.wheel(-by * 80.0, self.most());
    }

    fn most(&self) -> f32 {
        (self.long - (self.area.h - TOP)).max(0.0)
    }

    fn drag(&mut self, book: &mut Book, held: &Hot, x: f32, y: f32) -> Wish {
        match held {
            Hot::Slider(name) => {
                let Some(Field { kind: Kind::Number(low, high, step, _), .. }) = about(name) else { return Wish::Nothing };
                let track = self.area_of(held).inset(8.0);
                let part = ((x - track.x) / track.w).clamp(0.0, 1.0);
                let value = (low + ((high - low) * part / step).round() * step).clamp(*low, *high);
                self.set(book, name, &format!("{value}"))
            }
            Hot::Hue | Hot::Shade => {
                let area = self.area_of(held);
                let (across, down) = (((x - area.x) / area.w).clamp(0.0, 1.0), ((y - area.y) / area.h).clamp(0.0, 1.0));
                let Some(picker) = &mut self.picker else { return Wish::Nothing };
                if *held == Hot::Hue {
                    picker.hue = across.min(0.9999);
                } else {
                    (picker.full, picker.light) = (across, 1.0 - down);
                }
                let (name, color) = (picker.name, hsv(picker.hue, picker.full, picker.light));
                self.typing = None;
                self.set(book, name, &format!("{color:06X}"))
            }
            _ => Wish::Nothing,
        }
    }

    fn set(&mut self, book: &mut Book, name: &str, value: &str) -> Wish {
        if book.value(&self.scope, name) == value && book.is_own(&self.scope, name) {
            return Wish::Nothing;
        }
        book.set(&self.scope, name, value);
        Wish::Changed
    }

    pub fn up(&mut self) {
        self.held = None;
    }

    pub fn down(&mut self, book: &mut Book, text: &mut Text, x: f32, y: f32) -> Wish {
        let Some(hot) = self.at(x, y) else { return Wish::Nothing };
        let before = self.finish(book);
        let wish = self.press(book, text, hot, x, y);
        if matches!(wish, Wish::Nothing) { before } else { wish }
    }

    fn press(&mut self, book: &mut Book, text: &mut Text, hot: Hot, x: f32, y: f32) -> Wish {
        self.waits = None;
        match hot.clone() {
            Hot::Sheet => {}
            Hot::Close => return Wish::Close,
            Hot::Back => self.go(match self.page {
                Page::Fonts => Page::Of(0),
                Page::Schemes => Page::Of(1),
                page => page,
            }),
            Hot::Scope => return Wish::Scope,
            Hot::Go(page) => self.go(page),
            Hot::Slider(_) | Hot::Hue | Hot::Shade => {
                self.held = Some(hot.clone());
                return self.drag(book, &hot, x, y);
            }
            Hot::Switch(name) => {
                let on = book.value(&self.scope, name) == "yes";
                return self.set(book, name, if on { "no" } else { "yes" });
            }
            Hot::Choice(name) => return Wish::Choice(name),
            Hot::Usual(name) => {
                book.forget(&self.scope, name);
                self.picker = None;
                return Wish::Changed;
            }
            Hot::Colour(name) => {
                let is_open = self.picker.as_ref().is_some_and(|picker| picker.name == name);
                self.picker = (!is_open).then(|| {
                    let (hue, full, light) = to_hsv(self.color(&book.look(&self.scope), book, name));
                    Picker { name, hue, full, light }
                });
            }
            Hot::Font => self.go(Page::Fonts),
            Hot::Scheme => self.go(Page::Schemes),
            Hot::Picture => return Wish::Picture { folder: false },
            Hot::Folder => return Wish::Picture { folder: true },
            Hot::PickFont(i) => {
                let name = self.fonts.0.get(i).copied().unwrap_or_default();
                return self.set(book, "font", name);
            }
            Hot::PickScheme(i) => {
                let Some(name) = self.schemes(book).get(i).map(|scheme| scheme.name.clone()) else { return Wish::Nothing };
                let name = if i == 0 { LIKE_THE_SUITE.into() } else { name };
                // Single colours that were set would hide the new scheme.
                ["background", "letters", "selection", "cursor colour"].iter().chain(&COLOURS).for_each(|color| book.forget(&self.scope, color));
                book.set(&self.scope, "colours", &name);
                return Wish::Changed;
            }
            Hot::Wear(i) => {
                book.wear(&self.scope, READY[i].1.iter().copied());
                return Wish::Changed;
            }
            Hot::WearOwn(i) => {
                let Some((_, values)) = book.looks.get(i).cloned() else { return Wish::Nothing };
                book.wear(&self.scope, values.iter().map(|(name, value)| (name.as_str(), value.as_str())));
                return Wish::Changed;
            }
            Hot::DropOwn(i) => {
                book.looks.remove(i);
                return Wish::Changed;
            }
            Hot::WearOld => {
                let Some(old) = &self.old else { return Wish::Nothing };
                bring(book, old);
                return Wish::Changed;
            }
            Hot::Keep => self.typing = Some((What::Look, Input::new("My look", 7))),
            Hot::Key(i) => self.waits = Some(i),
            Hot::ShellMenu(i) => return Wish::ShellMenu(i),
            Hot::NewShell => {
                self.draft = Some(Draft::default());
                self.typing = Some((What::ShellName, Input::default()));
            }
            Hot::Words(name) => self.type_in(What::Setting(name), book.value(&self.scope, name).to_string(), text, &hot, x),
            Hot::Hex => {
                let value = self.picker.as_ref().map_or(String::new(), |picker| format!("{:06X}", hsv(picker.hue, picker.full, picker.light)));
                self.type_in(What::Hex, value, text, &hot, x);
            }
            Hot::Text(what) => {
                let value = self.draft.as_ref().map_or(String::new(), |draft| match what {
                    What::ShellName => draft.name.clone(),
                    What::ShellCommand => draft.command.clone(),
                    _ => draft.folder.clone(),
                });
                self.type_in(what, value, text, &hot, x);
            }
            Hot::Done => return self.keep_shell(book),
        }
        Wish::Nothing
    }

    fn type_in(&mut self, what: What, value: String, text: &mut Text, hot: &Hot, x: f32) {
        let mut input = Input::new(&value, value.len());
        input.click(text, PLAIN, self.area_of(hot).x + 10.0, x);
        self.typing = Some((what, input));
    }

    /// Takes over what was typed.
    fn finish(&mut self, book: &mut Book) -> Wish {
        let Some((what, input)) = self.typing.take() else { return Wish::Nothing };
        let value = input.text().trim().to_string();
        let mut draft = self.draft.as_mut();
        match what {
            What::Setting(name) => return self.set(book, name, &value),
            What::Hex => {
                if let (Some(color), Some(picker)) = (schemes::hex(&value), &mut self.picker) {
                    (picker.hue, picker.full, picker.light) = to_hsv(color);
                    let name = picker.name;
                    return self.set(book, name, &format!("{color:06X}"));
                }
            }
            What::Look if !value.is_empty() => {
                let name = value.replace(['[', ']'], "");
                let worn = book.worn(&self.scope);
                book.looks.retain(|(known, _)| *known != name);
                book.looks.push((name, worn));
                return Wish::Changed;
            }
            What::ShellName => _ = draft.as_mut().map(|draft| draft.name = value.replace(['[', ']'], "")),
            What::ShellCommand => _ = draft.as_mut().map(|draft| draft.command = value),
            What::ShellFolder => _ = draft.as_mut().map(|draft| draft.folder = value),
            _ => {}
        }
        Wish::Nothing
    }

    fn keep_shell(&mut self, book: &mut Book) -> Wish {
        let Some(draft) = self.draft.take() else { return Wish::Nothing };
        let name = draft.of.clone().unwrap_or(draft.name.clone());
        if name.is_empty() || draft.command.is_empty() {
            self.draft = Some(draft);
            return Wish::Nothing;
        }
        book.set(&name, "command", &draft.command);
        book.set(&name, "folder", &draft.folder);
        Wish::Changed
    }

    pub fn change_shell(&mut self, shell: &Shell) {
        self.draft = Some(Draft { of: Some(shell.name.clone()), name: shell.name.clone(), command: shell.command.clone(), folder: shell.folder.clone() });
        self.typing = None;
    }

    pub fn char(&mut self, book: &mut Book, c: char) -> Wish {
        if let Some((what, input)) = &mut self.typing {
            input.char(c);
            // A colour shows as soon as it is complete.
            if *what == What::Hex && input.text().len() == 6 {
                if let (Some(color), Some(picker)) = (schemes::hex(input.text()), &mut self.picker) {
                    (picker.hue, picker.full, picker.light) = to_hsv(color);
                    let name = picker.name;
                    return self.set(book, name, &format!("{color:06X}"));
                }
            }
        }
        Wish::Nothing
    }

    pub fn key(&mut self, book: &mut Book, pressed: Combo) -> Wish {
        if let Some(i) = self.waits {
            let name = ACTIONS[i].1;
            match pressed.key {
                VK_ESCAPE => {}
                VK_BACK | VK_DELETE if !pressed.ctrl && !pressed.alt => _ = book.keys.insert(name.into(), NONE.into()),
                _ => {
                    let Some(combo) = pressed.name().filter(|_| pressed.is_usable()) else { return Wish::Nothing };
                    // The same keys cannot do two things.
                    for (_, other, usual) in ACTIONS.iter().filter(|(_, other, _)| *other != name) {
                        if book.keys.get(*other).map_or(*usual, String::as_str).eq_ignore_ascii_case(&combo) {
                            book.keys.insert(other.to_string(), NONE.into());
                        }
                    }
                    if ACTIONS[i].2 == combo {
                        book.keys.remove(name);
                    } else {
                        book.keys.insert(name.into(), combo);
                    }
                }
            }
            self.waits = None;
            return Wish::Changed;
        }
        match pressed.key {
            VK_RETURN => {
                let what = self.typing.as_ref().map(|(what, _)| *what);
                let wish = self.finish(book);
                match what {
                    Some(What::ShellName) => self.typing = Some((What::ShellCommand, Input::default())),
                    Some(What::ShellCommand | What::ShellFolder) => return self.keep_shell(book),
                    _ => {}
                }
                return wish;
            }
            VK_ESCAPE => self.typing = None,
            key => {
                if let Some((_, input)) = &mut self.typing {
                    input.key(key.0);
                }
            }
        }
        Wish::Nothing
    }

    fn schemes(&self, book: &Book) -> Vec<Scheme> {
        let own = book.schemes.iter().chain(self.old.iter().flat_map(|old| &old.schemes).filter(|scheme| book.schemes.iter().all(|own| own.name != scheme.name))).cloned();
        let mut all = vec![Scheme { name: "Like the suite".into(), ..book.scheme(LIKE_THE_SUITE) }];
        all.extend(own.chain(schemes::known()));
        all
    }

    /// The scheme that was picked may be known only from Windows Terminal so far.
    pub fn bring_scheme(&self, book: &mut Book) {
        let name = book.value(&self.scope, "colours").to_string();
        let found = self.old.as_ref().and_then(|old| old.schemes.iter().find(|scheme| scheme.name == name));
        if let Some(scheme) = found.filter(|_| book.schemes.iter().all(|own| own.name != name)) {
            book.schemes.push(scheme.clone());
        }
    }

    /// The colour that a setting has in the end, also if the scheme decides.
    fn color(&self, look: &Look, book: &Book, name: &str) -> u32 {
        if let Some(own) = schemes::hex(book.value(&self.scope, name)) {
            return own;
        }
        match name {
            "background" => look.scheme.back,
            "letters" => look.scheme.text,
            "selection" => look.scheme.mark,
            "cursor colour" => look.scheme.cursor,
            "first colour" => look.scheme.colours[4],
            "second colour" => look.scheme.colours[5],
            "moving colour" => mix(look.scheme.back, look.scheme.text, 0.7),
            _ => COLOURS.iter().position(|known| *known == name).map_or(look.scheme.text, |i| look.scheme.colours[i]),
        }
    }
}

/// Takes over a setup from elsewhere, and keeps what it does not know.
pub fn bring(book: &mut Book, old: &Book) {
    let look: Vec<(&str, &str)> = old.general.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    book.wear("", look.into_iter());
    for (name, values) in &old.shells {
        values.iter().for_each(|(setting, value)| book.set(name, setting, value));
    }
    for scheme in &old.schemes {
        if book.schemes.iter().all(|own| own.name != scheme.name) {
            book.schemes.push(scheme.clone());
        }
    }
}

impl Panel {
    pub fn draw(&mut self, c: &mut Canvas, text: &mut Text, book: &Book, shells: &[Shell], area: Rect, dt: f32) -> bool {
        let mut moving = self.slide.step(dt, 0.34, 0.88);
        moving |= self.scroll.step(dt, self.most());
        self.hot.clear();
        if !self.is_seen() {
            return moving;
        }
        let card = Rect { x: area.x + (1.0 - self.slide.x) * (area.w + 24.0), ..area };
        self.area = card;
        c.shadow(card, 18.0, 28.0, theme::shadow(60));
        c.fill(card, 18.0, theme::page());
        c.stroke(card, 18.0, 1.0, theme::line());
        self.hot.push((card, Hot::Sheet));
        self.rail(c, text, card);

        let body = Rect::new(card.x + RAIL, card.y + TOP, card.w - RAIL, card.h - TOP);
        self.title(c, text, card);
        let inner = Rect::new(body.x + 4.0, body.y - self.scroll.x() + 4.0, body.w - EDGE - 4.0, 0.0);
        let before = self.hot.len();
        let mut end = inner.y;
        c.clipped(Rect { h: body.h - 1.0, ..body }, |c| {
            end = match self.page {
                Page::Looks => self.looks(c, text, book, inner, body),
                Page::Of(group) => {
                    let (end, more) = self.fields(c, text, book, GROUPS[group as usize], inner, body, dt);
                    moving |= more;
                    end
                }
                Page::Shells => self.shells(c, text, book, shells, inner),
                Page::Keys => self.keys(c, text, book, inner, body),
                Page::Fonts => self.font_list(c, text, book, inner, body),
                Page::Schemes => self.scheme_list(c, text, book, inner, body),
            };
        });
        // What is scrolled out of sight cannot be clicked.
        for (area, _) in &mut self.hot[before..] {
            let (top, bottom) = (area.y.max(body.y), area.bottom().min(body.bottom()));
            if self.held.is_none() {
                (area.y, area.h) = (top, (bottom - top).max(0.0));
            }
        }
        self.long = end - inner.y + 24.0;
        let most = self.most();
        if most > 0.0 {
            let room = body.h - 12.0;
            let long = (room * body.h / self.long).max(28.0);
            let at = (self.scroll.x() / most).clamp(0.0, 1.0);
            c.fill(Rect::new(card.right() - 8.0, body.y + (room - long) * at, 4.0, long), 2.0, theme::shade(34));
        }
        moving
    }

    fn rail(&mut self, c: &mut Canvas, text: &mut Text, card: Rect) {
        let page = match self.page {
            Page::Fonts => Page::Of(0),
            Page::Schemes => Page::Of(1),
            page => page,
        };
        let step = ((card.h - 24.0) / RAILS.len() as f32).min(42.0);
        for (i, (to, glyph, _)) in RAILS.iter().enumerate() {
            let area = Rect::around(card.x + RAIL / 2.0 + 1.0, card.y + 14.0 + step * (i as f32 + 0.5), 36.0, step.min(36.0));
            let (is_on, hot) = (page == *to, Hot::Go(*to));
            if is_on || self.over.as_ref() == Some(&hot) {
                c.fill(area, 10.0, if is_on { theme::tint(0.16) } else { theme::hover() });
            }
            text.draw(c, glyph, Style::icon(16.0), area.centre(), Align::Centre, if is_on { theme::accent() } else { theme::muted() });
            self.hot.push((area, hot));
        }
    }

    fn icon(&mut self, c: &mut Canvas, text: &mut Text, at: (f32, f32), glyph: &str, size: f32, hot: Hot) {
        let area = Rect::around(at.0, at.1, 28.0, 28.0);
        if self.over.as_ref() == Some(&hot) {
            c.fill(area, 9.0, theme::hover());
        }
        text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, theme::muted());
        self.hot.push((area, hot));
    }

    fn title(&mut self, c: &mut Canvas, text: &mut Text, card: Rect) {
        let y = card.y + 32.0;
        let mut x = card.x + RAIL + 4.0;
        let name = match self.page {
            Page::Fonts => "Fonts",
            Page::Schemes => "Colour schemes",
            page => RAILS.iter().find(|(known, ..)| *known == page).map_or("", |(.., name)| name),
        };
        if matches!(self.page, Page::Fonts | Page::Schemes) {
            self.icon(c, text, (x + 10.0, y), "\u{E72B}", 12.0, Hot::Back);
            x += 30.0;
        }
        let wide = text.draw(c, name, TITLE, (x, y - 0.5), Align::Left, theme::ink());
        self.icon(c, text, (card.right() - 28.0, y), "\u{E8BB}", 10.0, Hot::Close);
        if !matches!(self.page, Page::Shells | Page::Keys) {
            let label = if self.scope.is_empty() { "Every shell" } else { &self.scope }.to_string();
            let room = card.right() - 50.0 - (x + wide + 14.0);
            let label = text.fit(&label, SMALL, room - 34.0);
            let long = text.width(&label, SMALL) + 34.0;
            let area = Rect::new(card.right() - 48.0 - long, y - 13.0, long, 26.0);
            c.fill(area, 13.0, if !self.scope.is_empty() { theme::tint(0.16) } else if self.over == Some(Hot::Scope) { theme::press() } else { theme::hover() });
            let ink = if self.scope.is_empty() { theme::ink() } else { theme::accent() };
            text.draw(c, &label, SMALL, (area.x + 12.0, y - 0.5), Align::Left, ink);
            text.draw(c, "\u{E70D}", Style::icon(8.0), (area.right() - 14.0, y + 0.5), Align::Centre, ink);
            self.hot.push((area, Hot::Scope));
        }
    }

    fn head(&self, c: &mut Canvas, text: &mut Text, x: f32, y: f32, name: &str) {
        text.draw(c, name, HEAD, (x + 2.0, y + 14.0), Align::Left, theme::muted());
    }

    fn button(&mut self, c: &mut Canvas, text: &mut Text, area: Rect, label: &str, strong: bool, hot: Hot) {
        let over = self.over.as_ref() == Some(&hot);
        let back = if strong { theme::accent().fade(if over { 0.88 } else { 1.0 }) } else if over { theme::press() } else { theme::hover() };
        c.fill(area, 10.0, back);
        text.draw(c, label, BUTTON, (area.centre().0, area.centre().1 - 0.5), Align::Centre, if strong { theme::WHITE } else { theme::ink() });
        self.hot.push((area, hot));
    }

    /// A field for text; `what` says which one is being typed in.
    fn field(&mut self, c: &mut Canvas, text: &mut Text, area: Rect, value: &str, hint: &str, what: What, hot: Hot) {
        c.fill(area, 9.0, theme::side());
        let inner = Rect::new(area.x + 10.0, area.y, area.w - 20.0, area.h);
        let y = area.centre().1 - 0.5;
        match self.typing.as_ref().filter(|(typed, _)| *typed == what) {
            Some((_, input)) => {
                c.stroke(area, 9.0, 1.5, theme::accent());
                input.draw(c, text, PLAIN, inner, theme::ink());
                if input.is_empty() {
                    text.draw_fit(c, hint, PLAIN, (inner.x + 3.0, y), inner.w, theme::faint());
                }
            }
            None => {
                c.stroke(area, 9.0, 1.0, theme::line());
                let (shown, ink) = if value.is_empty() { (hint, theme::faint()) } else { (value, theme::ink()) };
                text.draw_fit(c, shown, PLAIN, (inner.x, y), inner.w, ink);
            }
        }
        self.hot.push((area, hot));
    }

    fn cards(&self, inner: Rect, i: usize, y: f32, high: f32) -> Rect {
        let wide = (inner.w - 10.0) / 2.0;
        Rect::new(inner.x + (i % 2) as f32 * (wide + 10.0), y + (i / 2) as f32 * (high + 10.0), wide, high)
    }

    fn looks(&mut self, c: &mut Canvas, text: &mut Text, book: &Book, inner: Rect, seen: Rect) -> f32 {
        const HIGH: f32 = 104.0;
        let worn = book.worn(&self.scope);
        let mut y = inner.y;
        if let Some(old) = self.old.as_ref().filter(|_| self.scope.is_empty()) {
            let look = old.look("");
            let card = Rect::new(inner.x, y, inner.w, 66.0);
            let picture = Rect::new(card.x + 6.0, card.y + 6.0, 96.0, 54.0);
            c.fill(card, 13.0, if self.over == Some(Hot::WearOld) { theme::raised() } else { theme::card() });
            c.stroke(card, 13.0, 1.0, theme::line());
            preview(c, text, picture, &look);
            text.draw(c, "Your Windows Terminal", HEAD, (picture.right() + 14.0, card.y + 24.0), Align::Left, theme::ink());
            text.draw_fit(c, "Brings its shells, fonts and colours", SMALL, (picture.right() + 14.0, card.y + 43.0), card.right() - picture.right() - 24.0, theme::muted());
            self.hot.push((card, Hot::WearOld));
            y = card.bottom() + 14.0;
        }
        for (i, (name, values)) in READY.iter().enumerate() {
            let card = self.cards(inner, i, y, HIGH);
            if card.bottom() < seen.y || card.y > seen.bottom() {
                continue;
            }
            let own: Values = values.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
            self.look_card(c, text, card, name, &own, worn == own, Hot::Wear(i), None);
        }
        y += READY.len().div_ceil(2) as f32 * (HIGH + 10.0) + 6.0;
        self.head(c, text, inner.x, y, "Yours");
        y += 32.0;
        for (i, (name, values)) in book.looks.iter().enumerate() {
            let card = self.cards(inner, i, y, HIGH);
            self.look_card(c, text, card, name, values, worn == *values, Hot::WearOwn(i), Some(Hot::DropOwn(i)));
        }
        y += book.looks.len().div_ceil(2) as f32 * (HIGH + 10.0);
        let area = Rect::new(inner.x, y, inner.w, 34.0);
        if matches!(self.typing, Some((What::Look, _))) {
            self.field(c, text, area, "", "Its name", What::Look, Hot::Sheet);
        } else {
            self.button(c, text, area, "Keep how it looks now", false, Hot::Keep);
        }
        area.bottom()
    }

    #[allow(clippy::too_many_arguments)]
    fn look_card(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, name: &str, values: &Values, is_on: bool, hot: Hot, drop: Option<Hot>) {
        let look = Book { general: values.clone(), ..Book::default() }.look("");
        let picture = Rect { h: card.h - 28.0, ..card };
        preview(c, text, picture, &look);
        let over = self.over.as_ref() == Some(&hot) || drop.is_some() && self.over == drop;
        if is_on || over {
            c.stroke(picture, 12.0, if is_on { 2.0 } else { 1.0 }, if is_on { theme::accent() } else { theme::faint() });
        }
        text.draw_fit(c, name, SMALL, (card.x + 4.0, picture.bottom() + 13.0), card.w - 28.0, if is_on { theme::accent() } else { theme::ink() });
        self.hot.push((card, hot));
        if let Some(drop) = drop.filter(|_| over) {
            self.icon(c, text, (card.right() - 12.0, picture.bottom() + 13.0), "\u{E74D}", 12.0, drop);
        }
    }

    fn scheme_list(&mut self, c: &mut Canvas, text: &mut Text, book: &Book, inner: Rect, seen: Rect) -> f32 {
        const HIGH: f32 = 104.0;
        let chosen = book.value(&self.scope, "colours").to_string();
        let all = self.schemes(book);
        let base = book.look(&self.scope);
        for (i, scheme) in all.iter().enumerate() {
            let card = self.cards(inner, i, inner.y, HIGH);
            if card.bottom() < seen.y || card.y > seen.bottom() {
                continue;
            }
            let is_on = if i == 0 { chosen == LIKE_THE_SUITE } else { chosen == scheme.name };
            let look = Look { scheme: scheme.clone(), behind: crate::look::Behind::Nothing, moving: None, ..base.clone() };
            let picture = Rect { h: card.h - 28.0, ..card };
            preview(c, text, picture, &look);
            if is_on || self.over == Some(Hot::PickScheme(i)) {
                c.stroke(picture, 12.0, if is_on { 2.0 } else { 1.0 }, if is_on { theme::accent() } else { theme::faint() });
            }
            text.draw_fit(c, &scheme.name, SMALL, (card.x + 4.0, picture.bottom() + 13.0), card.w - 8.0, if is_on { theme::accent() } else { theme::ink() });
            self.hot.push((card, Hot::PickScheme(i)));
        }
        inner.y + all.len().div_ceil(2) as f32 * (HIGH + 10.0)
    }

    fn font_list(&mut self, c: &mut Canvas, text: &mut Text, book: &Book, inner: Rect, seen: Rect) -> f32 {
        const HIGH: f32 = 44.0;
        let (all, even) = (self.fonts.0.clone(), self.fonts.1);
        let chosen = book.value(&self.scope, "font").to_string();
        let mut y = inner.y;
        for (i, name) in all.iter().enumerate() {
            if i == 0 || i == even {
                self.head(c, text, inner.x, y, if i == 0 { "Made for terminals" } else { "All others" });
                y += 30.0;
            }
            let row = Rect::new(inner.x, y, inner.w, HIGH - 4.0);
            y += HIGH;
            if row.bottom() < seen.y || row.y > seen.bottom() {
                continue;
            }
            let is_on = chosen == *name;
            if is_on || self.over == Some(Hot::PickFont(i)) {
                c.fill(row, 10.0, if is_on { theme::tint(0.14) } else { theme::hover() });
            }
            let ink = if is_on { theme::accent() } else { theme::ink() };
            c.clipped(row, |c| {
                let wide = text.draw_fit(c, name, Style::family(name, 15.0), (row.x + 12.0, row.centre().1), row.w - 24.0, ink);
                if wide < row.w - 130.0 {
                    text.draw(c, "0O 1lI {=>}", Style::family(name, 13.0), (row.right() - 12.0, row.centre().1), Align::Right, theme::muted());
                }
            });
            self.hot.push((row, Hot::PickFont(i)));
        }
        y
    }

    #[allow(clippy::too_many_arguments)]
    fn fields(&mut self, c: &mut Canvas, text: &mut Text, book: &Book, group: Group, inner: Rect, seen: Rect, dt: f32) -> (f32, bool) {
        let look = book.look(&self.scope);
        let mut y = inner.y;
        let mut moving = false;
        let rows: Vec<&'static Field> = FIELDS.iter().filter(|field| field.group == group && field.needs.is_none_or(|(of, with)| with.contains(&book.value(&self.scope, of)))).collect();
        for field in rows {
            let name = field.name;
            if name == "background" || name == "black" || name == "bright black" {
                self.head(c, text, inner.x, y + 4.0, match name {
                    "background" => "Single colours",
                    "black" => "The eight colours",
                    _ => "And brighter",
                });
                y += 34.0;
            }
            let value = book.value(&self.scope, name).to_string();
            let is_picked = self.picker.as_ref().is_some_and(|picker| picker.name == name);
            let is_slider = matches!(field.kind, Kind::Number(..));
            let is_field = matches!(field.kind, Kind::Words(_) | Kind::Picture);
            let line = if is_slider { 58.0 } else if is_field { 74.0 } else { 42.0 };
            let hint = note(name).map(|note| (note, text.rows(note, SMALL, inner.w - 28.0)));
            let more = hint.as_ref().map_or(0.0, |(_, rows)| rows.len() as f32 * 16.0 + 6.0) + if is_picked { 176.0 } else { 0.0 };
            let card = Rect::new(inner.x, y, inner.w, line + more);
            y = card.bottom() + 6.0;
            if card.bottom() < seen.y || card.y > seen.bottom() {
                continue;
            }
            c.fill(card, 12.0, theme::card());
            let middle = card.y + 21.0;
            let is_own = book.is_own(&self.scope, name);
            let label = text.draw(c, &upper(name), PLAIN, (card.x + 14.0, middle - 0.5), Align::Left, theme::ink());
            if is_own && !matches!(field.kind, Kind::Shell) {
                self.icon(c, text, (card.x + 14.0 + label + 15.0, middle), "\u{E7A7}", 10.0, Hot::Usual(name));
            }
            let right = card.right() - 14.0;
            match field.kind {
                Kind::Number(low, high, ..) => {
                    text.draw(c, &shown(field, &value), SMALL, (right, middle - 0.5), Align::Right, theme::muted());
                    let now: f32 = value.parse().unwrap_or(low);
                    let to = ((now - low) / (high - low)).clamp(0.0, 1.0);
                    let knob = self.knobs.entry(name).or_insert(Spring::at(to));
                    knob.to = to;
                    moving |= knob.step(dt, 0.16, 1.0);
                    let track = Rect::new(card.x + 14.0, card.y + 40.0, card.w - 28.0, 4.0);
                    let at = track.x + 8.0 + (track.w - 16.0) * knob.x;
                    c.fill(track, 2.0, theme::shade(26));
                    c.fill(Rect { w: at - track.x, ..track }, 2.0, theme::accent());
                    let side = if self.held == Some(Hot::Slider(name)) { 18.0 } else { 16.0 };
                    let round = Rect::around(at, track.y + 2.0, side, side);
                    c.shadow(round, side / 2.0, 5.0, theme::shadow(50));
                    c.fill(round, side / 2.0, theme::WHITE);
                    self.hot.push((Rect::new(track.x, track.y - 9.0, track.w, 22.0), Hot::Slider(name)));
                }
                Kind::Switch => {
                    let to = (value == "yes") as u8 as f32;
                    let knob = self.knobs.entry(name).or_insert(Spring::at(to));
                    knob.to = to;
                    moving |= knob.step(dt, 0.24, 0.85);
                    let area = Rect::new(right - 38.0, middle - 11.0, 38.0, 22.0);
                    c.fill(area, 11.0, theme::shade(40));
                    c.fill(area, 11.0, theme::accent().fade(knob.x));
                    let round = Rect::around(area.x + 11.0 + knob.x * 16.0, middle, 18.0, 18.0);
                    c.fill(round, 9.0, theme::WHITE);
                    self.hot.push((Rect { h: line, ..card }, Hot::Switch(name)));
                }
                Kind::Choice(_) | Kind::Shell | Kind::Font | Kind::Scheme => {
                    let hot = match field.kind {
                        Kind::Font => Hot::Font,
                        Kind::Scheme => Hot::Scheme,
                        _ => Hot::Choice(name),
                    };
                    let label = if value.is_empty() { "The first one".into() } else { upper(&value) };
                    let opens_page = matches!(field.kind, Kind::Font | Kind::Scheme);
                    let label = text.fit(&label, PLAIN, card.w * 0.55);
                    let wide = text.width(&label, PLAIN) + 32.0;
                    let area = Rect::new(card.right() - 8.0 - wide, middle - 14.0, wide, 28.0);
                    if self.over.as_ref() == Some(&hot) {
                        c.fill(area, 9.0, theme::hover());
                    }
                    text.draw(c, &label, PLAIN, (area.x + 9.0, middle - 0.5), Align::Left, theme::muted());
                    text.draw(c, if opens_page { "\u{E76C}" } else { "\u{E70D}" }, Style::icon(8.0), (area.right() - 12.0, middle + 0.5), Align::Centre, theme::muted());
                    self.hot.push((Rect { h: line, ..card }, hot));
                }
                Kind::Colour => {
                    let color = self.color(&look, book, name);
                    text.draw(c, &format!("{color:06X}"), SMALL, (right - 34.0, middle - 0.5), Align::Right, if is_own { theme::ink() } else { theme::faint() });
                    let round = Rect::around(right - 12.0, middle, 24.0, 24.0);
                    c.fill(round, 8.0, rgb(color));
                    c.stroke(round, 8.0, 1.0, theme::shade(50));
                    self.hot.push((Rect::new(right - 90.0, card.y, 104.0, line), Hot::Colour(name)));
                    if is_picked {
                        self.picker(c, text, Rect::new(card.x + 14.0, card.y + line, card.w - 28.0, 164.0));
                    }
                }
                Kind::Words(hint) => self.field(c, text, Rect::new(card.x + 10.0, card.y + 36.0, card.w - 20.0, 30.0), &value, hint, What::Setting(name), Hot::Words(name)),
                Kind::Picture => {
                    let file = std::path::Path::new(&value).file_name().map_or("Nothing yet".into(), |name| name.to_string_lossy().into_owned());
                    text.draw_fit(c, &file, SMALL, (card.x + 90.0, middle - 0.5), card.w - 104.0, theme::muted());
                    let half = (card.w - 26.0) / 2.0;
                    let area = Rect::new(card.x + 10.0, card.y + 38.0, half, 28.0);
                    self.button(c, text, area, "Choose a picture", false, Hot::Picture);
                    self.button(c, text, Rect { x: area.right() + 6.0, ..area }, "A folder", false, Hot::Folder);
                }
            }
            if let Some((note, starts)) = hint {
                let top = card.y + line + if is_picked { 176.0 } else { 0.0 } + if is_slider { 4.0 } else { 0.0 };
                for (i, start) in starts.iter().enumerate() {
                    let end = starts.get(i + 1).map_or(note.len(), |end| *end as usize);
                    text.draw(c, note[*start as usize..end].trim_end(), SMALL, (card.x + 14.0, top + i as f32 * 16.0), Align::Left, theme::muted());
                }
            }
        }
        (y, moving)
    }

    fn picker(&mut self, c: &mut Canvas, text: &mut Text, area: Rect) {
        let Some(picker) = &self.picker else { return };
        let (hue, full, light) = (picker.hue, picker.full, picker.light);
        let shades = Rect { h: 92.0, ..area };
        c.clipped(shades, |c| {
            let real = c.grow(shades);
            let (wide, high) = (real.w as i32, real.h as i32);
            let px: Vec<u32> = (0..wide * high).map(|i| 0xFF00_0000 | hsv(hue, (i % wide) as f32 / wide as f32, 1.0 - (i / wide) as f32 / high as f32)).collect();
            c.pixels_over(&px, wide, real.x as i32, real.y as i32, 1.0);
        });
        c.stroke(shades, 0.0, 1.0, theme::line());
        let spot = Rect::around(shades.x + shades.w * full, shades.y + shades.h * (1.0 - light), 14.0, 14.0);
        c.stroke(spot, 7.0, 3.0, theme::WHITE);
        c.stroke(spot.inset(-1.0), 8.0, 1.0, kit::rgba(0, 120));
        self.hot.push((shades, Hot::Shade));

        let rainbow = Rect::new(area.x, shades.bottom() + 12.0, area.w, 14.0);
        c.lines(rainbow, |x| (rainbow.y, rainbow.h, rgb(hsv(x / rainbow.w, 1.0, 1.0))));
        let knob = Rect::around(rainbow.x + rainbow.w * hue, rainbow.centre().1, 8.0, 20.0);
        c.shadow(knob, 4.0, 4.0, theme::shadow(70));
        c.fill(knob, 4.0, theme::WHITE);
        self.hot.push((rainbow.inset(-4.0), Hot::Hue));

        let color = hsv(hue, full, light);
        let field = Rect::new(area.x, rainbow.bottom() + 12.0, area.w, 28.0);
        self.field(c, text, field, &format!("{color:06X}"), "FF7A1A", What::Hex, Hot::Hex);
    }

    fn shells(&mut self, c: &mut Canvas, text: &mut Text, book: &Book, shells: &[Shell], inner: Rect) -> f32 {
        let mut y = inner.y;
        let first = crate::shells::usual(book, shells);
        for (i, shell) in shells.iter().enumerate() {
            let card = Rect::new(inner.x, y, inner.w, 56.0);
            y = card.bottom() + 6.0;
            c.fill(card, 12.0, if self.over == Some(Hot::ShellMenu(i)) { theme::raised() } else { theme::card() });
            let look = book.look(&shell.name);
            let mark = Rect::new(card.x + 10.0, card.y + 11.0, 34.0, 34.0);
            c.fill(mark, 9.0, rgb(look.scheme.back));
            c.stroke(mark, 9.0, 1.0, theme::line());
            text.draw(c, "\u{E756}", Style::icon(14.0), mark.centre(), Align::Centre, rgb(look.scheme.text));
            let wide = text.draw_fit(c, &shell.name, HEAD, (mark.right() + 12.0, card.y + 20.0), card.w - 130.0, theme::ink());
            if i == first {
                text.draw(c, "Opens first", SMALL, (mark.right() + 22.0 + wide, card.y + 20.0), Align::Left, theme::accent());
            }
            text.draw_fit(c, &shell.command, SMALL, (mark.right() + 12.0, card.y + 38.0), card.w - 100.0, theme::muted());
            text.draw(c, "\u{E712}", Style::icon(14.0), (card.right() - 20.0, card.centre().1), Align::Centre, theme::muted());
            self.hot.push((card, Hot::ShellMenu(i)));
        }
        y += 6.0;
        let Some(draft) = &self.draft else {
            let area = Rect::new(inner.x, y, inner.w, 34.0);
            self.button(c, text, area, "Add a shell", false, Hot::NewShell);
            return area.bottom();
        };
        let (name, command, folder, is_new) = (draft.name.clone(), draft.command.clone(), draft.folder.clone(), draft.of.is_none());
        let card = Rect::new(inner.x, y, inner.w, if is_new { 160.0 } else { 146.0 });
        c.fill(card, 12.0, theme::card());
        let mut row = Rect::new(card.x + 10.0, card.y + 10.0, card.w - 20.0, 30.0);
        if is_new {
            self.field(c, text, row, &name, "Name", What::ShellName, Hot::Text(What::ShellName));
            row.y += 36.0;
        } else {
            text.draw_fit(c, &name, HEAD, (row.x + 4.0, row.y + 10.0), row.w, theme::ink());
            row.y += 26.0;
        }
        self.field(c, text, row, &command, "Command, like C:\\Tools\\nu.exe", What::ShellCommand, Hot::Text(What::ShellCommand));
        row.y += 36.0;
        self.field(c, text, row, &folder, "Folder to start in", What::ShellFolder, Hot::Text(What::ShellFolder));
        row.y += 38.0;
        self.button(c, text, row, "Done", true, Hot::Done);
        card.bottom()
    }

    fn keys(&mut self, c: &mut Canvas, text: &mut Text, book: &Book, inner: Rect, seen: Rect) -> f32 {
        let mut y = inner.y;
        for (i, (_, name, usual)) in ACTIONS.iter().enumerate() {
            let card = Rect::new(inner.x, y, inner.w, 38.0);
            y = card.bottom() + 5.0;
            if card.bottom() < seen.y || card.y > seen.bottom() {
                continue;
            }
            let middle = card.centre().1;
            let waits = self.waits == Some(i);
            c.fill(card, 11.0, if self.over == Some(Hot::Key(i)) { theme::raised() } else { theme::card() });
            text.draw(c, &upper(name), PLAIN, (card.x + 14.0, middle - 0.5), Align::Left, theme::ink());
            let own = book.keys.get(*name).map(String::as_str);
            let label = if waits { "Press the keys" } else { own.unwrap_or(usual) };
            let label = if label == NONE { "Nothing".to_string() } else { label.replace('+', " + ") };
            let wide = text.width(&label, SMALL) + 18.0;
            let area = Rect::new(card.right() - 8.0 - wide, middle - 12.0, wide, 24.0);
            c.fill(area, 7.0, if waits { theme::accent() } else { theme::hover() });
            text.draw(c, &label, SMALL, (area.centre().0, middle - 0.5), Align::Centre, if waits { theme::WHITE } else if own.is_some() { theme::accent() } else { theme::muted() });
            self.hot.push((card, Hot::Key(i)));
        }
        let hint = "Click one and press its new keys. Backspace leaves it without any.";
        text.draw_fit(c, hint, SMALL, (inner.x + 4.0, y + 12.0), inner.w, theme::muted());
        y + 24.0
    }
}

/// A little terminal that shows how a look would be.
fn preview(c: &mut Canvas, text: &mut Text, area: Rect, look: &Look) {
    let scheme = &look.scheme;
    let fade = look.solid.max(0.35);
    c.fill(area, 12.0, theme::shade(18));
    match &look.behind {
        crate::look::Behind::Gradient { from, to, strength, .. } => {
            // Rounded at the ends only, and in strips between them.
            let color = |part: f32| rgb(mix(scheme.back, mix(*from, *to, part), *strength));
            c.fill(Rect { w: 26.0, ..area }, 12.0, color(0.0));
            c.fill(Rect { x: area.right() - 26.0, w: 26.0, ..area }, 12.0, color(1.0));
            let steps = 24;
            let wide = (area.w - 24.0) / steps as f32;
            (0..steps).for_each(|i| c.fill(Rect::new((area.x + 12.0 + i as f32 * wide).floor(), area.y, wide.ceil() + 1.0, area.h), 0.0, color((i as f32 + 0.5) / steps as f32)));
        }
        _ => c.fill(area, 12.0, rgb(scheme.back).fade(fade)),
    }
    c.stroke(area, 12.0, 1.0, theme::line());
    if let Some(moving) = &look.moving {
        for i in 0..14 {
            let (x, y) = ((i as f32 * 0.618).fract(), (i as f32 * 0.377 + 0.13).fract());
            let side = if moving.what == "rain" { (1.0, 9.0) } else { (2.5 + (i % 3) as f32, 2.5 + (i % 3) as f32) };
            c.fill(Rect::around(area.x + 8.0 + x * (area.w - 16.0), area.y + 8.0 + y * (area.h - 16.0), side.0, side.1), 3.0, rgb(moving.color).fade(0.7));
        }
    }
    let small = area.h < 60.0;
    let style = Style::family(kit::text::fixed_font(), if small { 8.0 } else { 9.5 });
    let step = if small { 12.0 } else { 14.0 };
    let ink = |i: usize| rgb(scheme.colours[i]);
    let lines: [&[(&str, kit::Color)]; 4] = [
        &[("~ ", ink(4)), ("$ ", ink(2)), ("ls", rgb(scheme.text))],
        &[("src ", ink(12)), ("run", ink(10)), (" a.txt", rgb(scheme.text))],
        &[("ok ", ink(2)), ("warn ", ink(3)), ("error", ink(1))],
        &[("~ ", ink(4)), ("$ ", ink(2))],
    ];
    c.clipped(area, |c| {
        for (i, parts) in lines.iter().take(if small { 3 } else { 4 }).enumerate() {
            let (mut x, y) = (area.x + 11.0, area.y + 13.0 + i as f32 * step + if small { 2.0 } else { 4.0 });
            for (word, color) in *parts {
                x += text.draw(c, word, style, (x, y), Align::Left, *color);
            }
            if i == 3 {
                let cursor = match look.cursor {
                    "bar" => Rect::new(x, y - 5.0, 1.5, 10.0),
                    "underline" => Rect::new(x, y + 4.0, 5.5, 1.5),
                    _ => Rect::new(x, y - 5.0, 5.5, 10.0),
                };
                c.fill(cursor, 0.5, rgb(scheme.cursor));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_picker() {
        for color in [0xFF7A1A, 0x000000, 0xFFFFFF, 0x123456, 0x00FF00, 0x8080FF, 0xFF00FF, 0x7F7F7F] {
            let (hue, full, light) = to_hsv(color);
            assert_eq!(hsv(hue, full, light), color, "{color:06X}");
        }
    }

    #[test]
    fn every_page_draws_and_every_button_does_something() {
        let mut text = Text::new();
        let mut c = Canvas::new(500, 700);
        let mut book = Book::default();
        let shells = vec![Shell { name: "A".into(), command: "a.exe".into(), folder: String::new() }];
        let area = Rect::new(80.0, 10.0, WIDE, 680.0);
        let mut panel = Panel::default();
        panel.show();
        panel.slide.jump(1.0);
        for behind in ["nothing", "picture", "gradient"] {
            book.set("", "behind", behind);
            for page in RAILS.iter().map(|(page, ..)| *page).chain([Page::Fonts, Page::Schemes]) {
                for scope in ["", "A"] {
                    panel.scope = scope.into();
                    panel.go(page);
                    (0..3).for_each(|_| _ = panel.draw(&mut c, &mut text, &book, &shells, area, 0.1));
                    for (area, hot) in panel.hot.clone() {
                        if area.h < 2.0 || matches!(hot, Hot::Go(_)) {
                            continue;
                        }
                        let (x, y) = area.centre();
                        panel.moved(&mut book, x, y);
                        panel.down(&mut book, &mut text, x, y);
                        panel.char(&mut book, 'a');
                        panel.up();
                        panel.go(page);
                        panel.draw(&mut c, &mut text, &book, &shells, Rect::new(80.0, 10.0, WIDE, 680.0), 0.1);
                    }
                }
            }
        }
        assert_eq!(Book::parse(&book.text()), book);
    }

    #[test]
    fn keys_are_only_given_once() {
        let (mut panel, mut book) = (Panel { open: true, ..Default::default() }, Book::default());
        let find = ACTIONS.iter().position(|(_, name, _)| *name == "find").unwrap();
        panel.waits = Some(find);
        assert!(matches!(panel.key(&mut book, Combo::parse("A").unwrap()), Wish::Nothing) && panel.listens(), "a letter alone is text");
        assert!(matches!(panel.key(&mut book, Combo::parse("Ctrl+Shift+C").unwrap()), Wish::Changed));
        assert_eq!((book.keys["find"].as_str(), book.keys["copy"].as_str()), ("Ctrl+Shift+C", NONE));
        panel.waits = Some(find);
        panel.key(&mut book, Combo::parse("Ctrl+Shift+F").unwrap());
        assert!(!book.keys.contains_key("find"));
    }
}
