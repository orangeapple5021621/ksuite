//! Windows goes on collecting the notifications of all apps, and they are read from there.

mod answer;
mod store;
mod xml;

pub use answer::{answer, forget, play};

use super::toast::{Act, Sound, Toast};
use super::{are_ours, bring, desk, Notice, DESK, NEWS, SAID};
use crate::bar::Shared;
use crate::host::slate::Note;
use crate::spawn;
use kit::Win;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use windows::core::Result;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Takes over from Windows, once Windows was told to leave notifications alone.
pub fn start(hub: &Shared) -> Result<()> {
    let desk = Win::overlay("kshell notices", WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(desk::Desk::new(kit::notices::KEY)))?;
    desk.post(desk::ATTACH, Box::into_raw(Box::new(hub.clone())) as usize, 0);
    DESK.store(desk.hwnd.0 as isize, Relaxed);
    store::watch(|all| bring(all, NEWS));
    Ok(())
}

/// Shows what programs said in the old way, with a balloon over their icon.
pub fn said(notes: Vec<Note>) {
    if are_ours() {
        bring(notes.into_iter().map(|note| Arc::new(as_notice(note))).collect(), SAID);
    }
}

fn as_notice(note: Note) -> Notice {
    let (path, name) = crate::tray::program(note.line.window);
    let sound = if note.is_silent { Sound::None } else { Sound::Named("Notification.Default".into()) };
    let toast = Toast { title: note.title, text: note.text, click: Act::Program(note.line), sound, ..Toast::empty() };
    // The numbers that Windows gives out are positive.
    Notice { id: -(note.arrived as i64), from: path.clone(), name, icon: path, tag: String::new(), arrived: note.arrived, toast }
}

/// Runs in a helper, so nothing that answering loads stays with the bar.
pub fn react(notice: &Notice, act: &Act) {
    match act {
        Act::App(words) => spawn(&["--answer", &notice.from, words]),
        Act::Open(address) => spawn(&["--run", address]),
        Act::Program(line) => crate::tray::answer(*line),
        Act::Close => {}
    }
}

/// Everything that these apps said was cleared away.
pub fn cleared(apps: &[&str]) {
    spawn(&[&["--forget"], apps].concat());
}

/// Somebody closed a single one. Windows still has it until it expires.
pub fn closed(_: i64) {}

pub fn sound(name: &str) {
    spawn(&["--sound", name]);
}
