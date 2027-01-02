//! Looks through a camera, on a thread of its own.

use crate::film::Film;
use crate::frame::Sight;
use crate::native::Lens;
use kit::tape::{with_media, Ear};
use kit::Win;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{Error, Result};
use windows::Win32::Foundation::HWND;

#[derive(Clone, PartialEq, Debug)]
pub struct Camera {
    pub name: String,
    pub link: String,
}

/// A size and speed that a camera has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Quality {
    pub w: u32,
    pub h: u32,
    pub speed: u32,
}

impl Quality {
    pub fn size(self) -> u32 {
        self.w * self.h
    }

    /// `1920 x 1080, 30 a second`
    pub fn words(self) -> String {
        format!("{} \u{D7} {}, {} a second", self.w, self.h, self.speed)
    }
}

/// What is looked at.
#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    /// The camera with this link.
    Camera(String),
    /// A film instead, for checks.
    Film(PathBuf),
}

pub enum Order {
    Photo(PathBuf),
    Film(PathBuf, Option<Ear>),
    Pause(bool),
    EndFilm,
}

pub enum News {
    /// The camera is on, in this quality and with these others.
    On(Quality, Vec<Quality>),
    /// A film has begun, and whether it has sound.
    Films(bool),
    /// A photo or film is written, or could not be.
    Kept(PathBuf, Result<()>),
    Code(Option<String>),
    /// The camera is gone, or never came.
    Off(Error),
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// How much room there is for the picture, in the screen's own pixels.
    room: AtomicU64,
    sight: Mutex<Option<Sight>>,
    /// Seconds that are on the film.
    filmed: AtomicU64,
}

pub struct Eye {
    shared: Arc<Shared>,
    orders: Sender<Order>,
    news: Receiver<News>,
}

impl Eye {
    /// Posts `message` to the window whenever there is something new.
    pub fn open(win: Win, message: u32, source: Source, wanted: Option<Quality>) -> Self {
        let (shared, (orders, ordered), (tell, news)) = (Arc::new(Shared::default()), channel(), channel());
        let (own, window) = (shared.clone(), win.hwnd.0 as isize);
        std::thread::spawn(move || {
            let ring = || Win { hwnd: HWND(window as *mut _) }.post(message, 0, 0);
            let say = |news| {
                let _ = tell.send(news);
                ring();
            };
            if let Err(error) = with_media(|| look(&source, wanted, &own, &ordered, &say, &ring)) {
                say(News::Off(error));
            }
        });
        Self { shared, orders, news }
    }

    pub fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    pub fn news(&self) -> Option<News> {
        self.news.try_recv().ok()
    }

    pub fn room(&self, w: usize, h: usize) {
        self.shared.room.store((w as u64) << 32 | h as u64, Relaxed);
    }

    pub fn sight(&self) -> Option<Sight> {
        self.shared.sight.lock().unwrap().take()
    }

    pub fn filmed(&self) -> u64 {
        self.shared.filmed.load(Relaxed)
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
    }
}

/// The largest picture that still moves well.
pub fn best(all: &[Quality]) -> Option<usize> {
    const ENOUGH: u32 = 1920 * 1080;
    let smooth = |quality: &Quality| quality.speed >= 24;
    let find = |wanted: &dyn Fn(&Quality) -> bool| all.iter().position(wanted);
    find(&|quality| smooth(quality) && quality.size() <= ENOUGH).or_else(|| find(&smooth)).or((!all.is_empty()).then_some(0))
}

/// What a camera shows until it is turned off, and what becomes of that.
fn look(source: &Source, wanted: Option<Quality>, shared: &Shared, orders: &Receiver<Order>, say: &impl Fn(News), ring: &impl Fn()) -> Result<()> {
    const CODES: Duration = Duration::from_millis(500);
    let mut lens = Lens::open(source, wanted)?;
    say(News::On(lens.quality, lens.all.clone()));
    let (mut film, mut photo): (Option<(PathBuf, Film)>, Option<PathBuf>) = (None, None);
    let (mut looked, mut code) = (Instant::now(), None);
    while !shared.stop.load(Relaxed) {
        let next = lens.next();
        for order in orders.try_iter() {
            match order {
                Order::Photo(path) => photo = Some(path),
                Order::Film(path, ear) if film.is_none() => match folder_of(&path).and_then(|()| Film::begin(&path, &lens, ear)) {
                    Ok(new) => {
                        say(News::Films(new.has_sound()));
                        film = Some((path, new));
                    }
                    Err(error) => say(News::Kept(path, Err(error))),
                },
                Order::Film(..) => {}
                Order::Pause(on) => film.iter_mut().for_each(|(_, film)| film.pause(on)),
                Order::EndFilm => film.take().into_iter().for_each(|(path, film)| say(News::Kept(path, film.finish()))),
            }
        }
        let shot = match next {
            Ok(Some(shot)) => shot,
            Ok(None) => continue,
            Err(error) => {
                film.take().into_iter().for_each(|(path, film)| say(News::Kept(path, film.finish())));
                return Err(error);
            }
        };
        let room = shared.room.load(Relaxed);
        let room = ((room >> 32) as usize, room as u32 as usize);
        // A picture nobody has fetched yet needs no successor.
        let is_seen = room.0 > 0 && room.1 > 0 && shared.sight.lock().unwrap().is_none();
        let is_read = film.is_none() && looked.elapsed() > CODES;
        if is_seen || is_read || photo.is_some() {
            lens.show(&shot, |frame| {
                if is_seen {
                    let sight = frame.seen(frame.fitted(room));
                    *shared.sight.lock().unwrap() = Some(sight);
                    ring();
                }
                if let Some(path) = photo.take() {
                    let sight = frame.seen(frame.size());
                    let kept = folder_of(&path).and_then(|()| keep(&path, sight));
                    say(News::Kept(path, kept));
                }
                if is_read {
                    looked = Instant::now();
                    let now = frame.code();
                    if now != code {
                        code = now;
                        say(News::Code(code.clone()));
                    }
                }
            })?;
        }
        if let Some((path, own)) = &mut film {
            shared.filmed.store(own.seconds(), Relaxed);
            if let Err(error) = own.add(&mut lens, &shot) {
                say(News::Kept(path.clone(), Err(error)));
                film = None;
            }
        }
    }
    film.map_or(Ok(()), |(path, film)| {
        say(News::Kept(path, film.finish()));
        Ok(())
    })
}

fn folder_of(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path.parent().unwrap_or(path)).map_err(Error::from)
}

fn keep(path: &Path, sight: Sight) -> Result<()> {
    let found = kpaint::files::Found { w: sight.w, h: sight.h, px: sight.px, dpi: 96.0 };
    kpaint::files::keep(path, &found).map_err(Error::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_quality_moves_well() {
        let quality = |w, h, speed| Quality { w, h, speed };
        assert_eq!(best(&[quality(3840, 2160, 30), quality(1920, 1080, 30), quality(1280, 720, 60)]), Some(1));
        assert_eq!(best(&[quality(2592, 1944, 5), quality(1280, 720, 30)]), Some(1));
        assert_eq!(best(&[quality(3840, 2160, 30)]), Some(0));
        assert_eq!((best(&[quality(640, 480, 10)]), best(&[])), (Some(0), None));
    }
}
