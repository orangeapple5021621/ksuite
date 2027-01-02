//! Cameras as Linux has them. Films are pressed by `ffmpeg`, if it is installed.

mod driver;
mod matroska;
mod plain;
mod reel;

use crate::eye::{best, Camera, Quality, Source};
use crate::frame::Frame;
use driver::{Abilities, Buffer, Format};
pub use reel::Reel;
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::fd::OwnedFd;
use rustix::fs::{open, Mode, OFlags};
use rustix::io::Errno;
use rustix::mm::{mmap, munmap, MapFlags, ProtFlags};
use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{Error, Result};

const NO_FILMS: &str = "Films need the program ffmpeg, which is not installed";

/// What is in the way of films.
pub fn lacks() -> Option<&'static str> {
    kit::ffmpeg::find("ffmpeg").is_none().then_some(NO_FILMS)
}

pub fn words(error: &Error) -> String {
    error.to_string()
}

/// Why a camera does not start, and whether that can be changed in the settings.
pub fn reason(error: &Error) -> (String, bool) {
    let why = match error.downcast_ref::<Errno>() {
        Some(&Errno::ACCESS | &Errno::PERM) => "This user may not use cameras".into(),
        Some(&Errno::BUSY) => "Another program is using the camera".into(),
        Some(&Errno::NODEV | &Errno::NOENT | &Errno::NXIO) => "The camera was unplugged".into(),
        _ => format!("The camera does not start: {error}"),
    };
    (why, false)
}

fn at(link: &Path) -> rustix::io::Result<OwnedFd> {
    open(link, OFlags::RDWR | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty())
}

/// Those that are plugged in.
pub fn cameras() -> Vec<Camera> {
    let names = std::fs::read_dir("/sys/class/video4linux").into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
    let mut places: Vec<(u32, String)> = names.filter_map(|name| Some((name.strip_prefix("video")?.parse().ok()?, name))).collect();
    places.sort();
    let links: Vec<(PathBuf, PathBuf)> = std::fs::read_dir("/dev/v4l/by-id").into_iter().flatten().flatten().filter_map(|entry| Some((entry.path().canonicalize().ok()?, entry.path()))).collect();
    let one = |(_, name): (u32, String)| {
        let node = Path::new("/dev").join(&name);
        match at(&node) {
            Ok(camera) => {
                let is_one = Abilities::of(&camera).is_ok_and(|able| able.sends_pictures()) && driver::kinds(&camera).iter().any(|kind| plain::KINDS.contains(kind));
                is_one.then_some(())?;
            }
            // It is there, and looking through it says what is wrong.
            Err(Errno::ACCESS | Errno::BUSY) => {}
            Err(_) => return None,
        }
        let told = std::fs::read_to_string(Path::new("/sys/class/video4linux").join(&name).join("name")).unwrap_or(name);
        // The number of a camera changes when it is plugged in again, but not what it is called there.
        let link = links.iter().find(|(own, _)| *own == node).map_or(node, |(_, link)| link.clone());
        Some(Camera { name: titled(told.trim()), link: link.to_string_lossy().into_owned() })
    };
    places.into_iter().filter_map(one).collect()
}

/// Many say their name twice, the second time cut off: `Integrated Camera: Integrated C`.
fn titled(name: &str) -> String {
    name.split_once(": ").filter(|(first, second)| first.starts_with(second) || second.starts_with(first)).map_or(name, |(first, _)| first).into()
}

/// How a camera can send pictures of one size.
#[derive(Clone, Copy)]
struct Way {
    quality: Quality,
    code: [u8; 4],
    between: Option<(u32, u32)>,
}

/// All that a camera offers, the largest first. Each size only in its fastest way.
fn ways(camera: &OwnedFd) -> Vec<Way> {
    let speed_of = |between: Option<(u32, u32)>| between.map_or(30, |(seconds, pictures)| (pictures as f32 / seconds as f32).round() as u32);
    let way = |code, (w, h), between| Way { quality: Quality { w, h, speed: speed_of(between) }, code, between };
    let told = driver::kinds(camera);
    let known = plain::KINDS.into_iter().filter(|kind| told.contains(kind));
    let mut all: Vec<Way> = known.flat_map(|code| driver::sizes(camera, code).into_iter().map(move |size| (code, size))).map(|(code, size)| way(code, size, driver::speed(camera, code, size))).collect();
    if all.is_empty() {
        // Some only have the one that they begin with.
        all.extend(driver::format(camera).ok().filter(|format| plain::KINDS.contains(&format.code)).map(|format| way(format.code, (format.w, format.h), None)));
    }
    all.sort_by_key(|way| Reverse((way.quality.size(), way.quality.w, way.quality.speed)));
    all.dedup_by_key(|way| (way.quality.w, way.quality.h));
    all
}

/// Memory of the driver that it writes pictures into.
struct Mapped {
    first: *mut std::ffi::c_void,
    long: usize,
}

impl Mapped {
    fn new(camera: &OwnedFd, at: u32) -> rustix::io::Result<Self> {
        let (place, long) = Buffer::place(camera, at)?;
        let first = unsafe { mmap(std::ptr::null_mut(), long, ProtFlags::READ | ProtFlags::WRITE, MapFlags::SHARED, camera, place) }?;
        Ok(Self { first, long })
    }

    /// Only while the driver does not write into it.
    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.first.cast(), self.long) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        let _ = unsafe { munmap(self.first, self.long) };
    }
}

/// Only one can look through a camera, and whoever did so a moment ago may still be letting go of it.
fn once_free<T>(job: impl Fn() -> rustix::io::Result<T>) -> rustix::io::Result<T> {
    const PATIENCE: Duration = Duration::from_millis(1500);
    let begin = Instant::now();
    loop {
        match job() {
            Err(Errno::BUSY) if begin.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(50)),
            other => return other,
        }
    }
}

/// A camera that is on.
pub struct Lens {
    pub quality: Quality,
    pub all: Vec<Quality>,
    format: Format,
    camera: OwnedFd,
    memory: Vec<Mapped>,
    /// The picture that was asked for last, as this program works with it, and whether it is that.
    plain: (Vec<u8>, bool),
    heard: Instant,
}

/// A picture as the camera has sent it.
pub struct Shot {
    bytes: Vec<u8>,
}

impl Lens {
    pub fn open(source: &Source, wanted: Option<Quality>) -> Result<Self> {
        /// So many pictures may wait while this program is busy.
        const WAITING: u32 = 4;
        let Source::Camera(link) = source else { return Err("Only a camera can be looked through".into()) };
        let camera = at(Path::new(link))?;
        let ways = ways(&camera);
        let all: Vec<Quality> = ways.iter().map(|way| way.quality).collect();
        let way = ways[all.iter().position(|own| Some(*own) == wanted).or_else(|| best(&all)).ok_or("It has no pictures that can be read here")?];
        let format = once_free(|| driver::set_format(&camera, way.code, (way.quality.w, way.quality.h)))?;
        if format.code != way.code {
            return Err("It sends other pictures than it said".into());
        }
        // Without this it keeps a speed of its own.
        let _ = way.between.map(|between| driver::set_speed(&camera, between));
        let count = driver::room(&camera, WAITING)?;
        let memory = (0..count).map(|at| Mapped::new(&camera, at)).collect::<rustix::io::Result<Vec<_>>>()?;
        (0..count).try_for_each(|at| Buffer::give(&camera, at))?;
        driver::turn(&camera, true)?;
        Ok(Self { quality: way.quality, all, format, camera, memory, plain: (Vec::new(), false), heard: Instant::now() })
    }

    /// Waits for the next picture. Nothing means that there is none yet.
    pub fn next(&mut self) -> Result<Option<Shot>> {
        const PATIENCE: Duration = Duration::from_secs(10);
        const WAIT: Timespec = Timespec { tv_sec: 0, tv_nsec: 200_000_000 };
        let none = |lens: &Self| if lens.heard.elapsed() > PATIENCE { Err("The camera is on, but sends no pictures".into()) } else { Ok(None) };
        let mut asked = [PollFd::new(&self.camera, PollFlags::IN)];
        match poll(&mut asked, Some(&WAIT)) {
            Ok(0) | Err(Errno::INTR) => return none(self),
            other => other?,
        };
        let buffer = match Buffer::take(&self.camera) {
            Err(Errno::AGAIN) => return none(self),
            other => other?,
        };
        let sent = self.memory.get(buffer.at as usize).filter(|_| buffer.is_whole()).and_then(|memory| memory.bytes().get(..buffer.used as usize)).map(<[u8]>::to_vec);
        Buffer::give(&self.camera, buffer.at)?;
        let Some(bytes) = sent else { return none(self) };
        (self.heard, self.plain.1) = (Instant::now(), false);
        Ok(Some(Shot { bytes }))
    }

    fn plain(&mut self, shot: &Shot) -> Option<&[u8]> {
        let (bytes, is_done) = &mut self.plain;
        if !*is_done {
            plain::plain(&self.format, &shot.bytes, bytes)?;
            *is_done = true;
        }
        Some(bytes)
    }

    /// Hands the picture to `job`, unless it is damaged.
    pub fn show(&mut self, shot: &Shot, job: impl FnOnce(Frame)) -> Result<()> {
        let (lie, colours) = (plain::lie(&self.format), plain::colours(&self.format));
        if let Some(bytes) = self.plain(shot) {
            job(Frame { bytes, lie, colours });
        }
        Ok(())
    }
}

impl Drop for Lens {
    fn drop(&mut self) {
        let _ = driver::turn(&self.camera, false);
        self.memory.clear();
        let _ = driver::room(&self.camera, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_said_once() {
        assert_eq!(titled("Integrated Camera: Integrated C"), "Integrated Camera");
        assert_eq!(titled("HD Pro Webcam C920"), "HD Pro Webcam C920");
        assert_eq!(titled("Integrated Camera: Integrated I"), "Integrated Camera: Integrated I");
        assert_eq!(titled("Cam Link 4K: Cam Link 4K"), "Cam Link 4K");
        assert_eq!(titled("Front: Infrared"), "Front: Infrared");
    }
}
