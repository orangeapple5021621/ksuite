//! Sticky notes: what is kept of each, and its window on the desktop. The text is a file of its own, and beside it
//! stands how the note looks and where it was.

use crate::file;
use crate::list::List;
use crate::view::{self, Note};
use kit::theme::{Colours, Look};
use kit::{rgb, Color, Event, Win};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::SystemTime;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Tells its windows from the others of the suite.
const OWN: PCWSTR = w!("ksuite sticky");
/// How large a new one is, and how far from the last.
const SIZE: (i32, i32) = (290, 290);
const APART: i32 = 28;

/// The name of each, the paper and the strip at its top.
pub const COLOURS: [(&str, u32, u32); 7] = [
    ("Yellow", 0xFFF4C2, 0xFFE58A),
    ("Orange", 0xFFE6D1, 0xFFC799),
    ("Pink", 0xFFE3EE, 0xFFC2DA),
    ("Purple", 0xEDE4FF, 0xD5C1FF),
    ("Blue", 0xDFEFFF, 0xB5DAFF),
    ("Green", 0xDFF5DE, 0xB6E5B3),
    ("Grey", 0xF0F0F2, 0xD8D8DD),
];

#[derive(Clone, PartialEq, Debug)]
pub struct Stick {
    pub id: String,
    pub colour: usize,
    /// In real pixels.
    pub place: Option<(i32, i32, i32, i32)>,
    pub is_open: bool,
    pub is_on_top: bool,
}

thread_local! {
    /// The windows of this program, by the note they show. The list of all notes has no name.
    static OPEN: RefCell<Vec<(String, Win)>> = const { RefCell::new(Vec::new()) };
}

pub fn folder() -> PathBuf {
    kit::settings::folder().join("sticky")
}

impl Stick {
    pub fn new(colour: usize) -> Self {
        let moment = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_micros();
        Self { id: moment.to_string(), colour, place: None, is_open: true, is_on_top: false }
    }

    /// Every note, the one written last first.
    pub fn all() -> Vec<Self> {
        let files = std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|entry| entry.path());
        let texts = files.filter(|path| path.extension().is_some_and(|kind| kind == "txt"));
        let mut all: Vec<_> = texts.filter_map(|path| Some((file::changed(&path), Self::read(path.file_stem()?.to_str()?)))).collect();
        all.sort_by_key(|(at, note)| std::cmp::Reverse((*at, note.id.clone())));
        all.into_iter().map(|(_, note)| note).collect()
    }

    fn read(id: &str) -> Self {
        let look = std::fs::read_to_string(folder().join(format!("{id}.look"))).unwrap_or_default();
        Self::parse(id, &look)
    }

    /// A note without its look is a yellow one that is put away.
    fn parse(id: &str, look: &str) -> Self {
        let words: Vec<&str> = look.split_whitespace().collect();
        let place: Vec<i32> = words.iter().filter_map(|word| word.parse().ok()).collect();
        Self {
            id: id.into(),
            colour: COLOURS.iter().position(|(name, ..)| words.first() == Some(name)).unwrap_or(0),
            place: <[i32; 4]>::try_from(place).ok().map(Into::into),
            is_open: words.contains(&"open"),
            is_on_top: words.contains(&"top"),
        }
    }

    fn look_text(&self) -> String {
        let place = self.place.map(|(x, y, w, h)| format!(" {x} {y} {w} {h}")).unwrap_or_default();
        format!("{}{}{}{place}", COLOURS[self.colour].0, if self.is_open { " open" } else { "" }, if self.is_on_top { " top" } else { "" })
    }

    pub fn file(&self) -> PathBuf {
        folder().join(format!("{}.txt", self.id))
    }

    pub fn text(&self) -> String {
        std::fs::read(self.file()).map(|bytes| file::decode(&bytes).0).unwrap_or_default()
    }

    pub fn keep_text(&self, text: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(folder())?;
        // Written beside and moved, so a crash leaves the old text or the new one.
        let fresh = folder().join(format!("{}.new", self.id));
        std::fs::write(&fresh, text)?;
        std::fs::rename(&fresh, self.file())?;
        tell_list();
        Ok(())
    }

    pub fn keep_look(&self) {
        let _ = std::fs::create_dir_all(folder()).and_then(|_| std::fs::write(folder().join(format!("{}.look", self.id)), self.look_text()));
        mark();
        tell_list();
    }

    /// Takes the note away for good, unless the bin has it.
    pub fn remove(&self, to_bin: bool) {
        if !(to_bin && kit::folder::to_bin(None, &self.file())) {
            let _ = std::fs::remove_file(self.file());
        }
        let _ = std::fs::remove_file(folder().join(format!("{}.look", self.id)));
        mark();
        tell_list();
    }

    /// The colours it is drawn with.
    pub fn look(&self, is_dark: bool) -> &'static Look {
        static LOOKS: OnceLock<Vec<[Look; 2]>> = OnceLock::new();
        let looks = LOOKS.get_or_init(|| {
            COLOURS.iter().map(|(_, paper, strip)| {
                let (paper, strip) = (rgb(*paper), rgb(*strip));
                let deep = |colour: Color, part| colour.towards(rgb(0x000000), part);
                let light = Colours { sheet: paper, side: strip, raised: rgb(0xFFFFFF), muted: deep(strip, 0.55), faint: deep(strip, 0.35), accent: deep(strip, 0.6) };
                let night = rgb(0x1C1C1F);
                let dark = Colours { sheet: night, side: strip.towards(night, 0.72), raised: rgb(0x2A2A2D), muted: strip.towards(night, 0.35), faint: strip.towards(night, 0.55), accent: strip };
                [Look { is_dark: false, colours: Some(light) }, Look { is_dark: true, colours: Some(dark) }]
            }).collect()
        });
        &looks[self.colour][is_dark as usize]
    }

    /// Shows it on the desktop, or brings it to the front, and lets the user write.
    pub fn open(self) {
        let id = self.id.clone();
        self.put_back();
        window_of(&id).iter().for_each(|win| kit::window::switch_to(win.hwnd));
    }

    /// Shows it on the desktop, without a hold on the keyboard.
    fn put_back(mut self) {
        if window_of(&self.id).is_some() {
            return;
        }
        self.is_open = true;
        let (place, id, is_on_top) = (self.place, self.id.clone(), self.is_on_top);
        self.keep_look();
        let Ok(win) = Win::framed("Sticky note", SIZE.0, SIZE.1, Box::new(Note::stuck(self))) else { return };
        match place {
            Some(place) => put(win, seen(place)),
            None => step_aside(win),
        }
        win.sign(OWN);
        enlist(id, win);
        win.tell(Event::User(view::START, 0, 0));
        win.lively(kit::act::HOME);
        win.show(SW_SHOWNOACTIVATE);
        if is_on_top {
            stay_on_top(win, true);
        }
    }
}

fn put(win: Win, (x, y, w, h): (i32, i32, i32, i32)) {
    let _ = unsafe { SetWindowPos(win.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
}

pub fn stay_on_top(win: Win, on: bool) {
    let _ = unsafe { SetWindowPos(win.hwnd, Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

pub fn place_of(win: Win) -> Option<(i32, i32, i32, i32)> {
    let mut area = RECT::default();
    unsafe { GetWindowRect(win.hwnd, &mut area) }.ok()?;
    (!win.minimised() && !win.maximised()).then_some((area.left, area.top, area.right - area.left, area.bottom - area.top))
}

/// The same place, or the nearest one on a screen that is still there.
fn seen((x, y, w, h): (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let middle = windows::Win32::Foundation::POINT { x: x + w / 2, y: y + 20 };
    let (area, _) = kit::window::screen_at(middle, true);
    let (w, h) = (w.min(area.w as i32), h.min(area.h as i32));
    let (left, top) = (area.x as i32, area.y as i32);
    (x.clamp(left, left + area.w as i32 - w), y.clamp(top, top + area.h as i32 - h), w, h)
}

/// A new one lies beside the others, not on them.
fn step_aside(win: Win) {
    let Some((mut x, mut y, w, h)) = place_of(win) else { return };
    let taken: Vec<_> = OPEN.with_borrow(|open| open.iter().filter_map(|(_, other)| place_of(*other)).collect());
    while taken.iter().any(|(left, top, ..)| (left - x).abs() < APART && (top - y).abs() < APART) {
        (x, y) = (x + APART, y + APART);
    }
    put(win, seen((x, y, w, h)));
}

fn window_of(id: &str) -> Option<Win> {
    OPEN.with_borrow(|open| open.iter().find(|(own, _)| own == id).map(|(_, win)| *win))
}

fn enlist(id: String, win: Win) {
    OPEN.with_borrow_mut(|open| open.push((id, win)));
}

/// Closes the window of a note, and with the last window the program ends.
pub fn leave(win: Win) {
    OPEN.with_borrow_mut(|open| open.retain(|(_, own)| *own != win));
    win.close();
    if OPEN.with_borrow(Vec::is_empty) {
        kit::window::quit();
    }
}

/// Closes the window of a note that is taken away from elsewhere, without keeping anything.
pub fn take_down(id: &str) {
    window_of(id).into_iter().for_each(leave);
}

fn tell_list() {
    if let Some(list) = window_of("") {
        list.post(crate::list::NEWS, 0, 0);
    }
}

/// The bar looks for this file to know whether there are notes to put back after signing in.
fn mark() {
    let mark = folder().join("open");
    let _ = if Stick::all().iter().any(|note| note.is_open) { std::fs::write(mark, "") } else { std::fs::remove_file(mark) };
}

pub fn open_list() {
    if let Some(win) = window_of("") {
        return kit::window::switch_to(win.hwnd);
    }
    let Ok(win) = Win::framed("Sticky Notes", 340, 560, Box::new(List::new())) else { return };
    win.sign(OWN);
    enlist(String::new(), win);
    win.tell(Event::User(crate::list::NEWS, 0, 0));
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
}

/// Does what the command line or another copy of this program asks for: `new`, `back` for those that were on the
/// desktop, or nothing for all of them with their list.
pub fn obey(word: &str) {
    if word == "new" {
        return Stick::new(0).open();
    }
    let all = Stick::all();
    all.iter().filter(|note| note.is_open).cloned().for_each(Stick::put_back);
    match word {
        "back" => {}
        _ if all.is_empty() => Stick::new(0).open(),
        _ => open_list(),
    }
}

/// `kstick [new|back]`
pub fn run(word: &str) {
    if kit::window::hand_over(OWN, word) {
        return;
    }
    crate::plum::bring();
    obey(word);
    if !OPEN.with_borrow(Vec::is_empty) {
        kit::window::run();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_is_kept() {
        let note = Stick { id: "1".into(), colour: 4, place: Some((-1900, 20, 300, 310)), is_open: true, is_on_top: true };
        assert_eq!(Stick::parse("1", &note.look_text()), note);
        let away = Stick { place: None, is_open: false, is_on_top: false, ..note };
        assert_eq!(Stick::parse("1", &away.look_text()), away);
        assert_eq!(Stick::parse("1", ""), Stick { colour: 0, ..away.clone() });
        assert_eq!(Stick::parse("1", "Mauve 1 2"), Stick { colour: 0, ..away });
    }

    #[test]
    fn a_note_from_a_screen_that_is_gone_is_seen_again() {
        let (area, _) = kit::window::screen_at(Default::default(), true);
        let (x, y, w, h) = seen((90_000, -70_000, 300, 300));
        assert!(w == 300 && h == 300 && x as f32 + 300.0 <= 90_000.0 && y as f32 >= area.y - 20_000.0);
    }
}
