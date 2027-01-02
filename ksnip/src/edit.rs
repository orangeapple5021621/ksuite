//! The window in which a picture is drawn on, cut and saved.

use crate::grab::{both, is_empty, moved, together, Shot};
use crate::marks::{Mark, Tool};
use crate::read;
use crate::save;
use kit::popup::{self, Item};
use kit::window::{key_down, Pointer};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Hit, Rect, Spring, Stretch, Style, Text, View, Win};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use windows::core::Result;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const HEADER: f32 = 48.0;
const FOOTER: f32 = 64.0;
const FOUND: u32 = WM_APP + 41;
const HUSH: usize = 1;
const COLOURS: [u32; 8] = [0xFF3B30, 0xFF7A1A, 0xFFD60A, 0x34C759, 0x0A84FF, 0xAF52DE, 0x16171A, 0xFFFFFF];
const WIDTHS: [f32; 3] = [2.5, 5.0, 10.0];
const TOOLS: [(Tool, &str, &str, VIRTUAL_KEY); 11] = [
    (Tool::Pen, "\u{E70F}", "Pen  P", VK_P),
    (Tool::Marker, "\u{E7E6}", "Marker  M", VK_M),
    (Tool::Arrow, "", "Arrow  A", VK_A),
    (Tool::Line, "", "Line  L", VK_L),
    (Tool::Box, "", "Box  B", VK_B),
    (Tool::Oval, "", "Circle  O", VK_O),
    (Tool::Text, "\u{E8D2}", "Text  T", VK_T),
    (Tool::Number, "", "Number  N", VK_N),
    (Tool::Hide, "", "Hide  H", VK_H),
    (Tool::Rubber, "\u{E75C}", "Rubber  E", VK_E),
    (Tool::Crop, "\u{E7A8}", "Crop  C", VK_C),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Tool(Tool),
    Colour(usize),
    Width(usize),
    Undo,
    Redo,
    Copy,
    Save,
    More,
    Minimise,
    Maximise,
    Close,
    Done,
    Keep,
    Drop,
    Stay,
}

/// What can be taken back.
#[derive(Clone, PartialEq)]
struct Page {
    marks: Vec<Mark>,
    crop: RECT,
}

/// Which edges of the cut are held, or all of it.
#[derive(Clone, Copy, PartialEq)]
struct Grip {
    left: bool,
    top: bool,
    right: bool,
    bottom: bool,
}

impl Grip {
    const ALL: Self = Self { left: true, top: true, right: true, bottom: true };
}

/// Where the picture stands in the window, in real pixels.
#[derive(Clone, Copy, PartialEq, Default)]
struct Stand {
    x: f32,
    y: f32,
    by: f32,
    /// The part of the picture that is there to see.
    part: RECT,
}

pub struct Edit {
    path: Option<PathBuf>,
    base: Shot,
    page: Page,
    past: Vec<Page>,
    future: Vec<Page>,
    /// The picture with all finished marks, and with the one that is being drawn.
    below: Shot,
    seen: Shot,
    live: Option<Mark>,
    live_area: RECT,
    /// The cut before it is made, and what of it is held from where.
    frame: Option<RECT>,
    held: Option<(Grip, (f32, f32), RECT)>,
    tool: Tool,
    colours: [usize; 2],
    width: usize,
    /// How much larger things are drawn in a large picture.
    unit: f32,
    zoom: Option<f32>,
    middle: (f32, f32),
    drags: Option<(f32, f32)>,
    /// What of the picture is shown, already in the size of the window.
    shown: Vec<u32>,
    shown_as: (Stand, RECT),
    stale: Vec<RECT>,
    text: Text,
    mouse: (f32, f32),
    over: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    marker: Stretch,
    named: Spring,
    last: Tool,
    asked: Spring,
    is_changed: bool,
    said: String,
    found: Option<Receiver<Vec<Rect>>>,
    maximised: bool,
}

impl Edit {
    pub fn open(shot: Shot, path: Option<PathBuf>) -> Result<Win> {
        let (area, scale) = kit::window::screen_at(kit::window::pointer(), true);
        let (w, h) = (shot.w as f32 / scale + 48.0, shot.h as f32 / scale + HEADER + FOOTER + 40.0);
        let size = (w.clamp(860.0, (area.w * 0.86).max(860.0)) as i32, h.clamp(520.0, (area.h * 0.88).max(520.0)) as i32);
        let win = Win::framed("Snipping Tool", size.0, size.1, Box::new(Self::new(shot, path)))?;
        win.lively(kit::act::HOME);
        win.show(SW_SHOWNORMAL);
        win.focus();
        Ok(win)
    }

    fn new(shot: Shot, path: Option<PathBuf>) -> Self {
        let whole = RECT { left: 0, top: 0, right: shot.w, bottom: shot.h };
        Self {
            path,
            below: shot.clone(),
            seen: shot.clone(),
            unit: (shot.w.max(shot.h) as f32 / 1600.0).max(1.0),
            base: shot,
            page: Page { marks: Vec::new(), crop: whole },
            past: Vec::new(),
            future: Vec::new(),
            live: None,
            live_area: RECT::default(),
            frame: None,
            held: None,
            tool: Tool::Pen,
            colours: [0, 2],
            width: 1,
            zoom: None,
            middle: (0.0, 0.0),
            drags: None,
            shown: Vec::new(),
            shown_as: Default::default(),
            stale: Vec::new(),
            text: Text::new(),
            mouse: (0.0, 0.0),
            over: None,
            hot: Vec::new(),
            marker: Stretch::default(),
            named: Spring::default(),
            last: Tool::Pen,
            asked: Spring::default(),
            is_changed: false,
            said: String::new(),
            found: None,
            maximised: false,
        }
    }

    fn whole(&self) -> RECT {
        RECT { left: 0, top: 0, right: self.base.w, bottom: self.base.h }
    }

    fn colour(&self) -> u32 {
        COLOURS[self.colours[(self.tool == Tool::Marker) as usize]]
    }

    fn wide(&self) -> f32 {
        WIDTHS[self.width] * self.unit * if self.tool == Tool::Marker { 4.0 } else { 1.0 }
    }

    /// The finished picture.
    fn result(&mut self) -> Shot {
        self.finish_mark();
        self.below.cut(self.page.crop)
    }

    /// Notes how it was, before something changes.
    fn turn(&mut self) {
        self.past.push(self.page.clone());
        self.future.clear();
        self.is_changed = true;
    }

    fn step(&mut self, back: bool) {
        self.live = None;
        self.frame = None;
        let (from, to) = if back { (&mut self.past, &mut self.future) } else { (&mut self.future, &mut self.past) };
        if let Some(page) = from.pop() {
            to.push(std::mem::replace(&mut self.page, page));
            self.is_changed = true;
        }
        self.paint_anew();
        if self.tool == Tool::Crop {
            self.frame = Some(self.page.crop);
        }
    }

    fn paint_anew(&mut self) {
        self.below.px.copy_from_slice(&self.base.px);
        self.page.marks.iter().for_each(|mark| mark.paint(&mut self.below, &mut self.text));
        self.seen.px.copy_from_slice(&self.below.px);
        self.live_area = RECT::default();
        self.stale = vec![self.whole()];
    }

    /// Shows the mark that is being drawn as it is now.
    fn paint_live(&mut self) {
        let before = both(self.live_area, self.whole());
        if !is_empty(before) {
            let columns = before.left as usize..before.right as usize;
            for y in before.top..before.bottom {
                let start = (y * self.base.w) as usize;
                self.seen.px[start + columns.start..start + columns.end].copy_from_slice(&self.below.px[start + columns.start..start + columns.end]);
            }
        }
        self.live_area = self.live.as_ref().map_or(RECT::default(), |mark| {
            mark.paint(&mut self.seen, &mut self.text);
            mark.area(&mut self.text)
        });
        self.stale.extend([before, self.live_area]);
    }

    fn finish_mark(&mut self) {
        let Some(mark) = self.live.take() else { return };
        if mark.is_nothing() {
            return self.paint_live();
        }
        self.turn();
        mark.paint(&mut self.below, &mut self.text);
        self.live_area = together(self.live_area, mark.area(&mut self.text));
        self.paint_live();
        self.page.marks.push(mark);
    }

    fn choose(&mut self, tool: Tool) {
        self.finish_mark();
        self.finish_crop();
        self.tool = tool;
        if tool == Tool::Crop {
            self.frame = Some(self.page.crop);
        }
        self.stale.push(self.whole());
    }

    fn finish_crop(&mut self) {
        if let Some(frame) = self.frame.take().filter(|frame| *frame != self.page.crop && frame.right - frame.left > 3 && frame.bottom - frame.top > 3) {
            self.turn();
            self.page.crop = frame;
            self.zoom = None;
        }
    }

    /// The part of the window for the picture, in real pixels.
    fn stage(w: f32, h: f32, scale: f32) -> Rect {
        Rect::new(0.0, HEADER * scale, w * scale, (h - HEADER - FOOTER) * scale)
    }

    fn stand(&self, stage: Rect, scale: f32) -> Stand {
        let part = if self.frame.is_some() { self.whole() } else { self.page.crop };
        let (w, h) = ((part.right - part.left) as f32, (part.bottom - part.top) as f32);
        let room = stage.inset(20.0 * scale);
        let fits = (room.w / w).min(room.h / h).min(1.0);
        let by = self.zoom.unwrap_or(fits).max(0.02);
        let (cx, cy) = stage.centre();
        // A picture larger than the window is moved, a smaller one stays in the middle.
        let place = |middle: f32, long: f32, room: f32, centre: f32| if long * by <= room { centre - long * by / 2.0 } else { centre - (middle * by).clamp(room / 2.0, long * by - room / 2.0) };
        Stand { x: place(self.middle.0, w, room.w, cx).round(), y: place(self.middle.1, h, room.h, cy).round(), by, part }
    }

    fn now_standing(&self, win: Win) -> Stand {
        let ((w, h), scale) = (win.size(), win.scale());
        self.stand(Self::stage(w, h, scale), scale)
    }

    /// From a place in the window to one in the picture.
    fn inside(stand: Stand, scale: f32, x: f32, y: f32) -> (f32, f32) {
        ((x * scale - stand.x) / stand.by + stand.part.left as f32, (y * scale - stand.y) / stand.by + stand.part.top as f32)
    }

    fn magnify(&mut self, win: Win, by: f32) {
        let (stand, scale) = (self.now_standing(win), win.scale());
        let at = Self::inside(stand, scale, self.mouse.0, self.mouse.1);
        let new = (stand.by * by).clamp(0.05, 16.0);
        self.zoom = Some(new);
        // What is under the pointer stays there.
        let ((w, h), scale) = (win.size(), win.scale());
        let (cx, cy) = Self::stage(w, h, scale).centre();
        self.middle = (at.0 - stand.part.left as f32 - (self.mouse.0 * scale - cx) / new, at.1 - stand.part.top as f32 - (self.mouse.1 * scale - cy) / new);
    }

    fn pan(&mut self, win: Win, x: f32, y: f32) {
        let (stand, scale) = (self.now_standing(win), win.scale());
        let ((w, h), part) = (win.size(), stand.part);
        let (cx, cy) = Self::stage(w, h, scale).centre();
        let middle = ((cx - stand.x) / stand.by - x * scale / stand.by, (cy - stand.y) / stand.by - y * scale / stand.by);
        self.zoom = Some(stand.by);
        self.middle = (middle.0.clamp(0.0, (part.right - part.left) as f32), middle.1.clamp(0.0, (part.bottom - part.top) as f32));
    }

    fn begin(&mut self, win: Win, x: f32, y: f32) {
        let (stand, scale) = (self.now_standing(win), win.scale());
        let at = Self::inside(stand, scale, x, y);
        match self.tool {
            Tool::Crop => {
                let frame = self.frame.unwrap_or(self.page.crop);
                let grip = grip(frame, at, 9.0 * scale / stand.by);
                let from = if grip.is_some() { frame } else { let (x, y) = (at.0 as i32, at.1 as i32); RECT { left: x, top: y, right: x, bottom: y } };
                self.held = Some((grip.unwrap_or(Grip { left: false, top: false, right: true, bottom: true }), at, from));
            }
            Tool::Rubber => self.rub(at, 6.0 * scale / stand.by),
            _ => {
                self.finish_mark();
                let number = match self.tool {
                    Tool::Number => self.page.marks.iter().filter(|mark| mark.tool == Tool::Number).count() as u32 + 1,
                    _ => std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |time| time.subsec_nanos()),
                };
                let mut mark = Mark { tool: self.tool, spots: vec![at], colour: self.colour(), wide: self.wide(), words: String::new(), number };
                if self.tool == Tool::Text {
                    mark.spots[0].1 -= mark.line_height() / 2.0;
                }
                if !matches!(self.tool, Tool::Pen | Tool::Marker | Tool::Text | Tool::Number) {
                    mark.spots.push(at);
                }
                self.live = Some(mark);
                self.paint_live();
            }
        }
    }

    fn rub(&mut self, at: (f32, f32), reach: f32) {
        let text = &mut self.text;
        if let Some(i) = self.page.marks.iter().rposition(|mark| mark.far(at, text) <= reach) {
            self.turn();
            self.page.marks.remove(i);
            self.paint_anew();
        }
    }

    fn follow(&mut self, win: Win, x: f32, y: f32) {
        let (stand, scale) = (self.now_standing(win), win.scale());
        let at = Self::inside(stand, scale, x, y);
        if let Some((grip, from, frame)) = self.held {
            self.frame = Some(pulled(frame, grip, (at.0 - from.0) as i32, (at.1 - from.1) as i32, self.whole()));
            return;
        }
        if self.tool == Tool::Rubber {
            return self.rub(at, 6.0 * scale / stand.by);
        }
        let straight = key_down(VK_SHIFT);
        let Some(mark) = self.live.as_mut() else { return };
        match mark.tool {
            Tool::Pen | Tool::Marker if straight => {
                mark.spots.truncate(1);
                mark.spots.push(at);
            }
            Tool::Pen | Tool::Marker => mark.spots.push(at),
            Tool::Text => return,
            Tool::Number => mark.spots[0] = at,
            tool => mark.spots[1] = if straight { kept_even(mark.spots[0], at, tool) } else { at },
        }
        self.paint_live();
    }

    fn say(&mut self, win: Win, words: impl Into<String>) {
        self.said = words.into();
        win.timer(HUSH, 2600, 200);
    }

    fn copy(&mut self, win: Win) {
        let shot = self.result();
        let done = save::encoded(&shot, false).is_ok_and(|png| save::copy(&shot, &png));
        self.say(win, if done { "Copied" } else { "Another program holds the clipboard" });
    }

    fn save(&mut self, win: Win) -> bool {
        match self.path.clone() {
            Some(path) => self.write(win, &path),
            None => self.save_as(win),
        }
    }

    fn write(&mut self, win: Win, path: &Path) -> bool {
        let jpeg = path.extension().is_some_and(|kind| ["jpg", "jpeg"].iter().any(|jpeg| kind.eq_ignore_ascii_case(jpeg)));
        match save::encoded(&self.result(), jpeg).and_then(|bytes| std::fs::write(path, bytes)) {
            Ok(()) => {
                (self.path, self.is_changed) = (Some(path.into()), false);
                self.say(win, "Saved");
                true
            }
            Err(problem) => {
                self.say(win, format!("Not saved: {problem}"));
                false
            }
        }
    }

    fn save_as(&mut self, win: Win) -> bool {
        let near = self.path.clone().unwrap_or_else(|| save::pictures().join("Screenshot.png"));
        let name = near.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let wish = kpick::files::Wish { mode: "save", title: "Save as", near: Some(&near), name: &name, types: &[("PNG", "*.png"), ("JPEG", "*.jpg")], kind: 0 };
        match wish.ask(win.hwnd).first() {
            Some(path) => {
                let path = if path.extension().is_some() { path.clone() } else { path.with_extension("png") };
                self.write(win, &path)
            }
            None => false,
        }
    }

    fn more(&mut self, win: Win, at: Rect) {
        let items = vec![
            Item::new(1, "Copy the text").glyph("\u{E8D2}"),
            Item::new(2, "Hide addresses and numbers").glyph("\u{E890}"),
            Item::line(),
            Item::new(3, "Save as").glyph("\u{E792}").keys("Ctrl+Shift+S"),
            Item::new(4, "Open in Paint").glyph("\u{E790}"),
            Item::new(5, "Show in its folder").glyph("\u{E8B7}").off(self.path.is_none()),
            Item::new(6, "Print").glyph("\u{E749}").off(kit::sibling("kprint.exe").is_none()),
        ];
        let chosen = kit::window::modal(|| popup::show(win, win.screen(at.x, at.bottom() + 6.0), items));
        match chosen {
            Some(1) => {
                let shot = self.result();
                let (text, missed) = crate::with_com(|| read::all(&shot));
                if !text.is_empty() {
                    kit::input::copy(&text);
                }
                self.say(win, read::outcome(&text, missed));
            }
            Some(2) => self.hide_private(win),
            Some(3) => _ = self.save_as(win),
            Some(4) => {
                if let (true, Some(paint)) = (self.save(win), kit::sibling("kpaint.exe")) {
                    self.path.iter().for_each(|path| save::start(path, Some(&paint)));
                }
            }
            Some(5) => self.path.iter().for_each(|path| save::show(path)),
            Some(6) => self.print(win),
            _ => {}
        }
    }

    fn print(&mut self, win: Win) {
        let file = std::env::temp_dir().join("ksuite snips");
        let _ = std::fs::create_dir_all(&file);
        let file = file.join("Print.png");
        let name = self.path.as_ref().and_then(|path| path.file_name()).map_or("Snip.png".into(), |name| name.to_string_lossy().into_owned());
        if save::encoded(&self.result(), false).and_then(|bytes| std::fs::write(&file, bytes)).is_err() || !save::print(&file, &name) {
            self.say(win, "It could not be printed");
        }
    }

    /// Reads the picture on another thread, as that takes a moment.
    fn hide_private(&mut self, win: Win) {
        self.finish_mark();
        let (send, found) = channel();
        let (shot, window) = (self.below.clone(), win.hwnd.0 as isize);
        std::thread::spawn(move || {
            let places = crate::with_com(|| crate::native::text::words(&shot).map(|lines| [read::private(&lines), crate::unread::lines(&shot, &lines)].concat()).unwrap_or_default());
            let _ = send.send(places);
            Win { hwnd: windows::Win32::Foundation::HWND(window as *mut _) }.post(FOUND, 0, 0);
        });
        self.found = Some(found);
        self.said = "Reading".into();
    }

    fn hide(&mut self, win: Win) {
        let places = self.found.take().and_then(|found| found.try_recv().ok()).unwrap_or_default();
        if places.is_empty() {
            return self.say(win, "No address or number found");
        }
        self.turn();
        let count = places.len();
        self.page.marks.extend(places.into_iter().zip(1u32..).map(|(place, i)| {
            let place = place.inset(-3.0 * self.unit);
            Mark { tool: Tool::Hide, spots: vec![(place.x, place.y), (place.right(), place.bottom())], colour: 0, wide: WIDTHS[1] * self.unit, words: String::new(), number: i.wrapping_mul(2_654_435_761) ^ self.base.px.len() as u32 }
        }));
        self.paint_anew();
        self.say(win, format!("{count} {} hidden, check the rest", if count == 1 { "word" } else { "words" }));
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Tool(tool) => self.choose(tool),
            Hot::Colour(i) => {
                self.colours[(self.tool == Tool::Marker) as usize] = i;
                let colour = self.colour();
                self.live.iter_mut().for_each(|mark| mark.colour = colour);
                self.paint_live();
            }
            Hot::Width(i) => {
                self.width = i;
                let wide = self.wide();
                self.live.iter_mut().for_each(|mark| mark.wide = wide);
                self.paint_live();
            }
            Hot::Undo => {
                self.finish_mark();
                self.step(true);
            }
            Hot::Redo => self.step(false),
            Hot::Copy => self.copy(win),
            Hot::Save => _ = self.save(win),
            Hot::More => {
                if let Some((at, _)) = self.hot.iter().find(|(_, hot)| *hot == Hot::More).copied() {
                    self.more(win, at);
                }
            }
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Maximise => win.command(if self.maximised { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Close => self.close(win),
            Hot::Done => self.choose(Tool::Pen),
            Hot::Keep => {
                self.asked.to = 0.0;
                if self.save(win) {
                    kit::window::quit();
                }
            }
            Hot::Drop => kit::window::quit(),
            Hot::Stay => self.asked.to = 0.0,
        }
    }

    fn close(&mut self, win: Win) {
        self.finish_mark();
        self.finish_crop();
        if self.is_changed {
            self.asked.to = 1.0;
            win.redraw();
        } else {
            kit::window::quit();
        }
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let (ctrl, shift) = (key_down(VK_CONTROL), key_down(VK_SHIFT));
        if self.asked.to > 0.0 {
            return match key {
                VK_ESCAPE => self.asked.to = 0.0,
                VK_RETURN => self.press(win, Hot::Keep),
                _ => {}
            };
        }
        let is_typing = self.live.as_ref().is_some_and(|mark| mark.tool == Tool::Text);
        match key {
            VK_ESCAPE if is_typing => self.finish_mark(),
            VK_ESCAPE if self.live.is_some() => {
                self.live = None;
                self.paint_live();
            }
            VK_ESCAPE if self.frame.is_some() => {
                self.frame = None;
                self.choose(Tool::Pen);
            }
            VK_ESCAPE => self.close(win),
            VK_RETURN if self.frame.is_some() => self.choose(Tool::Pen),
            VK_Z if ctrl => self.press(win, if shift { Hot::Redo } else { Hot::Undo }),
            VK_Y if ctrl => self.press(win, Hot::Redo),
            VK_C if ctrl => self.copy(win),
            VK_S if ctrl && shift => _ = self.save_as(win),
            VK_S if ctrl => _ = self.save(win),
            VK_W if ctrl => self.close(win),
            VK_0 | VK_NUMPAD0 if ctrl => self.zoom = None,
            VK_1 | VK_NUMPAD1 if ctrl => self.zoom = Some(1.0),
            VK_OEM_PLUS | VK_ADD if ctrl => self.magnify(win, 1.25),
            VK_OEM_MINUS | VK_SUBTRACT if ctrl => self.magnify(win, 0.8),
            _ if is_typing || ctrl => {}
            VK_OEM_4 => self.press(win, Hot::Width(self.width.saturating_sub(1))),
            VK_OEM_6 => self.press(win, Hot::Width((self.width + 1).min(WIDTHS.len() - 1))),
            _ => {
                if let Some((tool, ..)) = TOOLS.iter().find(|(.., own)| *own == key) {
                    self.choose(*tool);
                }
            }
        }
    }

    fn write_letter(&mut self, letter: char) {
        let Some(mark) = self.live.as_mut().filter(|mark| mark.tool == Tool::Text) else { return };
        match letter {
            '\u{8}' => _ = mark.words.pop(),
            '\r' => mark.words.push('\n'),
            letter if letter.is_control() => return,
            letter => mark.words.push(letter),
        }
        self.paint_live();
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn is_on_stage(&self, win: Win) -> bool {
        self.asked.to == 0.0 && self.over.is_none() && (HEADER..win.size().1 - FOOTER).contains(&self.mouse.1)
    }
}

/// Lines go along eighths of a circle, and boxes are squares.
fn kept_even(from: (f32, f32), to: (f32, f32), tool: Tool) -> (f32, f32) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if matches!(tool, Tool::Line | Tool::Arrow) {
        let step = std::f32::consts::FRAC_PI_4;
        let turn = (dy.atan2(dx) / step).round() * step;
        let long = dx * turn.cos() + dy * turn.sin();
        return (from.0 + turn.cos() * long, from.1 + turn.sin() * long);
    }
    let long = dx.abs().max(dy.abs());
    (from.0 + long * dx.signum(), from.1 + long * dy.signum())
}

/// What of a frame is taken hold of there.
fn grip(frame: RECT, (x, y): (f32, f32), reach: f32) -> Option<Grip> {
    let near = |a: i32, b: f32| (a as f32 - b).abs() <= reach;
    let within = |low: i32, high: i32, at: f32| (low as f32 - reach..=high as f32 + reach).contains(&at);
    if !within(frame.left, frame.right, x) || !within(frame.top, frame.bottom, y) {
        return None;
    }
    let mut grip = Grip { left: near(frame.left, x), top: near(frame.top, y), right: near(frame.right, x), bottom: near(frame.bottom, y) };
    grip.right &= !grip.left;
    grip.bottom &= !grip.top;
    let is_edge = grip.left || grip.top || grip.right || grip.bottom;
    Some(if is_edge { grip } else { Grip::ALL })
}

fn pulled(frame: RECT, grip: Grip, x: i32, y: i32, whole: RECT) -> RECT {
    if grip == Grip::ALL {
        let x = x.clamp(whole.left - frame.left, whole.right - frame.right);
        let y = y.clamp(whole.top - frame.top, whole.bottom - frame.bottom);
        return moved(frame, x, y);
    }
    let pull = |edge: i32, by: i32, held: bool| if held { edge + by } else { edge };
    let (a, b) = (pull(frame.left, x, grip.left), pull(frame.right, x, grip.right));
    let (c, d) = (pull(frame.top, y, grip.top), pull(frame.bottom, y, grip.bottom));
    both(RECT { left: a.min(b), top: c.min(d), right: a.max(b), bottom: c.max(d) }, whole)
}

impl View for Edit {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => {
                if let Some((from_x, from_y)) = self.drags {
                    self.pan(win, x - from_x, y - from_y);
                    self.drags = Some((x, y));
                } else if key_down(VK_LBUTTON) && (self.live.is_some() || self.held.is_some() || self.tool == Tool::Rubber && self.is_on_stage(win)) {
                    self.follow(win, x, y);
                }
                self.mouse = (x, y);
                self.over = self.at(x, y);
                if let Some(Hot::Tool(tool)) = self.over {
                    self.last = tool;
                }
                self.named.to = matches!(self.over, Some(Hot::Tool(_))) as u32 as f32;
            }
            Event::Leave => (self.over, self.named.to) = (None, 0.0),
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                (self.mouse, self.over) = ((x, y), self.at(x, y));
                match self.over {
                    Some(hot) => self.press(win, hot),
                    None if self.is_on_stage(win) && key_down(VK_SPACE) && self.live.is_none() => {
                        self.drags = Some((x, y));
                        win.capture(true);
                    }
                    None if self.is_on_stage(win) => {
                        self.begin(win, x, y);
                        win.capture(true);
                    }
                    None => {}
                }
            }
            Event::Up(Button::Left, ..) => {
                win.capture(false);
                self.held = None;
                self.drags = None;
                if self.live.as_ref().is_some_and(|mark| mark.tool != Tool::Text) {
                    self.finish_mark();
                }
            }
            Event::Down(Button::Middle, x, y) => {
                self.drags = Some((x, y));
                win.capture(true);
            }
            Event::Up(Button::Middle, ..) => {
                self.drags = None;
                win.capture(false);
            }
            Event::Wheel(by) if key_down(VK_CONTROL) => self.magnify(win, 1.15f32.powf(by)),
            Event::Wheel(by) if key_down(VK_SHIFT) => self.pan(win, by * 60.0, 0.0),
            Event::Wheel(by) => self.pan(win, 0.0, by * 60.0),
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Char(letter) if !key_down(VK_CONTROL) => self.write_letter(letter),
            Event::Timer(HUSH) => {
                win.stop_timer(HUSH);
                self.said.clear();
            }
            Event::User(FOUND, ..) => self.hide(win),
            Event::Close => self.close(win),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.maximised = win.maximised();
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < HEADER && self.asked.to == 0.0 => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn pointer(&self) -> Pointer {
        match self.tool {
            _ if self.over.is_some() || self.mouse.1 < HEADER || self.asked.to > 0.0 => Pointer::Arrow,
            Tool::Text => Pointer::Text,
            _ => Pointer::Cross,
        }
    }

    fn least(&self) -> (i32, i32) {
        (860, 480)
    }
}

impl Edit {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h, scale) = (c.w as f32, c.h as f32, c.scale);
        c.clear(theme::pick(rgb(0xECEDF0), theme::page()));
        self.hot.clear();
        let stage = Self::stage(w, h, scale);
        let stand = self.stand(stage, scale);
        self.draw_picture(c, stage, stand);
        self.draw_frame(c, stand);
        self.draw_caret(c, stand);
        c.fill(Rect::new(0.0, 0.0, w, HEADER), 0.0, theme::card());
        c.fill(Rect::new(0.0, HEADER - 1.0, w, 1.0), 0.0, theme::line());
        self.draw_header(c, w);
        let tools = self.draw_tools(c, w, h, dt);
        let asks = self.asked.step(dt, 0.24, 0.9);
        self.draw_question(c, w, h);
        tools | asks
    }

    fn draw_picture(&mut self, c: &mut Canvas, stage: Rect, stand: Stand) {
        let part = stand.part;
        let all = Rect::new(stand.x, stand.y, (part.right - part.left) as f32 * stand.by, (part.bottom - part.top) as f32 * stand.by);
        let real = |r: Rect| RECT { left: r.x.round() as i32, top: r.y.round() as i32, right: r.right().round() as i32, bottom: r.bottom().round() as i32 };
        let seen = both(real(all), real(stage));
        if is_empty(seen) {
            return;
        }
        let (w, h) = (seen.right - seen.left, seen.bottom - seen.top);
        if self.shown_as != (stand, seen) {
            self.shown = vec![0; (w * h) as usize];
            self.shown_as = (stand, seen);
            self.stale = vec![self.whole()];
        }
        for part in std::mem::take(&mut self.stale) {
            self.show(part, stand, seen);
        }
        let shade = Rect::new(all.x / c.scale, all.y / c.scale, all.w / c.scale, all.h / c.scale);
        c.clipped(Rect::new(0.0, HEADER, stage.w / c.scale, stage.h / c.scale), |c| {
            c.shadow(Rect { y: shade.y + 4.0, ..shade }, 2.0, 16.0, theme::shadow(60));
            c.pixels_over(&self.shown, w, seen.left, seen.top, 1.0);
        });
    }

    /// Brings a part of the picture into the size it has in the window.
    fn show(&mut self, part: RECT, stand: Stand, seen: RECT) {
        let (by, from) = (stand.by, stand.part);
        let place = |at: i32, start: i32, corner: f32| (at - start) as f32 * by + corner;
        let to = RECT {
            left: place(part.left, from.left, stand.x).floor() as i32 - 1,
            top: place(part.top, from.top, stand.y).floor() as i32 - 1,
            right: place(part.right, from.left, stand.x).ceil() as i32 + 1,
            bottom: place(part.bottom, from.top, stand.y).ceil() as i32 + 1,
        };
        let to = both(to, seen);
        let w = seen.right - seen.left;
        let span = |at: i32, corner: f32, start: i32, end: i32| {
            let first = ((at as f32 - corner) / by) as i32 + start;
            let last = if by >= 1.0 { first + 1 } else { ((at as f32 + 1.0 - corner) / by).ceil() as i32 + start };
            first.clamp(start, end - 1)..last.clamp(start + 1, end)
        };
        let columns: Vec<_> = (to.left..to.right).map(|x| span(x, stand.x, from.left, from.right)).collect();
        for y in to.top..to.bottom {
            let rows = span(y, stand.y, from.top, from.bottom);
            let line = &mut self.shown[((y - seen.top) * w + to.left - seen.left) as usize..][..columns.len()];
            for (p, columns) in line.iter_mut().zip(&columns) {
                *p = average(&self.seen, columns.clone(), rows.clone());
            }
        }
    }

    fn draw_frame(&mut self, c: &mut Canvas, stand: Stand) {
        let Some(frame) = self.frame else { return };
        let scale = c.scale;
        let real = |x: i32, y: i32| (((x - stand.part.left) as f32 * stand.by + stand.x) / scale, ((y - stand.part.top) as f32 * stand.by + stand.y) / scale);
        let ((left, top), (right, bottom)) = (real(frame.left, frame.top), real(frame.right, frame.bottom));
        let ((x, y), (x1, y1)) = (real(stand.part.left, stand.part.top), real(stand.part.right, stand.part.bottom));
        let dim = rgba(0x101114, 130);
        for part in [Rect::new(x, y, x1 - x, top - y), Rect::new(x, bottom, x1 - x, y1 - bottom), Rect::new(x, top, left - x, bottom - top), Rect::new(right, top, x1 - right, bottom - top)] {
            c.fill(part, 0.0, dim);
        }
        let cut = Rect::new(left, top, right - left, bottom - top);
        c.stroke(cut.inset(-1.0), 0.0, 1.5, theme::WHITE);
        for (cx, cy) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
            c.fill(Rect::around(cx, cy, 12.0, 12.0), 6.0, theme::WHITE);
            c.fill(Rect::around(cx, cy, 8.0, 8.0), 4.0, theme::accent());
        }
        let words = format!("{} \u{00D7} {}", frame.right - frame.left, frame.bottom - frame.top);
        let wide = self.text.width(&words, Style::ui(12.0, 600)) + 20.0;
        let sign = Rect::new(cut.centre().0 - wide / 2.0 - 15.0, (cut.bottom() - 36.0).max(cut.y + 6.0), wide, 26.0);
        let done = Rect::new(sign.right() + 4.0, sign.y, 26.0, 26.0);
        c.fill(done, 13.0, theme::accent().towards(theme::WHITE, if self.over == Some(Hot::Done) { 0.2 } else { 0.0 }));
        self.text.draw(c, "\u{E73E}", Style::icon(12.0), done.centre(), Align::Centre, theme::WHITE);
        self.hot.push((done, Hot::Done));
        c.fill(sign, 7.0, rgba(0x16171A, 214));
        self.text.draw(c, &words, Style::ui(12.0, 600), (sign.centre().0, sign.centre().1 - 0.5), Align::Centre, theme::WHITE);
    }

    fn draw_caret(&mut self, c: &mut Canvas, stand: Stand) {
        let Some(mark) = self.live.as_ref().filter(|mark| mark.tool == Tool::Text) else { return };
        let ((x, y), high) = (mark.caret(&mut self.text), mark.line_height());
        let scale = c.scale;
        let at = ((x - stand.part.left as f32) * stand.by + stand.x, (y - stand.part.top as f32) * stand.by + stand.y);
        c.fill(Rect::new(at.0 / scale + 1.0, at.1 / scale, 2.0, high * stand.by / scale), 1.0, theme::accent());
    }

    fn button(&mut self, c: &mut Canvas, area: Rect, glyph: &str, size: f32, hot: Hot, is_on: bool) {
        if self.over == Some(hot) && is_on {
            c.fill(area, 9.0, theme::hover());
        }
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, if is_on { theme::ink() } else { theme::faint().fade(0.6) });
        if is_on {
            self.hot.push((area, hot));
        }
    }

    fn draw_header(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0 - 0.5;
        let (crop, title) = (self.page.crop, Style::ui(14.0, 600));
        let wide = self.text.draw(c, "Snipping Tool", title, (18.0, y - 0.5), Align::Left, theme::ink());
        let about = if self.said.is_empty() { format!("{} \u{00D7} {}", crop.right - crop.left, crop.bottom - crop.top) } else { self.said.clone() };
        self.text.draw_fit(c, &about, Style::ui(13.0, 400), (18.0 + wide + 12.0, y), w - wide - 440.0, if self.said.is_empty() { theme::muted() } else { theme::accent() });
        let mut x = w - 24.0;
        for (glyph, size, hot, is_on, gap) in [
            ("\u{E8BB}", 10.5, Hot::Close, true, 0.0),
            (if self.maximised { "\u{E923}" } else { "\u{E922}" }, 10.5, Hot::Maximise, true, 0.0),
            ("\u{E921}", 10.5, Hot::Minimise, true, 14.0),
            ("\u{E712}", 15.0, Hot::More, true, 0.0),
            ("\u{E74E}", 15.0, Hot::Save, true, 0.0),
            ("\u{E8C8}", 15.0, Hot::Copy, true, 14.0),
            ("\u{E7A6}", 15.0, Hot::Redo, !self.future.is_empty(), 0.0),
            ("\u{E7A7}", 15.0, Hot::Undo, !self.past.is_empty() || self.live.is_some(), 0.0),
        ] {
            self.button(c, Rect::around(x, y, 32.0, 32.0), glyph, size, hot, is_on);
            x -= 36.0 + gap;
        }
    }

    fn draw_tools(&mut self, c: &mut Canvas, w: f32, h: f32, dt: f32) -> bool {
        const SLOT: f32 = 36.0;
        let y = h - FOOTER / 2.0;
        c.fill(Rect::new(0.0, h - FOOTER, w, FOOTER), 0.0, theme::card());
        c.fill(Rect::new(0.0, h - FOOTER, w, 1.0), 0.0, theme::line());
        let (dot, size) = (26.0, 30.0);
        let all = SLOT * TOOLS.len() as f32 + 24.0 + dot * COLOURS.len() as f32 + 24.0 + size * WIDTHS.len() as f32;
        let left = ((w - all) / 2.0).round();
        let chosen = TOOLS.iter().position(|(tool, ..)| *tool == self.tool).unwrap_or(0) as f32 * SLOT;
        if self.marker.high.to == 0.0 {
            self.marker.jump(chosen, chosen + SLOT);
        }
        self.marker.go(chosen, chosen + SLOT);
        let moving = self.marker.step(dt) | self.named.step(dt, 0.16, 1.0);
        let (low, high) = (self.marker.low.x, self.marker.high.x);
        c.fill(Rect::new(left + low + 1.0, y - 17.0, high - low - 2.0, 34.0), 9.0, theme::accent());
        for (i, (tool, glyph, ..)) in TOOLS.iter().enumerate() {
            let slot = Rect::new(left + i as f32 * SLOT + 1.0, y - 17.0, SLOT - 2.0, 34.0);
            let is_chosen = *tool == self.tool;
            if self.over == Some(Hot::Tool(*tool)) && !is_chosen {
                c.fill(slot, 9.0, theme::hover());
            }
            let ink = if is_chosen { theme::WHITE } else { theme::ink() };
            let (cx, cy) = slot.centre();
            if glyph.is_empty() {
                sign(c, &mut self.text, *tool, cx, cy, ink);
            } else {
                self.text.draw(c, glyph, Style::icon(16.0), (cx, cy), Align::Centre, ink);
            }
            self.hot.push((slot, Hot::Tool(*tool)));
        }
        let mut x = left + SLOT * TOOLS.len() as f32 + 24.0;
        let has_colour = !matches!(self.tool, Tool::Hide | Tool::Rubber | Tool::Crop);
        for (i, colour) in COLOURS.iter().enumerate() {
            let slot = Rect::new(x, y - 13.0, dot, 26.0);
            let (cx, cy) = slot.centre();
            let is_chosen = has_colour && self.colour() == *colour;
            if is_chosen {
                c.stroke(Rect::around(cx, cy, 23.0, 23.0), 11.5, 2.0, theme::accent());
            }
            let round = if self.over == Some(Hot::Colour(i)) && !is_chosen { 18.0 } else { 16.0 };
            c.fill(Rect::around(cx, cy, round, round), round / 2.0, rgb(*colour).fade(if has_colour { 1.0 } else { 0.35 }));
            c.stroke(Rect::around(cx, cy, round, round), round / 2.0, 1.0, theme::shade(36));
            if has_colour {
                self.hot.push((slot, Hot::Colour(i)));
            }
            x += dot;
        }
        x += 24.0;
        for (i, wide) in WIDTHS.iter().enumerate() {
            let slot = Rect::new(x, y - 15.0, size, 30.0);
            let (cx, cy) = slot.centre();
            if self.width == i || self.over == Some(Hot::Width(i)) {
                c.fill(slot, 9.0, if self.width == i { theme::shade(26) } else { theme::hover() });
            }
            let round = wide * 0.9 + 3.0;
            c.fill(Rect::around(cx, cy, round, round), round / 2.0, theme::ink());
            self.hot.push((slot, Hot::Width(i)));
            x += size;
        }
        let named = self.named.x.clamp(0.0, 1.0);
        if let Some((i, (_, _, name, _))) = TOOLS.iter().enumerate().find(|(_, (tool, ..))| *tool == self.last).filter(|_| named > 0.01) {
            let (words, key) = name.split_once("  ").unwrap_or((name, ""));
            let style = Style::ui(12.0, 500);
            let wide = self.text.width(words, style) + self.text.width(key, style) + 28.0;
            let sign = Rect::new((left + (i as f32 + 0.5) * SLOT - wide / 2.0).round(), h - FOOTER - 33.0, wide, 25.0);
            c.fill(sign, 7.0, rgba(0x16171A, 224).fade(named));
            let y = sign.centre().1 - 0.5;
            self.text.draw(c, words, style, (sign.x + 10.0, y), Align::Left, theme::WHITE.fade(named));
            self.text.draw(c, key, style, (sign.right() - 10.0, y), Align::Right, theme::WHITE.fade(named * 0.6));
        }
        moving
    }

    fn draw_question(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let seen = self.asked.x.clamp(0.0, 1.0);
        if seen < 0.01 {
            return;
        }
        c.fill(Rect::new(0.0, 0.0, w, h), 0.0, rgba(0x000000, 70).fade(seen));
        let zoom = 0.94 + 0.06 * self.asked.x;
        let card = Rect::around(w / 2.0, h / 2.0, 360.0 * zoom, 146.0 * zoom);
        c.shadow(Rect { y: card.y + 8.0, ..card }, 16.0, 26.0, rgba(0x000000, 90).fade(seen));
        c.fill(card, 16.0, theme::card().fade(seen));
        self.text.draw(c, "Save what you drew?", Style::ui(15.5, 600), (card.centre().0, card.y + 34.0), Align::Centre, theme::ink().fade(seen));
        self.text.draw(c, "The picture was changed since it was saved.", Style::ui(13.0, 400), (card.centre().0, card.y + 60.0), Align::Centre, theme::muted().fade(seen));
        let wide = (card.w - 48.0) / 3.0;
        if self.asked.to > 0.0 {
            self.hot.clear();
        }
        for (i, (words, hot)) in [("Cancel", Hot::Stay), ("Don't save", Hot::Drop), ("Save", Hot::Keep)].into_iter().enumerate() {
            let area = Rect::new(card.x + 16.0 + i as f32 * (wide + 8.0), card.bottom() - 50.0, wide, 34.0);
            let (paint, ink) = match hot {
                Hot::Keep => (theme::accent(), theme::WHITE),
                _ if self.over == Some(hot) => (theme::press(), theme::ink()),
                _ => (theme::hover(), theme::ink()),
            };
            c.fill(area, 10.0, paint.fade(seen));
            self.text.draw(c, words, Style::ui(13.0, 600), (area.centre().0, area.centre().1 - 0.5), Align::Centre, ink.fade(seen));
            if self.asked.to > 0.0 {
                self.hot.push((area, hot));
            }
        }
    }
}

/// The tools whose signs are drawn like what they make.
fn sign(c: &mut Canvas, text: &mut Text, tool: Tool, cx: f32, cy: f32, ink: kit::Color) {
    let scale = c.scale;
    let mut way = |spots: &[(f32, f32)]| {
        let points: Vec<POINT> = spots.iter().map(|(x, y)| POINT { x: ((cx + x) * scale) as i32, y: ((cy + y) * scale) as i32 }).collect();
        crate::shape::line(c, &points, 1.6 * scale, ink);
    };
    match tool {
        Tool::Arrow => {
            way(&[(-6.5, 6.5), (6.5, -6.5)]);
            way(&[(-1.5, -6.5), (6.5, -6.5), (6.5, 1.5)]);
        }
        Tool::Line => way(&[(-6.5, 6.5), (6.5, -6.5)]),
        Tool::Box => c.stroke(Rect::around(cx, cy, 15.0, 13.0), 2.5, 1.6, ink),
        Tool::Oval => c.stroke(Rect::around(cx, cy, 15.0, 15.0), 7.5, 1.6, ink),
        Tool::Number => {
            c.stroke(Rect::around(cx, cy, 16.0, 16.0), 8.0, 1.6, ink);
            text.draw(c, "1", Style::ui(10.0, 700), (cx - 0.2, cy - 0.3), Align::Centre, ink);
        }
        Tool::Hide => {
            for (i, (x, y)) in (0..3).flat_map(|y| (0..3).map(move |x| (x, y))).enumerate() {
                c.fill(Rect::new(cx - 7.5 + x as f32 * 5.0, cy - 7.5 + y as f32 * 5.0, 5.0, 5.0), 0.0, ink.fade([1.0, 0.35, 0.7, 0.3, 0.9, 0.45, 0.6, 0.35, 1.0][i]));
            }
        }
        _ => {}
    }
}

fn average(shot: &Shot, columns: std::ops::Range<i32>, rows: std::ops::Range<i32>) -> u32 {
    if columns.len() == 1 && rows.len() == 1 {
        let p = shot.at(columns.start, rows.start);
        return if p >> 24 == 255 { p } else { premultiplied(p) };
    }
    let (mut sums, mut count) = ([0u32; 4], 0);
    for y in rows {
        for p in &shot.row(y)[columns.start as usize..columns.end as usize] {
            let p = if p >> 24 == 255 { *p } else { premultiplied(*p) };
            sums = [sums[0] + (p & 255), sums[1] + (p >> 8 & 255), sums[2] + (p >> 16 & 255), sums[3] + (p >> 24)];
            count += 1;
        }
    }
    let part = |i: usize| (sums[i] + count / 2) / count.max(1);
    part(3) << 24 | part(2) << 16 | part(1) << 8 | part(0)
}

fn premultiplied(p: u32) -> u32 {
    let a = p >> 24;
    [16, 8, 0].iter().fold(a << 24, |all, shift| all | ((p >> shift & 255) * a + 127) / 255 << shift)
}

/// `--shot edit` and its parts
pub fn picture(what: &str, w: i32, h: i32) -> Canvas {
    let mut desk = Canvas::exact(1280, 720);
    crate::sample::desk(&mut desk);
    let mut edit = Edit::new(Shot { w: 1280, h: 720, px: desk.pixels().to_vec() }, None);
    let mark = |tool, spots: &[(f32, f32)], colour: usize, wide: f32| Mark { tool, spots: spots.to_vec(), colour: COLOURS[colour], wide, words: "Bake this one".into(), number: 1 };
    let wave: Vec<_> = (0..60).map(|i| (560.0 + i as f32 * 4.0, 520.0 + (i as f32 * 0.35).sin() * 14.0)).collect();
    edit.page.marks = vec![
        mark(Tool::Marker, &[(540.0, 270.0), (730.0, 270.0)], 2, 20.0),
        mark(Tool::Arrow, &[(860.0, 470.0), (1000.0, 330.0)], 0, 6.0),
        mark(Tool::Text, &[(760.0, 480.0)], 0, 5.0),
        mark(Tool::Box, &[(160.0, 160.0), (420.0, 215.0)], 4, 5.0),
        mark(Tool::Oval, &[(990.0, 210.0), (1150.0, 370.0)], 3, 5.0),
        mark(Tool::Number, &[(150.0, 150.0)], 4, 5.0),
        mark(Tool::Hide, &[(612.0, 318.0), (760.0, 344.0)], 0, 5.0),
        mark(Tool::Pen, &wave, 5, 5.0),
    ];
    edit.past.push(edit.page.clone());
    edit.paint_anew();
    match what {
        "crop" => {
            edit.choose(Tool::Crop);
            edit.frame = Some(RECT { left: 480, top: 130, right: 1200, bottom: 620 });
        }
        "ask" => edit.asked = Spring::at(1.0),
        _ => (edit.over, edit.last, edit.named) = (Some(Hot::Tool(Tool::Arrow)), Tool::Arrow, Spring::at(1.0)),
    }
    let mut canvas = Canvas::new(w, h);
    edit.draw(&mut canvas, 1.0);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Edit {
        Edit::new(Shot { w: 300, h: 200, px: vec![0xFFFF_FFFF; 300 * 200] }, None)
    }

    fn line(edit: &mut Edit, y: f32) {
        edit.live = Some(Mark { tool: Tool::Line, spots: vec![(10.0, y), (100.0, y)], colour: 0xFF0000, wide: 4.0, words: String::new(), number: 0 });
        edit.paint_live();
        edit.finish_mark();
    }

    #[test]
    fn everything_can_be_taken_back() {
        let mut edit = sample();
        let clean = edit.result();
        line(&mut edit, 20.0);
        let first = edit.result();
        line(&mut edit, 60.0);
        let both = edit.result();
        assert!(clean != first && first != both && edit.seen == edit.below);
        edit.step(true);
        assert!(edit.result() == first);
        edit.step(true);
        assert!(edit.result() == clean);
        edit.step(false);
        edit.step(false);
        assert!(edit.result() == both && edit.is_changed);
        edit.rub((50.0, 60.0), 2.0);
        assert!(edit.result() == first);
        edit.step(true);
        assert!(edit.result() == both);
    }

    #[test]
    fn a_cut_is_pulled_at_its_edges() {
        let (frame, whole) = (RECT { left: 50, top: 50, right: 150, bottom: 150 }, RECT { left: 0, top: 0, right: 300, bottom: 200 });
        let corner = grip(frame, (52.0, 149.0), 5.0).unwrap();
        assert!(corner.left && corner.bottom && !corner.top && !corner.right);
        assert_eq!(pulled(frame, corner, -10, 10, whole), RECT { left: 40, top: 50, right: 150, bottom: 160 });
        assert!(grip(frame, (100.0, 100.0), 5.0) == Some(Grip::ALL) && grip(frame, (200.0, 100.0), 5.0).is_none());
        assert_eq!(pulled(frame, Grip::ALL, 500, -500, whole), RECT { left: 200, top: 0, right: 300, bottom: 100 });
        let mut edit = sample();
        edit.choose(Tool::Crop);
        edit.frame = Some(frame);
        edit.choose(Tool::Pen);
        let cut = edit.result();
        assert_eq!((cut.w, cut.h), (100, 100));
        edit.step(true);
        assert_eq!(edit.result().w, 300);
    }

    #[test]
    fn a_text_is_written_where_one_clicked() {
        let mut edit = sample();
        edit.live = Some(Mark { tool: Tool::Text, spots: vec![(20.0, 20.0)], colour: 0, wide: 5.0, words: String::new(), number: 0 });
        "Hoi\u{8}!\rYes".chars().for_each(|letter| edit.write_letter(letter));
        assert_eq!(edit.live.as_ref().unwrap().words, "Ho!\nYes");
        edit.finish_mark();
        assert_eq!(edit.page.marks.len(), 1);
        edit.live = Some(Mark { words: " ".into(), ..edit.page.marks[0].clone() });
        edit.finish_mark();
        assert_eq!(edit.page.marks.len(), 1, "nothing was written");
    }

    #[test]
    fn parts_shown_later_look_like_the_whole() {
        for by in [None, Some(0.37), Some(3.0)] {
            let mut edit = sample();
            (edit.zoom, edit.middle) = (by, (90.0, 60.0));
            let mut canvas = Canvas::exact(860, 480);
            edit.draw(&mut canvas, 1.0);
            line(&mut edit, 60.0);
            edit.draw(&mut canvas, 1.0);
            let in_parts = edit.shown.clone();
            edit.stale = vec![edit.whole()];
            edit.draw(&mut canvas, 1.0);
            assert!(in_parts == edit.shown, "{by:?}");
        }
    }

    #[test]
    fn lines_are_kept_straight() {
        let (x, y) = kept_even((0.0, 0.0), (100.0, 8.0), Tool::Arrow);
        assert!((x - 100.0).abs() < 0.1 && y.abs() < 0.1);
        assert_eq!(kept_even((0.0, 0.0), (-30.0, 50.0), Tool::Box), (-50.0, 50.0));
    }
}
