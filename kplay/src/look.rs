//! How the window looks. Over a film the graphics card paints most of it, and everything else lies on sheets above.

use crate::files::{is_far, is_film};
use crate::native::{self, Sheet};
use crate::queue::Again;
use crate::view::{clock, Hot, Page, Player};
use kit::canvas::Sprite;
use kit::theme::{self, Look};
use kit::{rgb, rgba, shelf, Align, Canvas, Icon, Rect, Style, Win};
use std::path::{Path, PathBuf};

pub const HEADER: f32 = 50.0;
/// Room for the time and the buttons below.
pub const LOW: f32 = 100.0;
/// The list beside what is played, and one line of it.
const SIDE: f32 = 320.0;
pub const ROW: f32 = 54.0;
/// A song among all of them, and what stands above their columns.
const LINE: f32 = 44.0;
const HEADS: f32 = 34.0;
const EDGE: f32 = 20.0;
const GAP: f32 = 14.0;
/// What stands under the picture of a film.
const CAPTION: f32 = 34.0;
/// The shadow over a film, above.
const TOP: f32 = 84.0;

const STRONG: Style = Style::ui(13.5, 600);
const PLAIN: Style = Style::ui(12.5, 400);
const NAME: Style = Style::ui(13.0, 500);

const OVER_FILM: Look = Look { is_dark: true, colours: None };

/// The sheets over a film.
pub struct Layers {
    top: Sheet,
    low: Sheet,
    words: Sheet,
    note: Sheet,
    /// Where the film was put, in real pixels.
    film: Option<(i32, i32, i32, i32)>,
}

impl Layers {
    fn new(win: Win) -> windows::core::Result<Self> {
        Ok(Self { words: Sheet::new(win)?, top: Sheet::new(win)?, low: Sheet::new(win)?, note: Sheet::new(win)?, film: None })
    }

    fn hide(&self) {
        [&self.top, &self.low, &self.words, &self.note].into_iter().for_each(Sheet::hide);
    }
}

/// How many films stand beside each other in a window of this width.
pub fn across(w: f32) -> usize {
    const WIDE: f32 = 226.0;
    ((w - EDGE * 2.0 + GAP) / (WIDE + GAP)).round().max(1.0) as usize
}

/// How large the picture of one is.
fn tile(w: f32) -> (f32, f32) {
    let across = across(w) as f32;
    let wide = (w - EDGE * 2.0 - GAP * (across - 1.0)) / across;
    (wide, (wide * 9.0 / 16.0).round())
}

/// Where one of all songs or films begins and ends, counted from the top of the list.
pub fn span(page: Page, at: usize, w: f32) -> (f32, f32) {
    if page == Page::Films {
        let step = tile(w).1 + CAPTION + GAP;
        let top = (at / across(w)) as f32 * step;
        return (top, top + step + 6.0);
    }
    let top = HEADS + at as f32 * LINE;
    (if at == 0 { 0.0 } else { top }, top + LINE + 6.0)
}

fn frame_name(path: &Path) -> String {
    format!("{}{}", shelf::FRAME, path.display())
}

/// The picture that lies in the folder of an album.
fn cover_beside(song: &Path) -> Option<PathBuf> {
    let folder = song.parent()?;
    ["cover", "folder", "front", "album"].iter().flat_map(|name| ["jpg", "png", "jpeg"].map(|kind| folder.join(format!("{name}.{kind}")))).find(|path| path.is_file())
}

/// The colours of a picture as a few soft spots.
const SPOTS: usize = 6;

fn wash(cover: &Sprite) -> Vec<u32> {
    let part = |at: usize| at * cover.size / SPOTS..((at + 1) * cover.size / SPOTS).max(at * cover.size / SPOTS + 1);
    (0..SPOTS * SPOTS).map(|spot| {
        let (mut sum, mut count) = ([0u32; 3], 0);
        for y in part(spot / SPOTS) {
            for pixel in cover.px[y * cover.size..][part(spot % SPOTS)].iter().filter(|pixel| **pixel >> 24 > 200) {
                (0..3).for_each(|i| sum[i] += pixel >> (i * 8) & 255);
                count += 1;
            }
        }
        if count == 0 { 0 } else { sum.iter().enumerate().fold(0xFF << 24, |all, (i, sum)| all | sum / count << (i * 8)) }
    }).collect()
}

impl Player {
    fn has_side(&self, w: f32) -> bool {
        self.taste.list && self.full.is_none() && self.page == Page::Now && w >= SIDE + 340.0
    }

    /// Room for the film, or for the cover.
    fn stage(&self, w: f32, h: f32) -> Rect {
        let wide = if self.has_side(w) { w - SIDE } else { w };
        if self.shows_film() { Rect::new(0.0, 0.0, wide, h) } else { Rect::new(0.0, HEADER, wide, (h - HEADER - LOW).max(1.0)) }
    }

    /// Everything that is not on a film.
    pub fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        self.hot.clear();
        let shows_film = self.shows_film();
        c.clear(if shows_film { rgb(0) } else { theme::sheet() });
        self.shade.to = if self.awake || !shows_film { 1.0 } else { 0.0 };
        let mut moving = self.shade.step(dt, if self.awake { 0.16 } else { 0.4 }, 1.0) | self.frames.collect() | self.covers.collect();
        match self.page {
            Page::Now => {
                let stage = self.stage(w, h);
                if !shows_film {
                    self.draw_song(c, w, h, stage);
                    self.header(c, w);
                    self.controls(c, Rect::new(0.0, h - LOW, stage.w, LOW));
                }
                if self.has_side(w) {
                    moving |= self.draw_list(c, Rect::new(w - SIDE, 0.0, SIDE, h), dt);
                }
            }
            page => {
                let low = if self.now.is_some() { LOW } else { 0.0 };
                let room = Rect::new(0.0, HEADER, w, h - HEADER - low);
                moving |= if page == Page::Films { self.draw_films(c, room, dt) } else { self.draw_songs(c, room, dt) };
                self.header_of_all(c, w);
                if low > 0.0 {
                    c.fill(Rect::new(0.0, h - low, w, low), 0.0, theme::sheet());
                    c.fill(Rect::new(0.0, h - low, w, 1.0), 0.0, theme::line());
                    self.hot.push((Rect::new(0.0, h - low, w, low), Hot::Nothing));
                    self.controls(c, Rect::new(0.0, h - low, w, low));
                }
            }
        }
        if !shows_film && !self.note.is_empty() {
            let (wide, y) = (self.text.width(&self.note, PLAIN) + 32.0, h - LOW - 30.0);
            self.draw_note(c, Rect::around(w / 2.0, y, wide, 34.0));
        }
        moving | self.frames.is_waiting() | self.covers.is_waiting()
    }

    /// Puts the film where it belongs, and what lies on it.
    pub fn lay(&mut self, win: Win, c: &mut Canvas) {
        let (w, h) = (c.w as f32, c.h as f32);
        let film = self.shows_film().then(|| self.stage(w, h));
        if film.is_none() && self.layers.is_none() {
            return;
        }
        let Some(mut layers) = self.layers.take().or_else(|| Layers::new(win).ok()) else { return };
        let real = film.map(|area| c.grow(area)).map(|area| (area.x as i32, area.y as i32, area.w as i32, area.h as i32));
        if real != layers.film {
            layers.film = real;
            self.engine.iter_mut().for_each(|engine| engine.place(real));
        }
        match film {
            Some(film) => {
                self.engine.iter().for_each(|engine| engine.paint(c));
                theme::wearing(&OVER_FILM, || self.cover_film(c, &layers, film));
            }
            None => layers.hide(),
        }
        self.layers = Some(layers);
    }

    fn cover_film(&mut self, c: &mut Canvas, layers: &Layers, film: Rect) {
        let scale = c.scale;
        let real = |x: f32, y: f32| ((x * scale).round() as i32, (y * scale).round() as i32);
        let shade = self.shade.x.clamp(0.0, 1.0);
        if shade > 0.01 {
            let mut top = Canvas::new(film.w as i32, TOP as i32);
            top.clear(rgba(0, 0));
            self.top_of_film(&mut top, film.w);
            layers.top.show(c, &top, (0, 0), shade);
            let mut low = Canvas::new(film.w as i32, (LOW + 40.0) as i32);
            low.clear(rgba(0, 0));
            self.low_of_film(&mut low, film);
            layers.low.show(c, &low, real(0.0, film.h - LOW - 40.0), shade);
        } else {
            layers.top.hide();
            layers.low.hide();
        }
        let said = self.now.as_ref().map(|now| now.said.clone()).unwrap_or_default();
        if said.is_empty() {
            layers.words.hide();
        } else {
            let sheet = self.spoken(&said, film);
            let y = film.h - 26.0 - sheet.h as f32 - shade * (LOW - 14.0);
            layers.words.show(c, &sheet, real((film.w - sheet.w as f32) / 2.0, y), 1.0);
        }
        if self.note.is_empty() {
            layers.note.hide();
        } else {
            let wide = self.text.width(&self.note, PLAIN).ceil() + 32.0;
            let mut sheet = Canvas::new(wide as i32, 34);
            sheet.clear(rgba(0, 0));
            self.draw_note(&mut sheet, Rect::new(0.0, 0.0, wide, 34.0));
            layers.note.show(c, &sheet, real((film.w - wide) / 2.0, HEADER + 12.0), 1.0);
        }
    }

    fn top_of_film(&mut self, c: &mut Canvas, w: f32) {
        shadow(c, w, TOP, |part| (1.0 - part) * (1.0 - part) * 175.0);
        if self.full.is_none() {
            self.header(c, w);
        }
    }

    fn low_of_film(&mut self, c: &mut Canvas, film: Rect) {
        let tall = LOW + 40.0;
        shadow(c, film.w, tall, |part| part.powf(1.4) * 205.0);
        let from = self.hot.len();
        self.controls(c, Rect::new(0.0, tall - LOW, film.w, LOW));
        // What is drawn here counts from the top of its sheet, but the mouse from that of the window.
        self.hot[from..].iter_mut().for_each(|(area, _)| area.y += film.h - tall);
    }

    fn spoken(&mut self, said: &str, film: Rect) -> Canvas {
        let size = (film.h * 0.045).clamp(16.0, 52.0).round();
        let style = Style::ui(size, 600);
        let room = film.w - 60.0;
        let mut rows: Vec<String> = Vec::new();
        for line in said.lines() {
            let starts = self.text.rows(line, style, room);
            let ends = starts.iter().skip(1).map(|at| *at as usize).chain([line.len()]);
            rows.extend(starts.iter().zip(ends).map(|(from, to)| line[*from as usize..to].trim().to_string()));
        }
        let high = (size * 1.36).round();
        let wide = rows.iter().map(|row| self.text.width(row, style)).fold(0.0, f32::max).ceil() + 32.0;
        let mut sheet = Canvas::new(wide as i32, (high * rows.len() as f32) as i32 + 12);
        sheet.clear(rgba(0, 0));
        sheet.fill(Rect::new(0.0, 0.0, wide, high * rows.len() as f32 + 12.0), 10.0, rgba(0, 110));
        for (i, row) in rows.iter().enumerate() {
            self.text.draw(&mut sheet, row, style, (wide / 2.0, 6.0 + high * (i as f32 + 0.5)), Align::Centre, theme::WHITE);
        }
        sheet
    }

    fn draw_note(&mut self, c: &mut Canvas, area: Rect) {
        c.fill(area, 17.0, rgba(0x101012, 225));
        self.text.draw(c, &self.note, PLAIN, (area.centre().0, area.centre().1 - 0.5), Align::Centre, theme::WHITE);
    }

    // ---- buttons ----

    fn icon_button(&mut self, c: &mut Canvas, (x, y): (f32, f32), glyph: &str, size: f32, hot: Hot, lit: bool) {
        let area = Rect::around(x, y, 32.0, 32.0);
        if self.over == Some(hot) {
            c.fill(area, 9.0, theme::hover());
        }
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, if lit { theme::accent() } else { theme::ink() });
        self.hot.push((area, hot));
    }

    fn window_buttons(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0;
        self.icon_button(c, (w - 28.0, y), "\u{E8BB}", 10.5, Hot::Close, false);
        self.icon_button(c, (w - 62.0, y), if self.maximised { "\u{E923}" } else { "\u{E922}" }, 10.5, Hot::Maximise, false);
        self.icon_button(c, (w - 96.0, y), "\u{E921}", 10.5, Hot::Minimise, false);
    }

    /// `w` is how far it may reach. The buttons of the window stand over the list if there is one.
    fn header(&mut self, c: &mut Canvas, w: f32) {
        let mut left = EDGE;
        if self.from_all {
            self.icon_button(c, (26.0, HEADER / 2.0), "\u{E72B}", 13.0, Hot::All, false);
            left = 52.0;
        }
        let mut right = w - 12.0;
        let is_over_list = self.has_side(if self.shows_film() { w + SIDE } else { w });
        if !is_over_list {
            self.window_buttons(c, w);
            right = w - 130.0;
        } else if !self.shows_film() {
            right = w - SIDE - 12.0;
        }
        let title = match &self.now {
            Some(now) if self.shows_film() => self.tags_of(&now.path).title,
            _ => "Player".into(),
        };
        let title = self.text.fit(&title, STRONG, (right - left).max(20.0));
        self.text.draw(c, &title, STRONG, (left, HEADER / 2.0 - 0.5), Align::Left, theme::ink());
    }

    /// The time, and below it everything that plays, stops and changes.
    fn controls(&mut self, c: &mut Canvas, area: Rect) {
        let (time_y, y, middle) = (area.y + 20.0, area.y + 62.0, area.centre().0);
        self.time(c, area, time_y);
        let plays = self.moment().2;
        let button = Rect::around(middle, y, 46.0, 46.0);
        let is_over = self.over == Some(Hot::Play);
        c.fill(button, 23.0, if is_over { theme::accent().towards(theme::WHITE, 0.14) } else { theme::accent() });
        let (glyph, off) = if plays { ("\u{E769}", 0.0) } else { ("\u{E768}", 1.5) };
        self.text.draw(c, glyph, Style::icon(18.0), (middle + off, y), Align::Centre, theme::WHITE);
        self.hot.push((button, Hot::Play));
        self.icon_button(c, (middle - 52.0, y), "\u{E892}", 15.0, Hot::Back, false);
        self.icon_button(c, (middle + 52.0, y), "\u{E893}", 15.0, Hot::Next, false);
        if self.is_film() {
            self.icon_button(c, (middle - 92.0, y), "\u{ED3C}", 17.0, Hot::Earlier, false);
            self.icon_button(c, (middle + 92.0, y), "\u{ED3D}", 17.0, Hot::Later, false);
        } else {
            self.icon_button(c, (middle - 92.0, y), "\u{E8B1}", 14.5, Hot::Mix, self.taste.mixes);
            let glyph = if self.taste.again == Again::One { "\u{E8ED}" } else { "\u{E8EE}" };
            self.icon_button(c, (middle + 92.0, y), glyph, 14.5, Hot::Again, self.taste.again != Again::Never);
        }
        let is_now = self.page == Page::Now;
        let mut x = area.right() - 28.0;
        if is_now {
            let glyph = if self.full.is_some() { "\u{E73F}" } else { "\u{E740}" };
            self.icon_button(c, (x, y), glyph, 14.0, Hot::Full, false);
            x -= 36.0;
            if self.full.is_none() && c.w as f32 + SIDE >= SIDE + 340.0 {
                self.icon_button(c, (x, y), "\u{E90B}", 15.0, Hot::List, self.taste.list);
                x -= 36.0;
            }
        }
        self.icon_button(c, (x, y), "\u{E712}", 14.5, Hot::More, false);
        x -= 36.0;
        if self.is_film() && x > middle + 130.0 {
            let is_on = self.has_words();
            self.icon_button(c, (x, y), "\u{E7F0}", 15.0, Hot::Words, is_on);
            x -= 36.0;
        }
        if self.speed != 1.0 && x > middle + 140.0 {
            let words = format!("{}×", self.speed);
            let wide = self.text.width(&words, PLAIN) + 16.0;
            let spot = Rect::new(x + 16.0 - wide, y - 13.0, wide, 26.0);
            c.fill(spot, 8.0, if self.over == Some(Hot::Speed) { theme::press() } else { theme::hover() });
            self.text.draw(c, &words, PLAIN, (spot.centre().0, y - 0.5), Align::Centre, theme::ink());
            self.hot.push((spot, Hot::Speed));
        }
        if is_now {
            self.volume(c, 28.0, y, middle - 124.0);
        } else {
            let right = area.right() - 100.0;
            self.volume(c, (right - 100.0).max(middle + 130.0), y, right + 20.0);
            self.draw_short(c, Rect::new(EDGE, y - 22.0, middle - 130.0 - EDGE, 44.0));
        }
    }

    fn volume(&mut self, c: &mut Canvas, x: f32, y: f32, end: f32) {
        let volume = if self.is_mute { 0.0 } else { self.taste.volume };
        let glyph = match volume {
            _ if self.is_mute => "\u{E74F}",
            ..0.02 => "\u{E992}",
            ..0.34 => "\u{E993}",
            ..0.67 => "\u{E994}",
            _ => "\u{E995}",
        };
        self.icon_button(c, (x, y), glyph, 15.0, Hot::Mute, false);
        let area = Rect::new(x + 14.0, y - 12.0, 104.0, 24.0);
        if area.right() <= end {
            self.slider(c, area, volume, Hot::Volume);
        }
    }

    fn slider(&mut self, c: &mut Canvas, area: Rect, part: f32, hot: Hot) {
        let is_held = self.over == Some(hot) || self.pulls.is_some_and(|(pulled, _)| pulled == hot);
        let (left, long, y) = (area.x + 8.0, area.w - 16.0, area.centre().1);
        let thick = if is_held && hot == Hot::Seek { 6.0 } else { 4.0 };
        c.fill(Rect::new(left, y - thick / 2.0, long, thick), thick / 2.0, theme::shade(if self.shows_film() { 90 } else { 40 }));
        c.fill(Rect::new(left, y - thick / 2.0, (long * part).max(thick), thick), thick / 2.0, theme::accent());
        let knob = if is_held { 14.0 } else { 0.0 };
        if knob > 0.0 {
            c.fill(Rect::around(left + long * part, y, knob, knob), knob / 2.0, theme::pick(theme::accent(), theme::WHITE));
        }
        self.hot.push((area, hot));
    }

    fn time(&mut self, c: &mut Canvas, area: Rect, y: f32) {
        const WIDE: f32 = 58.0;
        let (at, length, _) = self.moment();
        let bar = Rect::new(area.x + EDGE + WIDE - 8.0, y - 12.0, (area.w - (EDGE + WIDE) * 2.0 + 16.0).max(20.0), 24.0);
        let colour = theme::ink().fade(if self.page == Page::Now { 0.86 } else { 0.62 });
        self.text.draw(c, &clock(at), PLAIN, (area.x + EDGE, y), Align::Left, colour);
        if length.is_zero() {
            let is_live = self.now.as_ref().is_some_and(|now| now.is_open && is_far(&now.path));
            self.text.draw(c, if is_live { "Live" } else { "" }, PLAIN, (area.right() - EDGE, y), Align::Right, colour);
            return;
        }
        self.text.draw(c, &clock(length), PLAIN, (area.right() - EDGE, y), Align::Right, colour);
        self.slider(c, bar, (at.as_secs_f32() / length.as_secs_f32()).clamp(0.0, 1.0), Hot::Seek);
        if self.over == Some(Hot::Seek) {
            let part = ((self.mouse.0 - bar.x - 8.0) / (bar.w - 16.0)).clamp(0.0, 1.0);
            let words = clock(length.mul_f32(part));
            let wide = self.text.width(&words, PLAIN) + 16.0;
            let x = (bar.x + 8.0 + (bar.w - 16.0) * part).clamp(area.x + wide / 2.0 + 4.0, area.right() - wide / 2.0 - 4.0);
            let tip = Rect::around(x, y - 26.0, wide, 24.0);
            c.fill(tip, 8.0, rgba(0x101012, 235));
            self.text.draw(c, &words, PLAIN, (x, tip.centre().1 - 0.5), Align::Centre, theme::WHITE);
        }
    }

    // ---- what is played ----

    /// The picture for a song, at this size at least.
    fn cover_name(&mut self, path: &Path) -> Option<String> {
        let own = frame_name(path);
        match self.covers.get(&own) {
            Icon::Missing => cover_beside(path).map(|path| frame_name(&path)),
            _ => Some(own),
        }
    }

    fn draw_cover(&mut self, c: &mut Canvas, path: &Path, frame: Rect, radius: f32) {
        if let Some(name) = self.cover_name(path) {
            match self.covers.get(&name) {
                Icon::Ready(cover) => return c.cover(cover, frame, radius, 1.0),
                Icon::Coming => return c.fill(frame, radius, theme::side()),
                Icon::Missing => {}
            }
        }
        c.fill(frame, radius, theme::raised());
        self.text.draw(c, "\u{EC4F}", Style::icon((frame.w * 0.3).min(72.0)), frame.centre(), Align::Centre, theme::faint());
    }

    fn draw_song(&mut self, c: &mut Canvas, w: f32, h: f32, stage: Rect) {
        let Some(path) = self.now.as_ref().map(|now| now.path.clone()).filter(|_| self.problem.is_none()) else {
            let (x, y) = stage.centre();
            self.text.draw(c, "\u{E783}", Style::icon(40.0), (x, y - 26.0), Align::Centre, theme::faint());
            let words = self.text.fit(self.problem.unwrap_or("Nothing is open"), PLAIN, stage.w - 40.0);
            self.text.draw(c, &words, PLAIN, (x, y + 22.0), Align::Centre, theme::muted());
            return;
        };
        if self.is_film() {
            return;
        }
        self.wash_with(&path);
        if let Some((_, spots)) = &self.wash {
            c.stretched(spots, SPOTS as i32, Rect::around(w / 2.0, h / 2.0, w.max(h), w.max(h)), if theme::is_dark() { 0.27 } else { 0.24 });
        }
        let tags = self.tags_of(&path);
        let about = [&*tags.artist, &*tags.album].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("  ·  ");
        let side = (stage.h - 112.0).min(stage.w - 80.0).clamp(80.0, 440.0).round();
        let (x, _) = stage.centre();
        let top = stage.y + ((stage.h - side - 84.0) / 2.0).max(4.0).round();
        let frame = Rect::new((x - side / 2.0).round(), top, side, side);
        c.shadow(Rect { y: frame.y + 8.0, ..frame }, 16.0, 26.0, rgba(0, 70));
        self.draw_cover(c, &path, frame, 16.0);
        let big = Style::ui(21.0, 650);
        let title = self.text.fit(&tags.title, big, stage.w - 60.0);
        self.text.draw(c, &title, big, (x, frame.bottom() + 34.0), Align::Centre, theme::ink());
        let about = self.text.fit(&about, Style::ui(14.0, 400), stage.w - 60.0);
        self.text.draw(c, &about, Style::ui(14.0, 400), (x, frame.bottom() + 62.0), Align::Centre, theme::ink().fade(0.72));
    }

    /// Takes the colours of the cover once it is there.
    fn wash_with(&mut self, path: &Path) {
        if self.wash.as_ref().is_some_and(|(of, _)| of == path) {
            return;
        }
        self.wash = None;
        let Some(name) = self.cover_name(path) else { return };
        if let Icon::Ready(cover) = self.covers.get(&name) {
            self.wash = Some((path.to_path_buf(), wash(cover)));
        }
    }

    /// What is played, while one looks through all songs.
    fn draw_short(&mut self, c: &mut Canvas, area: Rect) {
        let Some(path) = self.now.as_ref().map(|now| now.path.clone()).filter(|_| area.w > 90.0) else { return };
        let tags = self.tags_of(&path);
        self.draw_cover(c, &path, Rect::new(area.x, area.y, 44.0, 44.0), 7.0);
        let (left, room) = (area.x + 56.0, area.w - 56.0);
        let colour = if self.over == Some(Hot::Now) { theme::accent() } else { theme::ink() };
        let (y, below) = (area.centre().1, if tags.artist.is_empty() { 0.0 } else { 9.0 });
        self.text.draw_fit(c, &tags.title, NAME, (left, y - below), room, colour);
        self.text.draw_fit(c, &tags.artist, PLAIN, (left, y + 9.5), room, theme::muted());
        self.hot.push((area, Hot::Now));
    }

    fn draw_list(&mut self, c: &mut Canvas, area: Rect, dt: f32) -> bool {
        c.fill(area, 0.0, theme::side());
        let (top, room) = (area.y + HEADER, area.h - HEADER);
        self.side_most = (self.queue.len() as f32 * ROW + 12.0 - room).max(0.0);
        let moving = self.side_scroll.step(dt, self.side_most);
        let from = self.side_scroll.x();
        let seen = (from / ROW).max(0.0) as usize..(((from + room) / ROW).ceil().max(0.0) as usize).min(self.queue.len());
        let near: Vec<String> = self.queue.list.files[seen.start.saturating_sub(12).min(seen.end)..seen.end].iter().map(|path| frame_name(path)).collect();
        self.frames.keep(&near);
        for at in seen {
            let path = self.queue.list.files[at].clone();
            let row = Rect::new(area.x + 8.0, top + at as f32 * ROW - from, area.w - 16.0, ROW - 4.0);
            let is_now = at == self.queue.list.at;
            if is_now || self.over == Some(Hot::Entry(at)) {
                c.fill(row, 10.0, if is_now { theme::press() } else { theme::hover() });
            }
            let y = row.centre().1;
            let tags = self.tags_of(&path);
            let mut left = row.x + 12.0;
            if is_film(&path) {
                self.draw_frame(c, &path, Rect::new(row.x + 7.0, y - 18.0, 64.0, 36.0), 6.0);
                left = row.x + 82.0;
            }
            let time = if tags.length.is_zero() { String::new() } else { clock(tags.length) };
            self.text.draw(c, &time, PLAIN, (row.right() - 12.0, y), Align::Right, theme::muted());
            let wide = row.right() - left - self.text.width(&time, PLAIN) - 26.0;
            let below = if tags.artist.is_empty() || is_film(&path) { 0.0 } else { 9.0 };
            self.text.draw_fit(c, &tags.title, NAME, (left, y - below), wide, if is_now { theme::accent() } else { theme::ink() });
            if below > 0.0 {
                self.text.draw_fit(c, &tags.artist, PLAIN, (left, y + 9.5), wide, theme::muted());
            }
            self.hot.push((row, Hot::Entry(at)));
        }
        let head = Rect::new(area.x, area.y, area.w, HEADER);
        c.fill(head, 0.0, theme::side());
        self.hot.push((head, Hot::Head));
        let count = self.queue.len();
        self.text.draw(c, &format!("{} of {count}", self.queue.list.at + 1), PLAIN, (area.x + 20.0, HEADER / 2.0), Align::Left, theme::muted());
        self.window_buttons(c, area.right());
        moving
    }

    fn draw_frame(&mut self, c: &mut Canvas, path: &Path, frame: Rect, radius: f32) {
        c.fill(frame, radius, theme::raised());
        match self.frames.get(&frame_name(path)) {
            Icon::Ready(picture) => c.cover(picture, frame, radius, 1.0),
            Icon::Coming => {}
            Icon::Missing => _ = self.text.draw(c, "\u{E8B2}", Style::icon((frame.h * 0.3).min(26.0)), frame.centre(), Align::Centre, theme::faint()),
        }
    }

    // ---- all songs and films ----

    fn header_of_all(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0;
        let head = Rect::new(0.0, 0.0, w, HEADER);
        c.fill(head, 0.0, theme::sheet());
        self.hot.push((head, Hot::Head));
        self.window_buttons(c, w);
        self.icon_button(c, (w - 146.0, y), "\u{E838}", 14.5, Hot::Open, false);
        let mut x = 14.0;
        for (name, page, hot) in [("Music", Page::Songs, Hot::Songs), ("Films", Page::Films, Hot::Films)] {
            let wide = self.text.width(name, STRONG) + 24.0;
            let area = Rect::new(x, y - 15.0, wide, 30.0);
            let is_on = self.page == page;
            if is_on || self.over == Some(hot) {
                c.fill(area, 10.0, if is_on { theme::press() } else { theme::hover() });
            }
            self.text.draw(c, name, STRONG, (area.centre().0, y - 0.5), Align::Centre, if is_on { theme::ink() } else { theme::muted() });
            self.hot.push((area, hot));
            x += wide + 6.0;
        }
        let wide = (w - 172.0 - x - 16.0).min(260.0);
        if wide < 90.0 {
            return;
        }
        let field = Rect::new(w - 172.0 - wide, y - 15.0, wide, 30.0);
        c.fill(field, 10.0, theme::hover());
        self.text.draw(c, "\u{E721}", Style::icon(12.0), (field.x + 17.0, y), Align::Centre, theme::muted());
        let inside = Rect::new(field.x + 32.0, field.y, field.w - 42.0, field.h);
        if self.search.is_empty() {
            self.text.draw(c, "Search", PLAIN, (inside.x, y - 0.5), Align::Left, theme::muted());
        } else {
            self.search.draw(c, &mut self.text, PLAIN, inside, theme::ink());
        }
        self.hot.push((field, Hot::Search));
    }

    fn draw_empty(&mut self, c: &mut Canvas, room: Rect) {
        let words = match (self.has_gathered, self.search.is_empty(), self.page) {
            (false, ..) => return,
            (_, false, _) => "Nothing fits that",
            (.., Page::Films) => "There is nothing in your Videos folder yet",
            _ => "There is nothing in your Music folder yet",
        };
        let (x, y) = room.centre();
        self.text.draw(c, if self.page == Page::Films { "\u{E8B2}" } else { "\u{EC4F}" }, Style::icon(40.0), (x, y - 26.0), Align::Centre, theme::faint());
        self.text.draw(c, words, PLAIN, (x, y + 22.0), Align::Centre, theme::muted());
    }

    fn draw_songs(&mut self, c: &mut Canvas, room: Rect, dt: f32) -> bool {
        let count = self.shown.len();
        if count == 0 {
            self.draw_empty(c, room);
            return false;
        }
        let total = HEADS + count as f32 * LINE + 10.0;
        self.most = (total - room.h).max(0.0);
        let moving = self.scroll.step(dt, self.most);
        let top = self.scroll.x();
        let inner = Rect::new(EDGE - 8.0, room.y, room.w - EDGE * 2.0 + 16.0, room.h);
        let is_wide = room.w > 700.0;
        let space = inner.w - 24.0 - 60.0;
        let columns = if is_wide { [0.42, 0.29, 0.29] } else { [0.6, 0.4, 0.0] }.map(|part| part * space);
        let mut x = inner.x + 12.0;
        for (name, wide) in ["Title", "Artist", "Album"].into_iter().zip(columns).filter(|(_, wide)| *wide > 0.0) {
            self.text.draw(c, name, PLAIN, (x, room.y + HEADS / 2.0 - top), Align::Left, theme::muted());
            x += wide;
        }
        let playing = self.now.as_ref().map(|now| now.path.clone());
        let first = ((top - HEADS) / LINE).max(0.0) as usize;
        let last = (((top + room.h - HEADS) / LINE).ceil().max(0.0) as usize).min(count);
        for at in first..last {
            let path = self.shown[at].clone();
            let row = Rect::new(inner.x, room.y + HEADS + at as f32 * LINE - top, inner.w, LINE - 2.0);
            if self.over == Some(Hot::Tile(at)) || self.choice == at {
                c.fill(row, 10.0, if self.choice == at { theme::press() } else { theme::hover() });
            }
            let (y, tags, is_now) = (row.centre().1, self.tags_of(&path), playing.as_ref() == Some(&path));
            let mut x = row.x + 12.0;
            for (i, (text, wide)) in [&tags.title, &tags.artist, &tags.album].into_iter().zip(columns).enumerate().filter(|(_, (_, wide))| *wide > 0.0) {
                let colour = if i > 0 { theme::muted() } else if is_now { theme::accent() } else { theme::ink() };
                self.text.draw_fit(c, text, if i == 0 { NAME } else { PLAIN }, (x, y), wide - 16.0, colour);
                x += wide;
            }
            if !tags.length.is_zero() {
                self.text.draw(c, &clock(tags.length), PLAIN, (row.right() - 12.0, y), Align::Right, theme::muted());
            }
            self.hot.push((row, Hot::Tile(at)));
        }
        self.draw_rail(c, room, total);
        moving
    }

    fn draw_films(&mut self, c: &mut Canvas, room: Rect, dt: f32) -> bool {
        let count = self.shown.len();
        if count == 0 {
            self.draw_empty(c, room);
            return false;
        }
        let (across, (wide, high)) = (across(room.w), tile(room.w));
        let step = high + CAPTION + GAP;
        let total = count.div_ceil(across) as f32 * step + 14.0;
        self.most = (total - room.h).max(0.0);
        let moving = self.scroll.step(dt, self.most);
        let top = self.scroll.x() - 6.0;
        let first = (top / step).max(0.0) as usize * across;
        let last = (((top + room.h) / step).ceil().max(0.0) as usize * across).min(count);
        let near: Vec<String> = self.shown[first.saturating_sub(across * 3).min(last)..(last + across * 3).min(count)].iter().map(|path| frame_name(path)).collect();
        self.frames.keep(&near);
        for at in first..last {
            let path = self.shown[at].clone();
            let frame = Rect::new(EDGE + (at % across) as f32 * (wide + GAP), room.y + (at / across) as f32 * step - top, wide, high);
            self.draw_frame(c, &path, frame, 10.0);
            let tags = self.tags_of(&path);
            let is_over = self.over == Some(Hot::Tile(at));
            if is_over {
                let (x, y) = frame.centre();
                c.fill(Rect::around(x, y, 44.0, 44.0), 22.0, rgba(0x101012, 190));
                self.text.draw(c, "\u{E768}", Style::icon(17.0), (x + 1.5, y), Align::Centre, theme::WHITE);
            }
            if self.choice == at {
                c.stroke(frame, 10.0, 2.5, theme::accent());
            }
            if !tags.length.is_zero() {
                let time = clock(tags.length);
                let long = self.text.width(&time, PLAIN) + 12.0;
                let spot = Rect::new(frame.right() - long - 6.0, frame.bottom() - 26.0, long, 20.0);
                c.fill(spot, 6.0, rgba(0x101012, 200));
                self.text.draw(c, &time, PLAIN, (spot.centre().0, spot.centre().1 - 0.5), Align::Centre, theme::WHITE);
            }
            self.text.draw_fit(c, &tags.title, NAME, (frame.x + 2.0, frame.bottom() + CAPTION / 2.0), wide - 4.0, theme::ink());
            self.hot.push((Rect { h: high + CAPTION, ..frame }, Hot::Tile(at)));
        }
        self.draw_rail(c, room, total);
        moving
    }

    fn draw_rail(&mut self, c: &mut Canvas, room: Rect, total: f32) {
        if self.most <= 0.0 {
            return;
        }
        let long = (room.h * room.h / total).max(36.0);
        let way = room.h - long - 8.0;
        self.rail_step = self.most / way.max(1.0);
        let y = room.y + (self.scroll.x() / self.most).clamp(0.0, 1.0) * way + 4.0;
        let is_held = self.over == Some(Hot::Rail);
        let wide = if is_held { 6.0 } else { 4.0 };
        c.fill(Rect::new(room.right() - 5.0 - wide / 2.0, y, wide, long), wide / 2.0, theme::shade(if is_held { 110 } else { 60 }));
        self.hot.push((Rect::new(room.right() - 13.0, y, 13.0, long), Hot::Rail));
    }
}

/// Darkens a sheet from one edge on, so that white letters can be read on any film.
fn shadow(c: &mut Canvas, w: f32, tall: f32, strength: impl Fn(f32) -> f32) {
    c.exactly(|c| {
        let high = c.h as f32;
        let real = w * high / tall;
        for y in 0..c.h {
            let part = y as f32 / high;
            c.fill(Rect::new(0.0, y as f32, real.ceil(), 1.0), 0.0, rgba(0, strength(part).clamp(0.0, 255.0) as u8));
        }
    });
}

/// `--shot FILE film|song|list OUT` or `--shot FOLDER songs|films OUT`: draws the window without showing it.
/// What lies on a film is drawn on a picture of it.
pub fn shot(path: &Path, state: &str, out: &str) {
    use crate::view::Taste;
    use std::time::Duration;
    kit::settings::Settings::load();
    let path = std::path::absolute(path).unwrap_or_default();
    let mut player = Player::new(Taste::parse("1080 700 60 list"), Vec::new());
    let all = |kind| kit::folder::all_in(if path.is_dir() { &path } else { path.parent().unwrap_or(&path) }, kind).into_iter().map(|(_, path)| path).collect::<Vec<_>>();
    player.page = match state {
        "songs" => Page::Songs,
        "films" => Page::Films,
        _ => Page::Now,
    };
    player.taste.list = state != "film";
    let files = [all(crate::files::is_song), all(crate::files::is_film)];
    for file in files.iter().flatten() {
        player.tags.insert(file.clone(), native::read(file));
    }
    if path.is_file() {
        player.queue.set(kit::folder::Folder::of(&[path.clone()], if is_film(&path) { crate::files::is_film } else { crate::files::is_song }), false);
        player.now = Some(crate::view::Now { is_film: is_film(&path), is_open: true, said: "This is what is said now,\nand it goes on here".into(), path: path.clone(), ..Default::default() });
        player.posed = (Duration::from_secs(83), Duration::from_secs(251), true);
    }
    player.gathered(files);
    let mut canvas = Canvas::new(1080, 700);
    let start = std::time::Instant::now();
    while player.draw(&mut canvas, 1.0 / 60.0) && start.elapsed().as_secs() < 8 {
        std::thread::sleep(Duration::from_millis(5));
    }
    if player.shows_film() {
        let film = player.stage(1080.0, 700.0);
        if let Some(frame) = kit::icon::thumbnail(&path.to_string_lossy(), 1024) {
            canvas.cover(&frame, film, 0.0, 1.0);
        }
        theme::wearing(&OVER_FILM, || {
            let (mut top, mut low) = (Canvas::new(film.w as i32, TOP as i32), Canvas::new(film.w as i32, (LOW + 40.0) as i32));
            [&mut top, &mut low].into_iter().for_each(|sheet| sheet.clear(rgba(0, 0)));
            player.top_of_film(&mut top, film.w);
            player.low_of_film(&mut low, film);
            let words = player.spoken("This is what is said now,\nand it goes on here", film);
            for (sheet, x, y) in [(&top, 0.0, 0.0), (&low, 0.0, film.h - LOW - 40.0), (&words, (film.w - words.w as f32) / 2.0, film.h - LOW - 12.0 - words.h as f32)] {
                canvas.pixels_over(sheet.pixels(), sheet.real_size().0, x as i32, y as i32, 1.0);
            }
        });
    }
    let _ = canvas.save(out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_and_tiles_follow_each_other() {
        for (page, w) in [(Page::Songs, 900.0), (Page::Films, 500.0), (Page::Films, 1900.0)] {
            let across = if page == Page::Films { across(w) } else { 1 };
            let (first, next) = (span(page, 0, w), span(page, across, w));
            assert_eq!(first.0, 0.0);
            assert!(next.0 > 0.0 && next.0 <= first.1 && next.1 > first.1);
        }
        let (wide, _) = tile(1080.0);
        assert!((wide * across(1080.0) as f32 + GAP * (across(1080.0) - 1) as f32 + EDGE * 2.0 - 1080.0).abs() < 0.1);
    }

    #[test]
    fn a_wash_has_the_colours_of_the_cover() {
        let half = Sprite::new(12, (0..144).map(|i| if i % 12 < 6 { 0xFFFF_0000 } else { 0xFF00_00FF }).collect());
        let spots = wash(&half);
        assert_eq!((spots.len(), spots[0], spots[SPOTS - 1]), (SPOTS * SPOTS, 0xFFFF_0000, 0xFF00_00FF));
        assert_eq!(wash(&Sprite::new(1, vec![0xFF10_2030]))[7], 0xFF10_2030);
        assert_eq!(wash(&Sprite::new(4, vec![0; 16]))[0], 0);
    }
}
