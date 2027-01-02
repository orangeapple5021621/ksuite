//! KDE. It shows its screens only to programs whose entry in the menu asks for it.

use super::{flat, Flat, XBGR, XRGB};
use crate::linux::bus::{Bus, Value};
use std::io::Read;
use windows::core::Result;

const KWIN: &str = "org.kde.KWin";
const PATH: &str = "/org/kde/KWin/ScreenShot2";
const PART: &str = "org.kde.KWin.ScreenShot2";

pub fn take(names: &[String]) -> Result<Vec<(String, Flat)>> {
    let mut bus = Bus::session()?;
    names.iter().map(|name| Ok((name.clone(), one(&mut bus, name)?))).collect()
}

fn one(bus: &mut Bus, name: &str) -> Result<Flat> {
    let (read, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
    // It writes as fast as somebody reads, and answers once it has begun.
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        std::fs::File::from(read).read_to_end(&mut bytes).map(|_| bytes)
    });
    let how = Value::options([("include-cursor", false.into()), ("native-resolution", true.into())]);
    let about = bus.ask_with(write, KWIN, PATH, PART, "CaptureScreen", &[name.into(), how, Value::File(0)])?;
    let about = about.first().ok_or("KWin says nothing about its picture")?;
    let number = |name: &str| about.get(name).and_then(Value::as_int).unwrap_or(0) as usize;
    let bytes = reader.join().map_err(|_| "nobody read the picture")??;
    flat(&bytes, number("width"), number("height"), number("stride"), kind(number("format")))
}

/// Qt has numbers of its own for how pixels are stored.
fn kind(qt: usize) -> u32 {
    match qt {
        4..=6 => XRGB[0],
        16..=18 => XBGR[0],
        19 | 20 => super::XBGR_FINE[0],
        21 | 22 => super::XRGB_FINE[0],
        _ => u32::MAX,
    }
}
