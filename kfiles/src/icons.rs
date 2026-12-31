//! Pictures of files, loaded on a thread of their own so scrolling never waits.

use crate::folder::Entry;
use kit::{Sprite, Win};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM};
use windows::Win32::System::Com::*;

const LIMIT: usize = 500;
const LARGE: i32 = 72;
/// Files whose icon is their own, not that of their type.
const UNIQUE: [&str; 8] = ["exe", "lnk", "url", "ico", "cur", "ani", "scr", "appref-ms"];
const PREVIEWS: [&str; 17] = [
    "jpg", "jpeg", "png", "gif", "bmp", "webp", "heic", "avif", "tif", "tiff", "jfif", "mp4", "mkv", "mov", "webm", "avi", "wmv",
];

/// A file type or a single file, and the size in pixels.
type Key = (String, i32);

struct Picture {
    day: Sprite,
    /// Folders and sheets of paper turn black in the dark look; everything else stays as it is.
    night: Option<Sprite>,
}

struct Wanted {
    key: Key,
    path: String,
    preview: bool,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Folder,
    /// Shows the icon of its type.
    Common,
    /// Shows itself, or an icon of its own.
    Single,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Vec<Wanted>>,
    wake: Condvar,
    done: Mutex<Vec<(Key, Option<Picture>)>>,
}

#[derive(Default)]
pub struct Icons {
    shared: Arc<Shared>,
    /// None while a picture is on its way, or if there is none.
    ready: HashMap<Key, Option<Picture>>,
    shown: HashSet<Key>,
}

impl Icons {
    /// Posts `message` to `win` whenever pictures are ready to be collected.
    pub fn start(&self, win: Win, message: u32) {
        let (shared, window) = (self.shared.clone(), win.hwnd.0 as isize);
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            let mut standard = Standard::default();
            loop {
                let mut queue = shared.queue.lock().unwrap();
                let wanted = loop {
                    match queue.pop() {
                        Some(wanted) => break wanted,
                        None => queue = shared.wake.wait(queue).unwrap(),
                    }
                };
                drop(queue);
                let picture = picture(&wanted, &mut standard);
                let mut done = shared.done.lock().unwrap();
                done.push((wanted.key, picture));
                if done.len() == 1 {
                    Win { hwnd: HWND(window as *mut _) }.post(message, 0, 0);
                }
            }
        });
    }

    /// The picture of `entry`, sharp when it is shown at `size`, or None until it has arrived.
    pub fn get(&mut self, entry: &Entry, size: i32, previews: bool) -> Option<&Sprite> {
        let size = (size as f32 * kit::scale::now()).round() as i32;
        let ending = entry.ending();
        let preview = previews && PREVIEWS.contains(&ending.as_str()) && !entry.in_the_cloud();
        // Only folders with a look of their own carry one of these marks.
        let own_look = entry.folder && entry.attributes & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_SYSTEM).0 != 0;
        let single = preview || own_look || UNIQUE.contains(&ending.as_str());
        let name = match (single, entry.folder) {
            // Programs of the suite and what Windows puts on the desktop wear the highlight colour.
            (true, _) => format!("{}|{}|{:x}", entry.path.display(), entry.modified, kit::theme::accent().rgb),
            (_, true) => "folder".into(),
            _ => format!(".{ending}"),
        };
        let key = (name, size);
        self.shown.insert(key.clone());
        if !self.ready.contains_key(&key) {
            self.ready.insert(key.clone(), None);
            let plain = entry.folder && !own_look;
            let path = if plain { String::new() } else { entry.path.to_string_lossy().into_owned() };
            let kind = if entry.folder { Kind::Folder } else if single { Kind::Single } else { Kind::Common };
            self.shared.queue.lock().unwrap().push(Wanted { key: key.clone(), path, preview, kind });
            self.shared.wake.notify_one();
        }
        let picture = self.ready[&key].as_ref()?;
        Some(picture.night.as_ref().filter(|_| kit::theme::is_dark()).unwrap_or(&picture.day))
    }

    pub fn collect(&mut self) {
        self.ready.extend(self.shared.done.lock().unwrap().drain(..));
    }

    /// Forgets what is no longer on screen once there is a lot of it.
    pub fn tidy(&mut self) {
        if self.ready.len() > LIMIT {
            self.ready.retain(|key, _| self.shown.contains(key));
        }
        self.shown.clear();
    }

    /// Drops requests for the folder that was just left.
    pub fn forget_waiting(&mut self) {
        for wanted in self.shared.queue.lock().unwrap().drain(..) {
            self.ready.remove(&wanted.key);
        }
    }

    /// Loads everything anew.
    pub fn forget(&mut self) {
        self.forget_waiting();
        self.ready.clear();
    }

    pub fn is_waiting(&self) -> bool {
        self.ready.values().any(Option::is_none)
    }
}

fn picture(wanted: &Wanted, standard: &mut Standard) -> Option<Picture> {
    let size = wanted.key.1;
    let is_far = crate::phone::is(wanted.path.as_ref());
    let preview = match wanted.preview {
        true if is_far => crate::phone::preview(wanted.path.as_ref(), size),
        true => kit::icon::thumbnail(&wanted.path, size),
        false => None,
    };
    let mut day = match preview {
        Some(preview) => kit::icon::fill_square(&preview, size as usize),
        None if wanted.path.is_empty() => standard.own(size)?,
        None => icon(wanted, size)?,
    };
    // Shortcuts to folders look like folders too.
    if standard.is_it(&day) {
        day = standard.own(size)?;
        return Some(Picture { night: Some(at_night(&day)), day });
    }
    if crate::board::is_special(wanted.path.as_ref()) {
        kit::art::recolour(&mut day, kit::theme::accent().rgb);
    } else if wanted.kind == Kind::Folder {
        bleach(&mut day);
    }
    // Small pictures are too blurred to tell, so the large one decides for all sizes.
    let judge = || if size < LARGE && !wanted.path.is_empty() { icon(wanted, LARGE) } else { None };
    let of_a_type = wanted.kind != Kind::Single || shows_a_type(&wanted.path);
    let night = (of_a_type && is_paper(judge().as_ref().unwrap_or(&day))).then(|| at_night(&day));
    Some(Picture { day, night })
}

fn icon(wanted: &Wanted, size: i32) -> Option<Sprite> {
    if crate::phone::is(wanted.path.as_ref()) {
        return kit::icon::of_ending(&format!(".{}", wanted.path.rsplit('.').next()?), size);
    }
    let of_kind = (wanted.kind == Kind::Common).then(|| kit::icon::of_ending(&wanted.key.0, size)).flatten();
    of_kind.or_else(|| kit::icon::load(&wanted.path, size))
}

/// Links to websites, and programs without an icon, look like every other of their kind.
fn shows_a_type(path: &str) -> bool {
    let path = path.to_lowercase();
    path.ends_with(".url") || path.ends_with(".exe") && kit::icon::of_program(&path, 32).is_none()
}

/// The folder that Windows draws for every folder without a look of its own. Files draws its own instead.
#[derive(Default)]
struct Standard {
    known: HashMap<usize, Vec<u32>>,
}

impl Standard {
    fn is_it(&mut self, icon: &Sprite) -> bool {
        let windows = || kit::icon::load(&std::env::var("SystemRoot").ok()?, icon.size as i32);
        let known = self.known.entry(icon.size).or_insert_with(|| windows().map_or(Vec::new(), |folder| folder.px));
        *known == icon.px
    }

    fn own(&self, size: i32) -> Option<Sprite> {
        /// In the program itself; the first one is that of Files.
        const FOLDER: u16 = 2;
        let own = std::env::current_exe().ok()?;
        kit::icon::in_file(&own.to_string_lossy(), FOLDER, size).or_else(|| kit::icon::load(&std::env::var("SystemRoot").ok()?, size))
    }
}

/// Turns the yellow of Windows' folders white, and leaves what is painted on them.
fn bleach(folder: &mut Sprite) {
    repaint(folder, |_, [r, g, b]| {
        let (most, least) = (r.max(g), b);
        let yellow = ramp(r - b, 40.0, 90.0) * ramp(g - b, 20.0, 50.0) * ramp(r - g, -10.0, 5.0);
        let white = (most * 0.55 + (r + g + least) / 3.0 * 0.45).min(250.0);
        [r, g, b].map(|c| c + (white - c) * yellow)
    });
}

/// True for a picture that is mostly white paper.
fn is_paper(picture: &Sprite) -> bool {
    let solid = picture.px.iter().filter(|p| **p >> 24 > 200);
    let (paper, all) = solid.fold((0, 0), |(paper, all), p| {
        let darkest = [16, 8, 0].map(|shift| p >> shift & 255).into_iter().min().unwrap_or(0);
        (paper + (darkest > 190 && spread(*p) < 26) as u32, all + 1)
    });
    paper * 2 > all
}

/// The same picture in black.
fn at_night(day: &Sprite) -> Sprite {
    let mut night = Sprite::new(day.size, day.px.clone());
    let labels = labels(day);
    repaint(&mut night, |at, colour| {
        let [r, g, b] = colour;
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let grey = (1.0 - ramp(most - least, 24.0, 70.0)) * !labels[at] as u8 as f32;
        let light = (r + g + b) / 3.0;
        colour.map(|c| c + (30.0 + (255.0 - light) * 0.8 + (c - light) * 0.6 - c) * grey)
    });
    night
}

/// Marks white letters on a coloured label, which have to stay white: they are shut in by colour,
/// and there is more of them than of the holes in a coloured sign.
fn labels(picture: &Sprite) -> Vec<bool> {
    let side = picture.size;
    let colourful: Vec<bool> = picture.px.iter().map(|p| spread(*p) > 70).collect();
    let mut open = vec![false; side * side];
    let mut next: Vec<usize> = (0..side).flat_map(|i| [i, (side - 1) * side + i, i * side, i * side + side - 1]).collect();
    while let Some(at) = next.pop() {
        if colourful[at] || std::mem::replace(&mut open[at], true) {
            continue;
        }
        let (x, y) = (at % side, at / side);
        next.extend([(x > 0, at.wrapping_sub(1)), (x + 1 < side, at + 1), (y > 0, at.wrapping_sub(side)), (y + 1 < side, at + side)]
            .into_iter().filter(|(inside, _)| *inside).map(|(_, at)| at));
    }
    let shut_in: Vec<bool> = open.iter().zip(&colourful).map(|(open, colourful)| !open && !colourful).collect();
    let count = |marks: &[bool]| marks.iter().filter(|mark| **mark).count();
    if count(&shut_in) * 10 > count(&colourful) { shut_in } else { vec![false; side * side] }
}

/// How far a colour is from grey, 0 to 255.
fn spread(p: u32) -> u32 {
    let [r, g, b] = [16, 8, 0].map(|shift| p >> shift & 255);
    r.max(g).max(b) - r.min(g).min(b)
}

/// 0 up to `from`, 1 from `to` on.
fn ramp(value: f32, from: f32, to: f32) -> f32 {
    ((value - from) / (to - from)).clamp(0.0, 1.0)
}

/// Changes the colours of a picture without touching how solid each pixel is.
fn repaint(picture: &mut Sprite, paint: impl Fn(usize, [f32; 3]) -> [f32; 3]) {
    for (at, p) in picture.px.iter_mut().enumerate().filter(|(_, p)| **p >> 24 > 0) {
        let alpha = *p >> 24;
        let solid = alpha as f32 / 255.0;
        let colour = [16, 8, 0].map(|shift| ((*p >> shift & 255) as f32 / solid).min(255.0));
        *p = paint(at, colour).iter().fold(alpha, |all, c| all << 8 | (c.clamp(0.0, 255.0) * solid + 0.5) as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(colour: u32) -> Sprite {
        Sprite::new(4, vec![colour; 16])
    }

    #[test]
    fn paper_turns_black_and_colours_stay() {
        let mut page = plain(0xFFFA_FAFA);
        page.px[5] = 0xFF00_78D4;
        page.px[6] = 0x8080_8080;
        let night = at_night(&page);
        assert!(is_paper(&page) && night.px[0] & 255 < 45 && night.px[0] >> 24 == 255);
        assert_eq!(night.px[5], page.px[5]);
        assert!(night.px[6] >> 24 == 0x80 && night.px[6] & 255 < 0x20);
        assert!(!is_paper(&plain(0xFFFF_7A1A)) && !is_paper(&plain(0)));
    }

    #[test]
    fn white_letters_on_a_label_stay_white() {
        let mut page = Sprite::new(48, vec![0xFFFA_FAFA; 48 * 48]);
        for at in (24 * 48..40 * 48).filter(|at| !(20..32).contains(&(at % 48)) || !(26 * 48..38 * 48).contains(at)) {
            page.px[at] = 0xFFE5_1C1C;
        }
        let night = at_night(&page);
        assert_eq!(night.px[32 * 48 + 21], 0xFFFA_FAFA);
        assert!(night.px[8 * 48 + 21] & 255 < 45);
    }

    #[test]
    fn yellow_folders_turn_white_and_blue_ones_stay() {
        let (mut yellow, mut blue) = (plain(0xFFFF_E084), plain(0xFF2F_8FE0));
        bleach(&mut yellow);
        bleach(&mut blue);
        let [r, g, b] = [16, 8, 0].map(|shift| yellow.px[0] >> shift & 255);
        assert!(r > 220 && r == g && g == b, "{r} {g} {b}");
        assert_eq!(blue.px[0], 0xFF2F_8FE0);
    }
}
