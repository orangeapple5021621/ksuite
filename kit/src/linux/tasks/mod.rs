//! The windows of all programs, as far as the desktop tells about them. X11 tells everybody, Hyprland and its relatives
//! as well, and Plasma only programs whose entry in the menu asks for it.

mod wayland;
mod x11;

use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    pub id: u64,
    pub title: String,
    /// What the desktop knows its program by.
    pub class: String,
    pub is_front: bool,
    pub is_hidden: bool,
    /// Fills the whole screen.
    pub is_full: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deed {
    Raise,
    Hide,
    Close,
}

type Tell = Arc<dyn Fn() + Send + Sync>;
type Do = Box<dyn Fn(u64, Deed) + Send>;

static ALL: Mutex<Vec<Task>> = Mutex::new(Vec::new());
static DO: Mutex<Option<Do>> = Mutex::new(None);

/// Follows all windows from now on, and calls `tell` from another thread whenever something about them changes.
pub fn watch(tell: impl Fn() + Send + Sync + 'static) {
    const PAUSE: Duration = Duration::from_secs(5);
    static ONCE: Once = Once::new();
    let tell: Tell = Arc::new(tell);
    ONCE.call_once(|| _ = std::thread::Builder::new().stack_size(512 << 10).spawn(move || loop {
        match wayland::follow(&tell) {
            wayland::End::Silent => break,
            wayland::End::Absent => x11::follow(&tell),
            wayland::End::Gone => {}
        }
        set(Vec::new(), &tell);
        *DO.lock().unwrap() = None;
        std::thread::sleep(PAUSE);
    }));
}

/// The one that was used last comes first.
pub fn all() -> Vec<Task> {
    ALL.lock().unwrap().clone()
}

pub fn ask(id: u64, deed: Deed) {
    if let Some(done) = &*DO.lock().unwrap() {
        done(id, deed);
    }
}

fn set(all: Vec<Task>, tell: &Tell) {
    let mut known = ALL.lock().unwrap();
    if *known != all {
        *known = all;
        drop(known);
        tell();
    }
}

fn answer_with(done: Do) {
    *DO.lock().unwrap() = Some(done);
}
