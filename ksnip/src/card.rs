//! The small picture in the corner after something was taken: click it to draw on it, drag it into another program.

use crate::keep::Kept;
use crate::save;
use crate::shape::fitted;
use crate::wishes::Wishes;
use kit::window::{pointer, screen_at, Pointer};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Rect, Spring, Style, Text, View, Win};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::core::{Result, HSTRING};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SHADE: f32 = 30.0;
const EDGE: f32 = 16.0;
const MOST: (f32, f32) = (250.0, 170.0);
const LEAST: (f32, f32) = (176.0, 100.0);
const RIM: f32 = 4.0;
const BUTTON: f32 = 34.0;
const LEAVE: usize = 1;
const STAYS: u32 = 6000;
/// After the pointer was on it, it goes sooner.
const LINGERS: u32 = 2200;

/// What was taken.
#[derive(Clone)]
pub enum What {
    Picture(Rc<Kept>),
    /// A film, with its first picture.
    Film(PathBuf, Rc<crate::grab::Shot>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Edit,
    Copy,
    Save,
    Folder,
    Delete,
}

pub struct Card {
    what: What,
    wishes: Wishes,
    /// The picture made small, in the size it had for this scale.
    small: Option<(i32, i32, Vec<u32>)>,
    text: Text,
    seen: Spring,
    lit: Spring,
    over: Option<usize>,
    down: Option<(f32, f32)>,
    copied: bool,
    after: Option<Box<dyn FnOnce(Next)>>,
}

/// What comes when the card is gone.
pub enum Next {
    Nothing,
    Edit(Rc<Kept>),
    Shorten(PathBuf),
}

impl Card {
    pub fn show(what: What, wishes: Wishes, after: impl FnOnce(Next) + 'static) -> Result<()> {
        let mut card = Self::new(what, wishes);
        card.after = Some(Box::new(after));
        card.seen.to = 1.0;
        let (w, h) = card.size();
        let win = Win::overlay("ksnip card", WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(card))?;
        let (area, scale) = screen_at(pointer(), true);
        let (w, h) = (w + SHADE + EDGE, h + SHADE + EDGE);
        win.lay(Rect::new(area.right() - w, area.bottom() - h, w, h), scale);
        win.show(SW_SHOWNA);
        win.timer(LEAVE, STAYS, 100);
        Ok(())
    }

    fn new(what: What, wishes: Wishes) -> Self {
        Self { what, wishes, small: None, text: Text::new(), seen: Spring::default(), lit: Spring::default(), over: None, down: None, copied: false, after: None }
    }

    fn shot(&self) -> &crate::grab::Shot {
        match &self.what {
            What::Picture(kept) => &kept.shot,
            What::Film(_, shot) => shot,
        }
    }

    /// The card without its shadow.
    fn size(&self) -> (f32, f32) {
        let inside = fitted(self.shot().w, self.shot().h, Rect::new(0.0, 0.0, MOST.0, MOST.1));
        ((inside.w.max(LEAST.0) + RIM * 2.0).ceil(), (inside.h.max(LEAST.1) + RIM * 2.0).ceil())
    }

    fn place(&self) -> Rect {
        let (w, h) = self.size();
        Rect::new(SHADE, SHADE, w, h)
    }

    fn acts(&self) -> Vec<Act> {
        match &self.what {
            What::Picture(kept) if kept.is_saved.get() => vec![Act::Edit, Act::Copy, Act::Folder, Act::Delete],
            What::Picture(_) => vec![Act::Edit, Act::Copy, Act::Save],
            What::Film(..) => vec![Act::Edit, Act::Copy, Act::Folder, Act::Delete],
        }
    }

    fn button(&self, i: usize) -> Rect {
        let (card, count) = (self.place(), self.acts().len() as f32);
        let left = card.x + (card.w - count * (BUTTON + 6.0) + 6.0) / 2.0;
        Rect::new(left + i as f32 * (BUTTON + 6.0), card.bottom() - BUTTON - 12.0, BUTTON, BUTTON)
    }

    fn file(&self) -> Option<PathBuf> {
        match &self.what {
            What::Picture(kept) => kept.file(),
            What::Film(path, _) => Some(path.clone()),
        }
    }

    fn leave(&mut self, win: Win) {
        win.stop_timer(LEAVE);
        self.seen.to = 0.0;
        win.redraw();
    }

    fn end(&mut self, win: Win, next: Next) {
        if let Some(after) = self.after.take() {
            win.stop_timer(LEAVE);
            win.hide();
            kit::window::later(move || after(next));
        }
    }

    fn open(&mut self, win: Win) {
        match self.what.clone() {
            What::Picture(kept) => self.end(win, Next::Edit(kept)),
            What::Film(path, _) => self.end(win, Next::Shorten(path)),
        }
    }

    fn act(&mut self, win: Win, act: Act) {
        match (act, self.what.clone()) {
            (Act::Edit, _) => self.open(win),
            (Act::Copy, What::Picture(kept)) => {
                self.copied = save::encoded(&kept.shot, false).is_ok_and(|png| save::copy(&kept.shot, &png));
            }
            (Act::Copy, What::Film(path, _)) => self.copied = save::copy_file(&path),
            (Act::Save, What::Picture(kept)) => {
                kept.save(&self.wishes);
                self.leave(win);
            }
            (Act::Folder, _) => {
                self.file().iter().for_each(|file| save::show(file));
                self.leave(win);
            }
            (Act::Delete, _) => {
                if self.file().is_some_and(|file| kit::folder::to_bin(None, &file)) {
                    self.leave(win);
                }
            }
            (Act::Save, _) => {}
        }
        win.redraw();
    }

    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => {
                win.stop_timer(LEAVE);
                self.lit.to = 1.0;
                self.over = (0..self.acts().len()).find(|i| self.button(*i).has(x, y));
                if let Some((from_x, from_y)) = self.down.filter(|from| (x - from.0).hypot(y - from.1) > 5.0) {
                    self.down = None;
                    win.capture(false);
                    if self.place().has(from_x, from_y) && self.file().is_some_and(|file| drag(win, &file)) {
                        self.leave(win);
                    }
                }
            }
            Event::Leave => {
                (self.over, self.lit.to) = (None, 0.0);
                win.timer(LEAVE, LINGERS, 100);
            }
            Event::Down(Button::Left, x, y) if self.place().has(x, y) => {
                self.down = Some((x, y));
                win.capture(true);
            }
            Event::Up(Button::Left, x, y) if self.down.take().is_some() => {
                win.capture(false);
                match (0..self.acts().len()).find(|i| self.button(*i).has(x, y)) {
                    Some(i) => self.act(win, self.acts()[i]),
                    None if self.place().has(x, y) => self.open(win),
                    None => {}
                }
            }
            Event::Up(Button::Right | Button::Middle, ..) | Event::Timer(LEAVE) => self.leave(win),
            // Something else is being taken, and this must not be in it.
            Event::Close => self.end(win, Next::Nothing),
            _ => {}
        }
        win.redraw();
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let seen = self.seen.x.clamp(0.0, 1.0);
        let home = self.place();
        let card = Rect { x: home.x + (home.w + EDGE) * 0.5 * (1.0 - self.seen.x), ..home };
        c.shadow(Rect { y: card.y + 6.0, ..card }, 12.0, 20.0, rgba(0x000000, 96).fade(seen));
        c.fill(card, 12.0, theme::pick(rgb(0xFFFFFF), theme::raised()).fade(seen));
        let frame = card.inset(RIM);
        let inside = fitted(self.shot().w, self.shot().h, frame);
        let real = c.grow(inside);
        let (w, h) = ((real.w.round() as i32).max(1), (real.h.round() as i32).max(1));
        if self.small.as_ref().is_none_or(|small| (small.0, small.1) != (w, h)) {
            self.small = Some((w, h, smaller(self.shot(), w, h, 8.0 * c.scale)));
        }
        if let Some((w, _, px)) = &self.small {
            c.pixels_over(px, *w, real.x.round() as i32, real.y.round() as i32, seen);
        }
        c.stroke(card, 12.0, 1.0, theme::shade(26).fade(seen));
        let lit = self.lit.x.clamp(0.0, 1.0) * seen;
        if matches!(self.what, What::Film(..)) {
            let (x, y) = frame.centre();
            let y = y - 14.0 * self.lit.x;
            c.fill(Rect::around(x, y, 40.0, 40.0), 20.0, rgba(0x101114, 170).fade(seen));
            self.text.draw(c, "\u{E768}", Style::icon(17.0), (x + 1.0, y), Align::Centre, theme::WHITE.fade(seen));
        }
        if lit > 0.01 {
            c.fill(frame, 8.0, rgba(0x101114, 60).fade(lit));
            for (i, act) in self.acts().into_iter().enumerate() {
                let button = self.button(i);
                let button = Rect { x: button.x + card.x - home.x, y: button.y + 6.0 * (1.0 - self.lit.x), ..button };
                let over = self.over == Some(i);
                c.fill(button, BUTTON / 2.0, if over { theme::accent() } else { rgba(0x16171A, 226) }.fade(lit));
                let glyph = match act {
                    Act::Copy if self.copied => "\u{E73E}",
                    Act::Copy => "\u{E8C8}",
                    Act::Edit if matches!(self.what, What::Film(..)) => "\u{E8C6}",
                    Act::Edit => "\u{E70F}",
                    Act::Save => "\u{E74E}",
                    Act::Folder => "\u{E8B7}",
                    Act::Delete => "\u{E74D}",
                };
                let (x, y) = button.centre();
                self.text.draw(c, glyph, Style::icon(15.0), (x, y), Align::Centre, theme::WHITE.fade(lit));
            }
        }
    }
}

impl View for Card {
    fn event(&mut self, win: Win, event: Event) {
        self.event(win, event);
    }

    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let moving = self.seen.step(dt, 0.34, 0.82) | self.lit.step(dt, 0.16, 1.0);
        self.draw(canvas);
        if self.seen.to == 0.0 && self.seen.x < 0.02 {
            self.end(win, Next::Nothing);
            return false;
        }
        moving
    }

    fn pointer(&self) -> Pointer {
        Pointer::Arrow
    }
}

/// The picture at another size, every pixel an average of what it stands for, with round corners.
pub fn smaller(shot: &crate::grab::Shot, w: i32, h: i32, radius: f32) -> Vec<u32> {
    let (across, down) = (shot.w as f32 / w as f32, shot.h as f32 / h as f32);
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let rows = (y as f32 * down) as i32..(((y + 1) as f32 * down).ceil() as i32).min(shot.h);
        for x in 0..w {
            let columns = (x as f32 * across) as usize..(((x + 1) as f32 * across).ceil() as usize).min(shot.w as usize);
            let (mut sums, mut count) = ([0u32; 4], 0);
            for row in rows.clone() {
                for p in &shot.row(row)[columns.clone()] {
                    let a = p >> 24;
                    let part = |shift: u32| (p >> shift & 255) * a / 255;
                    sums = [sums[0] + part(0), sums[1] + part(8), sums[2] + part(16), sums[3] + a];
                    count += 1;
                }
            }
            let (dx, dy) = ((radius - x as f32 - 0.5).max(x as f32 + 0.5 - w as f32 + radius).max(0.0), (radius - y as f32 - 0.5).max(y as f32 + 0.5 - h as f32 + radius).max(0.0));
            let seen = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            let part = |i: usize| ((sums[i] as f32 / count.max(1) as f32) * if radius > 0.0 { seen } else { 1.0 } + 0.5) as u32;
            px.push(part(3) << 24 | part(2) << 16 | part(1) << 8 | part(0));
        }
    }
    px
}

/// Lets the user drag the file into another program. True once it was dropped somewhere.
fn drag(win: Win, file: &Path) -> bool {
    let carried = || -> Result<IDataObject> {
        unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(file), None)?.BindToHandler(None, &BHID_DataObject) }
    };
    let Ok(carried) = carried() else { return false };
    let dropped = kit::window::modal(|| unsafe { SHDoDragDrop(Some(win.hwnd), &carried, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) });
    dropped.is_ok_and(|effect| effect != DROPEFFECT_NONE)
}

/// `--shot card` and `--shot card-film`
pub fn picture(film: bool, lit: bool) -> Canvas {
    let mut desk = Canvas::exact(1280, 720);
    crate::sample::desk(&mut desk);
    let shot = crate::grab::Shot { w: 1280, h: 720, px: desk.pixels().to_vec() };
    let mut card = Card::new(What::Film(PathBuf::new(), Rc::new(shot)), Wishes::default());
    if !film {
        card.what = What::Picture(Rc::new(Kept::sample(card.shot().clone())));
    }
    (card.seen, card.lit, card.over) = (Spring::at(1.0), Spring::at(lit as u32 as f32), lit.then_some(0));
    let (w, h) = card.size();
    let mut canvas = Canvas::new((w + SHADE + EDGE) as i32, (h + SHADE + EDGE) as i32);
    card.draw(&mut canvas);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_picture_has_the_same_colours() {
        let shot = crate::grab::Shot { w: 64, h: 40, px: vec![0xFF20_4060; 64 * 40] };
        let small = smaller(&shot, 13, 9, 0.0);
        assert!(small.iter().all(|p| *p == 0xFF20_4060) && small.len() == 13 * 9);
        let round = smaller(&shot, 32, 20, 6.0);
        assert_eq!((round[0], round[16]), (0, 0xFF20_4060));
    }
}
