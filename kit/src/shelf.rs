//! Icons of programs, read on a thread of their own so a window never waits for the disk.

use crate::canvas::Sprite;
#[cfg(windows)]
use crate::art;
use crate::{icon, scale};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Before the path of any file or folder: it then gets the picture that the system shows for it, whatever it is.
pub const FILE: &str = "file:";
/// Before the path of a film or a song whose frame or cover is wanted, and nothing else in its place.
pub const FRAME: &str = "frame:";

/// A program's path, and its icon if it has one.
type Found = (String, Option<Sprite>);

#[derive(Clone, Copy)]
pub enum Icon<'a> {
    Coming,
    Missing,
    Ready(&'a Sprite),
}

pub struct Shelf {
    /// In real pixels, enough for the largest screen.
    size: i32,
    /// The outer None is an icon on its way, the inner one a program without any.
    icons: HashMap<String, Option<Option<Sprite>>>,
    coming: usize,
    loader: Option<(Sender<String>, Receiver<Found>)>,
}

impl Shelf {
    pub fn new(size: i32) -> Self {
        let size = (size as f32 * scale::largest()).round() as i32;
        Self { size, icons: HashMap::new(), coming: 0, loader: None }
    }

    pub fn get(&mut self, path: &str) -> Icon<'_> {
        if !self.icons.contains_key(path) {
            self.icons.insert(path.into(), None);
            self.coming += 1;
            let size = self.size;
            let (wanted, _) = self.loader.get_or_insert_with(|| start(size));
            let _ = wanted.send(path.into());
        }
        match &self.icons[path] {
            None => Icon::Coming,
            Some(None) => Icon::Missing,
            Some(Some(icon)) => Icon::Ready(icon),
        }
    }

    /// Takes in what has arrived. Returns true while more is on its way, so that a window keeps drawing until it
    /// has them all.
    pub fn collect(&mut self) -> bool {
        if let Some((_, ready)) = &self.loader {
            for (path, icon) in ready.try_iter() {
                self.icons.insert(path, Some(icon));
                self.coming -= 1;
            }
        }
        self.is_waiting()
    }

    /// Looks at this one anew the next time.
    pub fn forget(&mut self, path: &str) {
        if self.icons.get(path).is_some_and(Option::is_some) {
            self.icons.remove(path);
        }
    }

    /// Forgets every other one.
    pub fn keep(&mut self, paths: &[String]) {
        self.icons.retain(|path, icon| icon.is_none() || paths.contains(path));
    }

    /// Whether icons are on their way, also those that were only asked for while drawing.
    pub fn is_waiting(&self) -> bool {
        self.coming > 0
    }
}

fn is_picture(path: &str) -> bool {
    let kind = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    // Windows itself makes no pictures of drawings.
    if cfg!(not(windows)) && ["svg", "svgz"].contains(&kind.as_str()) {
        return true;
    }
    ["png", "jpg", "jpeg", "jfif", "gif", "bmp", "webp", "tif", "tiff", "heic", "heif", "avif", "jxl", "dng", "cr2", "nef", "arw"].contains(&kind.as_str())
}

fn start(size: i32) -> (Sender<String>, Receiver<Found>) {
    let ((wanted, paths), (done, ready)) = (channel::<String>(), channel());
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        for path in paths {
            // Apps from the Store have no program file with an icon in it, and a picture shows itself.
            let icon = match &*path {
                file if file.starts_with(FILE) => {
                    let file = &file[FILE.len()..];
                    let small = is_picture(file).then(|| icon::thumbnail(file, size)).flatten();
                    small.or_else(|| icon::load(file, size))
                }
                film if film.starts_with(FRAME) => icon::thumbnail(&film[FRAME.len()..], size),
                #[cfg(windows)]
                own if own.starts_with(art::MARK) => art::load(own),
                app if app.starts_with("shell:") => icon::load(app, size),
                picture if is_picture(picture) => icon::thumbnail(picture, size),
                program => icon::of_program(program, size),
            };
            if done.send((path, icon)).is_err() {
                break;
            }
        }
    });
    (wanted, ready)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn icons_arrive_and_missing_ones_do_not_keep_a_window_awake() {
        let mut shelf = Shelf::new(32);
        assert!(!shelf.collect(), "nothing was asked for");
        let paths = ["C:\\Windows\\explorer.exe", "C:\\nothing\\here.exe", "", "file:C:\\Windows", "file:C:\\nothing here", "file:C:\\Windows\\explorer.exe\\inside.txt"];
        assert!(paths.iter().all(|path| matches!(shelf.get(path), Icon::Coming)));
        let start = Instant::now();
        while shelf.collect() {
            assert!(start.elapsed() < Duration::from_secs(10), "still waiting");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(matches!(shelf.get(paths[0]), Icon::Ready(icon) if icon.size == 32));
        assert!(matches!(shelf.get(paths[1]), Icon::Missing) && matches!(shelf.get(paths[2]), Icon::Missing));
        assert!(matches!(shelf.get(paths[3]), Icon::Ready(_)), "a folder");
        assert!(matches!(shelf.get(paths[4]), Icon::Missing), "a file that is gone");
        assert!(matches!(shelf.get(paths[5]), Icon::Ready(_)), "what is in an archive looks like its kind");
        shelf.keep(&[paths[3].into()]);
        assert!(matches!(shelf.get(paths[3]), Icon::Ready(_)) && matches!(shelf.get(paths[0]), Icon::Coming));
    }
}
