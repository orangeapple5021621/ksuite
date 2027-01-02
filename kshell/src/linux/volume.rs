//! The main volume and that of every program. The sound server says when something changes, so nobody has to keep asking.

use kit::mixer::{Mixer, Playing, Side};
use kit::Win;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

pub const CHANGED: u32 = WM_APP + 14;

/// How loud it is, and whether nothing is heard.
static NOW: Mutex<(f32, bool)> = Mutex::new((0.0, true));
static WISHES: Mutex<Option<Sender<Wish>>> = Mutex::new(None);

enum Wish {
    Speakers(f32, bool),
    Program(Vec<Playing>, f32),
}

/// Posts `CHANGED` to `target` whenever the volume or the device changes, whoever does it.
pub fn watch(target: HWND) {
    const PAUSE: Duration = Duration::from_secs(5);
    let target = target.0 as isize;
    let tell = move || Win { hwnd: HWND(target as *mut _) }.post(CHANGED, 0, 0);
    // The server may start later than the bar, or start again.
    std::thread::spawn(move || loop {
        let _ = follow(&tell);
        *NOW.lock().unwrap() = (0.0, true);
        tell();
        std::thread::sleep(PAUSE);
    });
}

fn follow(tell: &impl Fn()) -> windows::core::Result<()> {
    let mut mixer = Mixer::open()?;
    mixer.follow()?;
    let mut is_first = true;
    loop {
        let loud = mixer.loud(Side::Speakers)?;
        let now = (loud.level(), loud.is_muted);
        let before = std::mem::replace(&mut *NOW.lock().unwrap(), now);
        if before != now {
            tell();
        }
        // What was wished for here is known already, except for what gets lost in rounding.
        if !is_first && (before.1 != now.1 || (before.0 - now.0).abs() > 0.005) {
            crate::level::show();
        }
        is_first = false;
        mixer.wait()?;
    }
}

pub fn read() -> (f32, bool) {
    *NOW.lock().unwrap()
}

pub fn set(level: f32) {
    let level = level.clamp(0.0, 1.0);
    *NOW.lock().unwrap() = (level, level <= 0.0);
    wish(Wish::Speakers(level, level <= 0.0));
}

pub fn toggle_mute() {
    let (level, is_muted) = {
        let mut now = NOW.lock().unwrap();
        now.1 = !now.1;
        *now
    };
    wish(Wish::Speakers(level, is_muted));
}

/// Somebody who pulls at a slider wishes more than the server can follow, so this happens elsewhere.
fn wish(wish: Wish) {
    let mut wishes = WISHES.lock().unwrap();
    let sender = wishes.get_or_insert_with(|| {
        let (sender, wishes) = channel();
        std::thread::spawn(move || fulfil(wishes));
        sender
    });
    let _ = sender.send(wish);
}

fn fulfil(wishes: Receiver<Wish>) {
    let mut mixer = None;
    while let Ok(mut wish) = wishes.recv() {
        while let Ok(newer) = wishes.try_recv() {
            let is_same = matches!((&wish, &newer), (Wish::Speakers(..), Wish::Speakers(..)) | (Wish::Program(..), Wish::Program(..)));
            if !is_same {
                let _ = grant(&mut mixer, wish);
            }
            wish = newer;
        }
        if grant(&mut mixer, wish).is_err() {
            mixer = None;
        }
    }
}

fn grant(mixer: &mut Option<Mixer>, wish: Wish) -> windows::core::Result<()> {
    if mixer.is_none() {
        *mixer = Some(Mixer::open()?);
    }
    let Some(mixer) = mixer else { return Ok(()) };
    match wish {
        Wish::Speakers(level, is_muted) => {
            let now = mixer.loud(Side::Speakers)?;
            // Silence keeps the level that it ends with.
            let loud = if is_muted && level <= 0.0 { now } else { now.at(level) };
            mixer.set_loud(Side::Speakers, &loud.muted(is_muted))
        }
        Wish::Program(streams, level) => streams.iter().try_for_each(|one| mixer.set_playing(one, &one.loud.at(level))),
    }
}

/// One program's volume in the mixer, whatever it plays.
pub struct Channel {
    pub name: String,
    streams: Vec<Playing>,
    level: std::cell::Cell<f32>,
}

impl Channel {
    pub fn level(&self) -> f32 {
        self.level.get().min(1.0)
    }

    pub fn set(&self, level: f32) {
        self.level.set(level);
        wish(Wish::Program(self.streams.clone(), level));
    }
}

pub fn mixer() -> windows::core::Result<Vec<Channel>> {
    let mut channels: Vec<Channel> = Vec::new();
    for one in Mixer::open()?.playing()? {
        let known = kit::apps::of_program(&one.program).map(|app| app.name);
        let plain = one.name.strip_prefix("ALSA plug-in [").and_then(|name| name.strip_suffix(']')).unwrap_or(&one.name);
        let name = known.unwrap_or_else(|| plain.to_string());
        match channels.iter_mut().find(|channel| channel.name == name) {
            Some(channel) => {
                channel.level.set(channel.level.get().max(one.loud.level()));
                channel.streams.push(one);
            }
            None => channels.push(Channel { name, level: one.loud.level().into(), streams: vec![one] }),
        }
    }
    Ok(channels)
}
