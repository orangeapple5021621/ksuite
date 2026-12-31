//! Looks through a camera, on a thread of its own.

use crate::film::Film;
use crate::frame::{Colours, Frame, Sight};
use kit::film::{attributes, go, read, Lie, Read, VIDEO};
use kit::tape::{with_media, Ear};
use kit::Win;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{Error, Interface, Result, HSTRING, PWSTR};
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;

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
    fn size(self) -> u32 {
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

/// Those that are plugged in.
pub fn cameras() -> Vec<Camera> {
    let text = |camera: &IMFActivate, key| unsafe {
        let (mut text, mut long) = (PWSTR::null(), 0);
        camera.GetAllocatedString(key, &mut text, &mut long).ok()?;
        let own = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        own
    };
    let all = with_media(|| Ok(plugged_in()?.iter().filter_map(|camera| Some(Camera { name: text(camera, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)?, link: text(camera, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)? })).collect()));
    all.unwrap_or_default()
}

fn plugged_in() -> Result<Vec<IMFActivate>> {
    unsafe {
        let wanted = attributes(1)?;
        wanted.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        let (mut first, mut count) = (std::ptr::null_mut(), 0);
        MFEnumDeviceSources(&wanted, &mut first, &mut count)?;
        let all = (0..count as usize).filter_map(|i| (*first.add(i)).take()).collect();
        CoTaskMemFree(Some(first.cast()));
        Ok(all)
    }
}

/// Ends the camera's work, so that its light goes out at once.
struct Lens(Option<IMFMediaSource>);

impl Drop for Lens {
    fn drop(&mut self) {
        self.0.iter().for_each(|source| _ = unsafe { source.Shutdown() });
    }
}

fn open(source: &Source) -> Result<(IMFSourceReader, Lens)> {
    unsafe {
        let ways = attributes(2)?;
        ways.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        ways.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        match source {
            Source::Film(path) => Ok((MFCreateSourceReaderFromURL(&HSTRING::from(path.as_path()), &ways)?, Lens(None))),
            Source::Camera(link) => {
                let wanted = attributes(2)?;
                wanted.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
                wanted.SetString(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &HSTRING::from(link))?;
                let source = MFCreateDeviceSource(&wanted)?;
                let lens = Lens(Some(source.clone()));
                Ok((MFCreateSourceReaderFromMediaSource(&source, &ways)?, lens))
            }
        }
    }
}

/// All that a camera offers, the largest first. Each size only in its fastest way.
fn qualities(reader: &IMFSourceReader) -> Vec<(Quality, IMFMediaType)> {
    let about = |kind: &IMFMediaType| unsafe {
        let (size, speed) = (kind.GetUINT64(&MF_MT_FRAME_SIZE).ok()?, kind.GetUINT64(&MF_MT_FRAME_RATE).ok()?);
        let speed = (speed >> 32) as f32 / (speed as u32).max(1) as f32;
        Some(Quality { w: (size >> 32) as u32, h: size as u32, speed: speed.round() as u32 })
    };
    let kinds = (0..).map_while(|i| unsafe { reader.GetNativeMediaType(VIDEO, i).ok() });
    let mut all: Vec<(Quality, IMFMediaType)> = kinds.filter_map(|kind| Some((about(&kind)?, kind))).collect();
    // Of equals the first is taken, which is the one that the camera does best.
    all.sort_by_key(|(quality, _)| std::cmp::Reverse((quality.size(), quality.w, quality.speed)));
    all.dedup_by_key(|(quality, _)| (quality.w, quality.h));
    all
}

/// The largest picture that still moves well.
fn best(all: &[Quality]) -> Option<usize> {
    const ENOUGH: u32 = 1920 * 1080;
    let smooth = |quality: &Quality| quality.speed >= 24;
    let find = |wanted: &dyn Fn(&Quality) -> bool| all.iter().position(wanted);
    find(&|quality| smooth(quality) && quality.size() <= ENOUGH).or_else(|| find(&smooth)).or((!all.is_empty()).then_some(0))
}

fn look(source: &Source, wanted: Option<Quality>, shared: &Shared, orders: &Receiver<Order>, say: &impl Fn(News), ring: &impl Fn()) -> Result<()> {
    const CODES: Duration = Duration::from_millis(500);
    let (reader, _lens) = open(source)?;
    let all = qualities(&reader);
    let names: Vec<Quality> = all.iter().map(|(quality, _)| *quality).collect();
    let at = names.iter().position(|own| Some(*own) == wanted).or_else(|| best(&names)).ok_or(Error::from(E_FAIL))?;
    let quality = names[at];
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(VIDEO, true)?;
        reader.cast::<IMFSourceReaderEx>()?.SetNativeMediaType(VIDEO, &all[at].1)?;
        let plain = MFCreateMediaType()?;
        plain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        plain.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        reader.SetCurrentMediaType(VIDEO, None, &plain)?;
    }
    let (mut lie, mut colours) = (Lie::of(&reader, 1)?, Colours::of(&reader, quality.h as i32)?);
    say(News::On(quality, names));
    let (mut film, mut photo): (Option<(PathBuf, Film)>, Option<PathBuf>) = (None, None);
    let (mut looked, mut code, mut begin) = (Instant::now(), None, None);
    while !shared.stop.load(Relaxed) {
        let next = read(&reader, VIDEO);
        for order in orders.try_iter() {
            match order {
                Order::Photo(path) => photo = Some(path),
                Order::Film(path, ear) if film.is_none() => {
                    let kind = unsafe { reader.GetCurrentMediaType(VIDEO)? };
                    match folder_of(&path).and_then(|()| Film::begin(&path, &kind, lie.size, quality.speed.max(1), ear)) {
                        Ok(new) => {
                            say(News::Films(new.has_sound()));
                            film = Some((path, new));
                        }
                        Err(error) => say(News::Kept(path, Err(error))),
                    }
                }
                Order::Film(..) => {}
                Order::Pause(on) => film.iter_mut().for_each(|(_, film)| film.pause(on)),
                Order::EndFilm => film.take().into_iter().for_each(|(path, film)| say(News::Kept(path, film.finish()))),
            }
        }
        let (at, sample) = match next {
            Ok(Read::Sample(at, sample, is_new)) => {
                if is_new {
                    (lie, colours) = (Lie::of(&reader, 1)?, Colours::of(&reader, quality.h as i32)?);
                }
                (at, sample)
            }
            Ok(Read::Nothing) => continue,
            // A film starts over, and a camera does not end.
            Ok(Read::End) if matches!(source, Source::Film(_)) => {
                go(&reader, 0)?;
                begin = None;
                continue;
            }
            other => {
                film.take().into_iter().for_each(|(path, film)| say(News::Kept(path, film.finish())));
                return other.and(Err(E_FAIL.into()));
            }
        };
        if matches!(source, Source::Film(_)) {
            let begin = *begin.get_or_insert_with(|| Instant::now() - Duration::from_nanos(at.max(0) as u64 * 100));
            std::thread::sleep((begin + Duration::from_nanos(at.max(0) as u64 * 100)).saturating_duration_since(Instant::now()));
        }
        with_bytes(&sample, |bytes| {
            let frame = Frame { bytes, lie, colours };
            let room = shared.room.load(Relaxed);
            let room = ((room >> 32) as usize, room as u32 as usize);
            // A picture nobody has fetched yet needs no successor.
            if room.0 > 0 && room.1 > 0 && shared.sight.lock().unwrap().is_none() {
                let sight = frame.seen(frame.fitted(room));
                *shared.sight.lock().unwrap() = Some(sight);
                ring();
            }
            if let Some(path) = photo.take() {
                let sight = frame.seen(frame.size());
                let kept = folder_of(&path).and_then(|()| keep(&path, sight));
                say(News::Kept(path, kept));
            }
            if film.is_none() && looked.elapsed() > CODES {
                looked = Instant::now();
                let now = frame.code();
                if now != code {
                    code = now;
                    say(News::Code(code.clone()));
                }
            }
        })?;
        if let Some((path, own)) = &mut film {
            shared.filmed.store(own.seconds(), Relaxed);
            if let Err(error) = own.add(&sample) {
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

fn with_bytes(sample: &IMFSample, job: impl FnOnce(&[u8])) -> Result<()> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut first, mut long) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut first, None, Some(&mut long))?;
        job(std::slice::from_raw_parts(first, long as usize));
        buffer.Unlock()
    }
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
