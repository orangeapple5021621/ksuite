//! Keeps the PC from falling asleep while something goes on, and the screen from going dark over a film.

use super::bus::{Bus, Value};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq)]
pub enum Awake {
    Nothing,
    Pc,
    Screen,
}

/// The wish ends with the line over which it was made.
fn ask(who: &str, what: Awake) -> Option<Bus> {
    const WHY: &str = "Something is going on";
    let mut bus = Bus::session().ok()?;
    let (name, path, portal) = match what {
        Awake::Nothing => return None,
        Awake::Pc => ("org.freedesktop.PowerManagement.Inhibit", "/org/freedesktop/PowerManagement/Inhibit", 4u32),
        Awake::Screen => ("org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver", 4 | 8),
    };
    let to = name.strip_suffix(".Inhibit").unwrap_or(name);
    if bus.ask(to, path, name, "Inhibit", &[who.into(), WHY.into()]).is_ok() {
        return Some(bus);
    }
    let how = Value::options([("reason", WHY.into())]);
    bus.ask("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Inhibit", "Inhibit", &["".into(), portal.into(), how]).ok()?;
    Some(bus)
}

/// A desktop that does not answer must not hold up the window.
fn start(who: &'static str) -> Sender<Awake> {
    let (wishes, wished) = channel();
    std::thread::spawn(move || {
        let (mut now, mut held) = (Awake::Nothing, None);
        while let Ok(what) = wished.recv() {
            if what != now {
                now = what;
                // First the new one, so that there is no moment without.
                let before = std::mem::replace(&mut held, ask(who, what));
                drop(before);
            }
        }
    });
    wishes
}

/// Counts for the whole program, until it asks for something else.
pub fn stay(who: &'static str, what: Awake) {
    static WISHES: OnceLock<Sender<Awake>> = OnceLock::new();
    if what != Awake::Nothing || WISHES.get().is_some() {
        let _ = WISHES.get_or_init(|| start(who)).send(what);
    }
}
