//! Plays a film: one thread for its pictures, one for its sound.

use crate::card::smaller;
use crate::clip::{with_films, Clip, Sound};
use crate::grab::Shot;
use crate::press::SECOND;
use kit::sound::{default_id, join_audio, Frame, Speaker};
use kit::Win;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::Foundation::HWND;

/// What the player tells its window.
pub const SHOWN: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 51;
pub const ENDED: u32 = SHOWN + 1;
pub const FAILED: u32 = SHOWN + 2;

enum Order {
    /// The picture that is seen at this moment.
    Look(i64),
    Play(i64, i64),
    Stop,
    Room(i32, i32),
}

pub struct Player {
    orders: Sender<Order>,
    shown: Arc<Mutex<Option<Shot>>>,
    playing: Option<Arc<AtomicBool>>,
    path: PathBuf,
}

/// A window handle that another thread may post to.
#[derive(Clone, Copy)]
pub struct Bell(isize);

impl Bell {
    pub fn of(win: Win) -> Self {
        Self(win.hwnd.0 as isize)
    }

    pub fn ring(self, message: u32, number: usize) {
        Win { hwnd: HWND(self.0 as *mut _) }.post(message, number, 0);
    }
}

impl Player {
    pub fn start(path: &Path, bell: Bell) -> Self {
        let (orders, given) = channel();
        let shown = Arc::new(Mutex::new(None));
        let (own, to) = (path.to_path_buf(), shown.clone());
        std::thread::spawn(move || {
            if with_films(|| run(&own, &given, &to, bell)).is_err() {
                bell.ring(FAILED, 0);
            }
        });
        Self { orders, shown, playing: None, path: path.into() }
    }

    /// How large the pictures have to be.
    pub fn room(&self, w: i32, h: i32) {
        let _ = self.orders.send(Order::Room(w, h));
    }

    pub fn look(&mut self, at: i64) {
        self.hush();
        let _ = self.orders.send(Order::Look(at));
    }

    pub fn play(&mut self, from: i64, to: i64) {
        self.hush();
        let _ = self.orders.send(Order::Play(from, to));
        let on = Arc::new(AtomicBool::new(true));
        let (path, still_on) = (self.path.clone(), on.clone());
        std::thread::spawn(move || {
            let _ = with_films(|| sound(&path, from, to, &still_on));
        });
        self.playing = Some(on);
    }

    pub fn stop(&mut self) {
        self.hush();
        let _ = self.orders.send(Order::Stop);
    }

    fn hush(&mut self) {
        self.playing.take().iter().for_each(|on| on.store(false, Relaxed));
    }

    /// The newest picture, if there is one that was not fetched yet.
    pub fn newest(&self) -> Option<Shot> {
        self.shown.lock().unwrap_or_else(|broken| broken.into_inner()).take()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.hush();
    }
}

fn run(path: &Path, orders: &Receiver<Order>, to: &Mutex<Option<Shot>>, bell: Bell) -> Result<()> {
    let clip = Clip::open(path)?;
    let mut room = clip.size();
    let show = |shot: &Shot, room: (i32, i32)| {
        let small = if room == (shot.w, shot.h) { shot.clone() } else { Shot { w: room.0, h: room.1, px: smaller(shot, room.0, room.1, 0.0) } };
        *to.lock().unwrap_or_else(|broken| broken.into_inner()) = Some(small);
        bell.ring(SHOWN, 0);
    };
    let mut last: Option<Shot> = None;
    let mut waiting = None;
    loop {
        let Some(order) = waiting.take().or_else(|| orders.recv().ok()) else { return Ok(()) };
        match order {
            Order::Stop => {}
            Order::Room(w, h) => {
                room = (w.max(1), h.max(1));
                last.iter().for_each(|shot| show(shot, room));
            }
            Order::Look(at) => {
                clip.go(at)?;
                let mut best = None;
                while let Some((time, shot)) = clip.next()? {
                    if time > at && best.is_some() {
                        break;
                    }
                    if best.is_none() {
                        // Something close is there at once, the right one a moment later.
                        show(&shot, room);
                    }
                    best = Some(shot);
                    waiting = orders.try_recv().ok();
                    if waiting.is_some() {
                        break;
                    }
                }
                best.iter().for_each(|shot| show(shot, room));
                last = best.or(last);
            }
            Order::Play(from, to) => {
                clip.go(from)?;
                let mut start = None;
                let mut next = clip.next()?;
                while waiting.is_none() {
                    let Some((at, shot)) = next.take().filter(|(at, _)| *at < to) else { break };
                    let begun = *start.get_or_insert_with(Instant::now);
                    let due = begun + Duration::from_nanos((at - from).max(0) as u64 * 100);
                    while waiting.is_none() && Instant::now() < due {
                        let wait = due.saturating_duration_since(Instant::now()).min(Duration::from_millis(40));
                        waiting = orders.recv_timeout(wait).ok();
                    }
                    waiting = waiting.or_else(|| orders.try_recv().ok());
                    if let Some(Order::Room(w, h)) = waiting {
                        (room, waiting) = ((w.max(1), h.max(1)), None);
                    }
                    // Whatever comes too late to be seen is skipped.
                    if at >= from && due.elapsed() < Duration::from_millis(60) {
                        show(&shot, room);
                    }
                    last = Some(shot);
                    if waiting.is_none() {
                        next = clip.next()?;
                    }
                }
                if waiting.is_none() {
                    let left = start.map_or(Duration::ZERO, |start| (start + Duration::from_nanos((to - from).max(0) as u64 * 100)).saturating_duration_since(Instant::now()));
                    waiting = orders.recv_timeout(left).ok();
                }
                if waiting.is_none() {
                    bell.ring(ENDED, 0);
                }
            }
        }
    }
}

fn sound(path: &Path, from: i64, to: i64, on: &AtomicBool) -> Result<()> {
    let sound = Sound::open(path)?;
    let mut left = ((to - from) * kit::sound::RATE as i64 / SECOND).max(0) as usize;
    let mut ready = std::collections::VecDeque::new();
    let begins = sound.go(from)?;
    if let Some((at, frames)) = begins {
        let early = ((from - at).max(0) * kit::sound::RATE as i64 / SECOND) as usize;
        ready.extend(frames.into_iter().skip(early));
    }
    join_audio();
    let speaker = Speaker::open(&default_id(false).unwrap_or_default())?;
    while on.load(Relaxed) && left > 0 {
        while ready.len() < 4800 {
            let Some((_, frames)) = sound.next()? else { break };
            ready.extend(frames);
        }
        if ready.is_empty() {
            break;
        }
        speaker.play(|room| {
            for frame in room {
                *frame = if left > 0 { ready.pop_front().unwrap_or_default() } else { Frame::default() };
                left = left.saturating_sub(1);
            }
        })?;
    }
    Ok(())
}
