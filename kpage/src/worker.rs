//! Two helpers of the window: one waits for scanners, which can take a minute, the other one works on the pages.

use crate::picture::{self, Kind, Page, Seen};
use crate::scanner::{self, Abilities, Choices, Colour, Heard, Known, Scanner, Source};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

pub enum Ask {
    Scanners,
    Open(String),
    /// Quickly and roughly, to see where the page lies.
    Look(Source),
    Scan(Choices),
}

/// What a picture is wanted for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Spot {
    Glass,
    Page(usize),
    /// Among the small ones at the bottom.
    Small(usize),
}

enum Task {
    See { spot: Spot, file: PathBuf, turns: u32, room: (i32, i32) },
    Pack { file: PathBuf, dots: f32 },
    Save { pages: Vec<Page>, to: PathBuf, kind: Kind },
}

pub enum Told {
    Scanners(Result<Vec<Known>, String>),
    Ready(Result<Abilities, String>),
    /// How much of which page is there.
    Part(usize, f32),
    Looked(PathBuf),
    Page(Page),
    /// The scanner is done, or could not go on.
    Over(Option<String>),
    Seen { spot: Spot, turns: u32, room: (i32, i32), seen: Seen },
    Saved(Result<PathBuf, String>),
    Failed(String),
}

type Tell = Arc<dyn Fn(Told) + Send + Sync>;

pub struct Helpers {
    ask: Sender<Ask>,
    work: Sender<Task>,
    pub told: Receiver<Told>,
    stop: Arc<AtomicBool>,
    /// Where pages wait until they are saved.
    folder: PathBuf,
}

impl Helpers {
    /// `bell` is rung after each word that was sent.
    pub fn start(bell: impl Fn() + Send + Sync + 'static) -> Self {
        let ((ask, asked), (work, tasks), (tell, told)) = (channel(), channel(), channel());
        let folder = std::env::temp_dir().join(format!("ksuite scan {}", std::process::id()));
        let tell: Tell = Arc::new(move |word| {
            let _ = tell.send(word);
            bell();
        });
        let stop = Arc::new(AtomicBool::new(false));
        let (place, halt, hand, say) = (folder.clone(), stop.clone(), work.clone(), tell.clone());
        std::thread::spawn(move || Desk { scanner: None, folder: place, stop: halt, work: hand, tell: say, scans: 0 }.serve(asked));
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            tasks.into_iter().for_each(|task| do_task(task, &tell));
        });
        Self { ask, work, told, stop, folder }
    }

    pub fn ask(&self, ask: Ask) {
        self.stop.store(false, Relaxed);
        let _ = self.ask.send(ask);
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn see(&self, spot: Spot, file: &Path, turns: u32, room: (i32, i32)) {
        let _ = self.work.send(Task::See { spot, file: file.into(), turns, room });
    }

    pub fn save(&self, pages: Vec<Page>, to: PathBuf, kind: Kind) {
        let _ = self.work.send(Task::Save { pages, to, kind });
    }
}

impl Drop for Helpers {
    fn drop(&mut self) {
        self.stop();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn do_task(task: Task, tell: &Tell) {
    match task {
        Task::See { spot, file, turns, room } => match picture::see(&file, turns, room) {
            Ok(seen) => tell(Told::Seen { spot, turns, room, seen }),
            // A page that was thrown away meanwhile.
            Err(_) if !file.exists() => {}
            Err(problem) => tell(Told::Failed(problem.to_string())),
        },
        Task::Pack { file, dots } => {
            let packed = file.with_extension("png");
            match picture::pack(&file, &packed, dots) {
                Ok(()) => tell(Told::Page(Page { file: packed, dots, turns: 0 })),
                Err(problem) => tell(Told::Failed(problem.to_string())),
            }
        }
        Task::Save { pages, to, kind } => tell(Told::Saved(picture::save(&pages, &to, kind).map(|()| to).map_err(|problem| problem.to_string()))),
    }
}

struct Desk {
    scanner: Option<(String, Scanner)>,
    folder: PathBuf,
    stop: Arc<AtomicBool>,
    work: Sender<Task>,
    tell: Tell,
    scans: usize,
}

/// Enough to see where a page lies.
const ROUGH: i32 = 100;

/// The fewest dots that are enough.
fn rough(dots: &[i32]) -> Option<i32> {
    dots.iter().copied().filter(|dots| *dots >= ROUGH).min().or(dots.iter().copied().max())
}

impl Desk {
    fn serve(mut self, asked: Receiver<Ask>) {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        for ask in asked {
            let tell = self.tell.clone();
            match ask {
                Ask::Scanners => tell(Told::Scanners(scanner::all().map_err(|problem| scanner::in_words(&problem)))),
                Ask::Open(id) => {
                    self.scanner = None;
                    let opened = Scanner::open(&id);
                    tell(Told::Ready(opened.map(|scanner| self.scanner.insert((id, scanner)).1.can.clone()).map_err(|problem| scanner::in_words(&problem))));
                }
                Ask::Look(source) => {
                    let dots = self.scanner.as_ref().and_then(|(_, scanner)| rough(&scanner.can.bed(source)?.dots));
                    let choices = Choices { source, both_sides: false, colour: Colour::Colour, dots: dots.unwrap_or(ROUGH), area: None };
                    tell(Told::Over(self.read(&choices, true)));
                }
                Ask::Scan(choices) => tell(Told::Over(self.read(&choices, false))),
            }
        }
    }

    /// Returns what went wrong, if anything.
    fn read(&mut self, choices: &Choices, is_look: bool) -> Option<String> {
        self.scans += 1;
        let folder = self.folder.join(self.scans.to_string());
        if let Err(problem) = std::fs::create_dir_all(&folder) {
            return Some(problem.to_string());
        }
        let mut result = self.try_read(choices, &folder, is_look);
        // A scanner that slept or was unplugged has to be opened again.
        if result.as_ref().is_err_and(|problem| !scanner::is_end(problem)) && std::fs::read_dir(&folder).is_ok_and(|mut files| files.next().is_none()) {
            if let Some((id, _)) = self.scanner.take() {
                self.scanner = Scanner::open(&id).ok().map(|scanner| (id, scanner));
                result = self.try_read(choices, &folder, is_look);
            }
        }
        let has_pages = std::fs::read_dir(&folder).is_ok_and(|mut files| files.next().is_some());
        match result {
            Ok(()) => None,
            Err(problem) if scanner::is_end(&problem) && has_pages => None,
            Err(problem) => Some(scanner::in_words(&problem)),
        }
    }

    fn try_read(&self, choices: &Choices, folder: &Path, is_look: bool) -> windows::core::Result<()> {
        let Some((_, scanner)) = &self.scanner else { return Err(windows::Win32::Devices::ImageAcquisition::WIA_ERROR_OFFLINE.into()) };
        let (tell, work, dots) = (self.tell.clone(), std::sync::Mutex::new(self.work.clone()), choices.dots as f32);
        scanner.read(choices, folder, is_look, self.stop.clone(), move |heard| match heard {
            Heard::Part(page, part) => tell(Told::Part(page, part)),
            Heard::Page(file) if is_look => tell(Told::Looked(file)),
            Heard::Page(file) => _ = work.lock().unwrap().send(Task::Pack { file, dots }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_is_quick_but_not_blurred() {
        assert_eq!([&[75, 150, 300][..], &[100, 300], &[50, 75], &[]].map(rough), [Some(150), Some(100), Some(75), None]);
    }
}
