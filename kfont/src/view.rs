//! The window: a line of text in many sizes, every letter there usually is, and what the file says about itself.

use kit::dots::{self, Dots};
use kit::fonts::{self, Borrowed, Face, Installed};
use kit::motion::Scroll;
use kit::window::{key_down, Pointer};
use kit::{theme, Align, Button, Canvas, Color, Event, Hit, Input, Rect, Spring, Style, Text, Win};
use std::collections::HashMap;
use std::path::PathBuf;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 80;
const HEADER: f32 = 48.0;
const EDGE: f32 = 20.0;
const FIELD: f32 = 42.0;
const SMALL: Style = Style::ui(12.5, 450);
const STRONG: Style = Style::ui(13.5, 600);
const SAMPLE: &str = "The quick brown fox jumps over the lazy dog";
const LETTERS: [&str; 4] = ["ABCDEFGHIJKLMNOPQRSTUVWXYZ", "abcdefghijklmnopqrstuvwxyz", "1234567890", ".,:;!?'\"()[]{}&@#%+-*/=\u{20AC}$\u{A3}"];
const SIZES: [f32; 8] = [12.0, 16.0, 20.0, 26.0, 34.0, 46.0, 60.0, 80.0];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Maximise,
    Minimise,
    Sample,
    Install,
    Remove,
    Face(usize),
}

pub struct View {
    file: PathBuf,
    /// The font, the name it is drawn with, and which of its styles is shown.
    font: Option<(Borrowed, &'static str)>,
    /// The sizes of a font whose letters are dots, if it is one of those.
    dots: Vec<Dots>,
    face: usize,
    installed: Installed,
    problem: Option<String>,
    sample: Input,
    scroll: Scroll,
    most: f32,
    maximised: bool,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    text: Text,
}

impl View {
    pub fn new(file: PathBuf) -> Self {
        let mut text = Text::new();
        let font = Borrowed::from(&file).ok().map(|font| {
            let family = text.borrow(&font);
            (font, family)
        });
        let faces = font.as_ref().map_or(&[][..], |(font, _)| &font.faces);
        // The plain one is what a font is known by.
        let face = faces.iter().position(|face| face.weight == 400 && !face.is_slanted).unwrap_or(0);
        Self {
            installed: fonts::installed(&file),
            dots: if font.is_none() { dots::read(&file) } else { Vec::new() },
            file,
            font,
            face,
            problem: None,
            sample: Input::new(SAMPLE, SAMPLE.len()),
            scroll: Scroll::default(),
            most: 0.0,
            maximised: false,
            over: None,
            held: None,
            hot: Vec::new(),
            glow: HashMap::new(),
            text,
        }
    }

    pub fn title(&self) -> String {
        let small = || self.dots.first().map(|font| font.name.clone());
        self.font.as_ref().map(|(font, _)| font.name()).or_else(small).unwrap_or("Font".into())
    }

    fn style(&self, size: f32) -> Style {
        let Some((font, family)) = &self.font else { return Style::ui(size, 400) };
        Style::of(family, &font.faces[self.face], size)
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => return win.ask_to_close(),
            Hot::Maximise => win.command(if self.maximised { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Install => self.problem = fonts::install(&self.file).err().map(|error| format!("Could not install it: {error}")),
            Hot::Remove => self.problem = fonts::remove(&self.file).err().map(|error| format!("Could not remove it while programs use it: {error}")),
            Hot::Face(at) => self.face = at,
            Hot::Sample => {}
        }
        self.installed = fonts::installed(&self.file);
    }

    fn sample_area(&self) -> Option<Rect> {
        self.hot.iter().find(|(_, hot)| *hot == Hot::Sample).map(|(area, _)| *area)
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
                if let Some(area) = self.sample_area().filter(|_| self.held == Some(Hot::Sample)) {
                    self.sample.click(&mut self.text, STRONG, area.x + 14.0, x);
                }
            }
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                    if hot == Hot::Close {
                        return;
                    }
                }
            }
            Event::Wheel(by) => self.scroll.wheel(-by * 90.0, self.most),
            Event::Key(key) => match VIRTUAL_KEY(key) {
                VK_ESCAPE => return win.ask_to_close(),
                VK_W if key_down(VK_CONTROL) => return win.ask_to_close(),
                VK_RETURN if self.installed == Installed::No && (self.font.is_some() || !self.dots.is_empty()) => self.press(win, Hot::Install),
                VK_UP => self.scroll.wheel(-60.0, self.most),
                VK_DOWN => self.scroll.wheel(60.0, self.most),
                _ => _ = self.sample.key(key),
            },
            Event::Char(c) if !c.is_control() && self.sample.text().len() < 200 => self.sample.char(c),
            Event::Resized => self.maximised = win.maximised(),
            Event::Close => return kit::window::quit(),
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

    fn pointer(&self) -> Pointer {
        if self.over == Some(Hot::Sample) { Pointer::Text } else { Pointer::Arrow }
    }

    fn least(&self) -> (i32, i32) {
        (480, 360)
    }
}

/// How it looks.
impl View {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        for hot in [self.over, self.held].into_iter().flatten() {
            self.glow.entry(hot).or_default();
        }
        let (over, mut moving) = (self.over, self.scroll.step(dt, self.most));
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
        let small = || self.dots.first().map(|font| (Vec::new(), fonts::About { rights: font.rights.clone(), ..Default::default() }));
        let Some((faces, about)) = self.font.as_ref().map(|(font, _)| (font.faces.clone(), font.about.clone())).or_else(small) else {
            self.text.draw(c, "This font cannot be read", Style::ui(16.0, 600), (w / 2.0, h / 2.0), Align::Centre, theme::ink());
            return moving;
        };
        self.text.draw_fit(c, &self.title(), Style::ui(15.0, 600), (EDGE, y), w - 260.0, theme::ink());
        self.draw_button(c, w - 134.0, y);
        let field = Rect::new(EDGE, HEADER, w - 2.0 * EDGE, FIELD);
        c.fill(field, 12.0, theme::card());
        self.hot.push((field, Hot::Sample));
        self.sample.draw(c, &mut self.text, STRONG, Rect { x: field.x + 14.0, w: field.w - 28.0, ..field }, theme::ink());
        let mut top = field.bottom() + 10.0;
        if faces.len() > 1 {
            top = self.draw_faces(c, Rect::new(EDGE, top, w - 2.0 * EDGE, 0.0), &faces) + 8.0;
        }
        if let Some(problem) = self.problem.clone() {
            self.text.draw_fit(c, &problem, SMALL, (EDGE, top + 9.0), w - 2.0 * EDGE, theme::danger());
            top += 24.0;
        }
        let sheet = Rect::new(EDGE, top, w - 2.0 * EDGE, h - top - EDGE);
        c.fill(sheet, 16.0, theme::card());
        let inner = Rect::new(sheet.x + 22.0, sheet.y + 6.0, sheet.w - 44.0, sheet.h - 12.0);
        c.clipped(inner, |c| self.draw_letters(c, inner, &about));
        moving || self.scroll.is_past(self.most)
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held == Some(hot) && self.over == Some(hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow.get(&hot).map_or(0.0, |glow| glow.x)));
        self.hot.push((area, hot));
    }

    /// Installs it or takes it away; the font of the whole PC is not touched from here.
    fn draw_button(&mut self, c: &mut Canvas, right: f32, y: f32) {
        let (name, hot) = match self.installed {
            Installed::No => ("Install", Hot::Install),
            Installed::Here => ("Remove", Hot::Remove),
            Installed::Everywhere => {
                self.text.draw(c, "Installed", SMALL, (right, y), Align::Right, theme::muted());
                return;
            }
        };
        let wide = self.text.width(name, STRONG) + 34.0;
        let pill = Rect::new(right - wide, y - 16.0, wide, 32.0);
        let is_main = hot == Hot::Install;
        c.fill(pill, 16.0, if is_main { theme::accent() } else { theme::card() });
        self.hover(c, pill, 16.0, hot);
        self.text.draw(c, name, STRONG, pill.centre(), Align::Centre, if is_main { theme::WHITE } else { theme::ink() });
    }

    /// The styles, in as many lines as they need. Returns where they end.
    fn draw_faces(&mut self, c: &mut Canvas, area: Rect, faces: &[Face]) -> f32 {
        let (mut x, mut y) = (area.x, area.y);
        for (i, face) in faces.iter().enumerate() {
            let wide = self.text.width(&face.name, SMALL) + 26.0;
            if x + wide > area.right() && x > area.x {
                (x, y) = (area.x, y + 34.0);
            }
            let pill = Rect::new(x, y, wide, 28.0);
            c.fill(pill, 14.0, if i == self.face { theme::tint(0.22) } else { theme::card() });
            self.hover(c, pill, 14.0, Hot::Face(i));
            self.text.draw(c, &face.name, SMALL, pill.centre(), Align::Centre, if i == self.face { theme::ink() } else { theme::muted() });
            x += wide + 6.0;
        }
        y + 28.0
    }

    /// Every letter there is in the middle size, and the text in each. Returns where they end.
    fn draw_dots(&mut self, c: &mut Canvas, area: Rect, mut y: f32) -> f32 {
        let scale = c.scale;
        let zoom = scale.round().max(1.0) as usize;
        let real = zoom as f32 / scale;
        let draw = |c: &mut Canvas, font: &Dots, letters: &[u8], x: f32, y: f32| {
            let (mask, wide) = font.row(letters, zoom);
            let ink = 0xFF00_0000 | theme::ink().rgb;
            let pixels: Vec<u32> = mask.iter().map(|dot| if *dot == 0 { 0 } else { ink }).collect();
            c.pixels_over(&pixels, wide as i32, (x * scale).round() as i32, (y * scale).round() as i32, 1.0);
        };
        let main = &self.dots[self.dots.len() / 2];
        let all: Vec<u8> = (main.first.max(33)..=main.last).collect();
        let mut rest = &all[..];
        while !rest.is_empty() {
            let mut wide = 0;
            let count = rest.iter().take_while(|letter| {
                wide += main.width(&[**letter]);
                wide as f32 * real <= area.w
            });
            let count = count.count().max(1);
            draw(c, main, &rest[..count], area.x, y);
            rest = &rest[count..];
            y += main.h as f32 * real + 6.0;
        }
        y += 8.0;
        let sample = if self.sample.is_empty() { SAMPLE } else { self.sample.text() };
        let letters: Vec<u8> = sample.chars().map(|letter| u8::try_from(letter).unwrap_or(b'?')).collect();
        // The sizes in points of some are not to be believed.
        let is_told = self.dots.is_sorted_by_key(|font| font.points);
        for font in &self.dots {
            c.fill(Rect::new(area.x, y, area.w, 1.0), 0.0, theme::line());
            let tall = font.h as f32 * real + 16.0;
            self.text.draw(c, &if is_told { font.points as usize } else { font.h }.to_string(), Style::ui(11.0, 500), (area.x, y + tall / 2.0), Align::Left, theme::faint());
            draw(c, font, &letters, area.x + 34.0, y + 8.0);
            y += tall;
        }
        y
    }

    /// Returns where they end.
    fn draw_outlines(&mut self, c: &mut Canvas, area: Rect, mut y: f32) -> f32 {
        let faint: Color = theme::faint();
        for line in LETTERS {
            let style = self.style(24.0);
            for part in self.text.in_lines(line, style, area.w, usize::MAX) {
                self.text.draw(c, &part, style, (area.x, y + 20.0), Align::Left, theme::ink());
                y += 40.0;
            }
        }
        y += 8.0;
        let sample = if self.sample.is_empty() { SAMPLE.to_string() } else { self.sample.text().to_string() };
        for size in SIZES {
            c.fill(Rect::new(area.x, y, area.w, 1.0), 0.0, theme::line());
            let tall = size * 1.5 + 14.0;
            self.text.draw(c, &format!("{size:.0}"), Style::ui(11.0, 500), (area.x, y + tall / 2.0), Align::Left, faint);
            // What is too long for the window runs out of it, as its size is what counts.
            self.text.draw(c, &sample, self.style(size), (area.x + 34.0, y + tall / 2.0), Align::Left, theme::ink());
            y += tall;
        }
        y
    }

    fn draw_letters(&mut self, c: &mut Canvas, area: Rect, about: &fonts::About) {
        let y = area.y + 8.0 - self.scroll.x();
        let mut y = if self.dots.is_empty() { self.draw_outlines(c, area, y) } else { self.draw_dots(c, area, y) };
        c.fill(Rect::new(area.x, y, area.w, 1.0), 0.0, theme::line());
        y += 10.0;
        for (name, words) in [("Version", &about.version), ("Made by", &about.maker), ("Rights", &about.rights)] {
            if words.trim().is_empty() {
                continue;
            }
            self.text.draw(c, name, SMALL, (area.x, y + 11.0), Align::Left, theme::muted());
            for part in self.text.in_lines(words.trim(), SMALL, area.w - 74.0, usize::MAX) {
                self.text.draw(c, &part, SMALL, (area.x + 74.0, y + 11.0), Align::Left, theme::ink());
                y += 21.0;
            }
        }
        self.most = (y + self.scroll.x() + 12.0 - area.bottom()).max(0.0);
    }
}

/// How it looks, for checks.
pub fn picture(file: PathBuf, w: i32, h: i32, scale: f32) -> Canvas {
    let mut view = View::new(file);
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    view.draw(&mut canvas, 1.0);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fonts() -> Vec<PathBuf> {
        if let Some(windows) = std::env::var_os("windir") {
            return vec![PathBuf::from(windows).join("Fonts")];
        }
        let inside = |folder: PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
        inside("/usr/share/fonts/truetype".into()).collect()
    }

    #[test]
    fn every_font_of_the_system_can_be_shown() {
        let all = fonts().into_iter().flat_map(|folder| std::fs::read_dir(folder).unwrap().flatten()).map(|entry| entry.path());
        let all: Vec<PathBuf> = all.filter(|path| path.extension().is_some_and(|ending| ending == "ttf" || ending == "ttc")).take(40).collect();
        assert!(all.len() > 10);
        for file in all {
            let view = View::new(file.clone());
            assert!(view.font.is_some() && !view.title().is_empty(), "{}", file.display());
            picture(file, 480, 360, 1.0);
        }
    }

    #[test]
    fn what_is_no_font_says_so() {
        let view = View::new(std::env::current_exe().unwrap());
        assert!(view.font.is_none() && view.dots.is_empty() && view.title() == "Font");
        picture("C:/not there.ttf".into(), 480, 360, 1.0);
    }
}
