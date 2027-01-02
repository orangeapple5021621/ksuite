//! What window managers write down for everybody: https://specifications.freedesktop.org/wm-spec

use super::{answer_with, set, Deed, Task, Tell};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use x11rb::atom_manager;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

atom_manager! {
    Atoms: AtomsCookie {
        UTF8_STRING, _NET_ACTIVE_WINDOW, _NET_CLIENT_LIST, _NET_CLIENT_LIST_STACKING, _NET_CLOSE_WINDOW, _NET_WM_NAME,
        _NET_WM_STATE, _NET_WM_STATE_FULLSCREEN, _NET_WM_STATE_HIDDEN, _NET_WM_STATE_SKIP_TASKBAR, WM_CHANGE_STATE,
    }
}

struct Desk {
    conn: Arc<RustConnection>,
    root: Window,
    atoms: Atoms,
    known: HashSet<Window>,
}

/// Returns once the display is gone, or at once if there is none.
pub fn follow(tell: &Tell) {
    let _ = run(tell);
}

fn run(tell: &Tell) -> Result<()> {
    /// One change comes as a burst of messages.
    const CALM: Duration = Duration::from_millis(40);
    let (conn, number) = x11rb::connect(None)?;
    let root = conn.setup().roots[number].root;
    let atoms = Atoms::new(&conn)?.reply()?;
    conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE))?;
    let mut desk = Desk { conn: Arc::new(conn), root, atoms, known: HashSet::new() };
    let conn = desk.conn.clone();
    answer_with(Box::new(move |id, deed| _ = ask(&conn, root, atoms, id as Window, deed)));
    loop {
        set(desk.read()?, tell);
        desk.conn.flush()?;
        loop {
            let event = desk.conn.wait_for_event()?;
            let interest = [atoms._NET_ACTIVE_WINDOW, atoms._NET_CLIENT_LIST_STACKING, atoms._NET_CLIENT_LIST, atoms._NET_WM_NAME, atoms._NET_WM_STATE, AtomEnum::WM_NAME.into()];
            if matches!(event, Event::PropertyNotify(event) if interest.contains(&event.atom)) {
                break;
            }
        }
        std::thread::sleep(CALM);
        while desk.conn.poll_for_event()?.is_some() {}
    }
}

fn ask(conn: &RustConnection, root: Window, atoms: Atoms, window: Window, deed: Deed) -> Result<()> {
    const FROM_A_PAGER: u32 = 2;
    const ICONIC: u32 = 3;
    let (kind, data) = match deed {
        Deed::Raise => (atoms._NET_ACTIVE_WINDOW, [FROM_A_PAGER, 0, 0, 0, 0]),
        Deed::Hide => (atoms.WM_CHANGE_STATE, [ICONIC, 0, 0, 0, 0]),
        Deed::Close => (atoms._NET_CLOSE_WINDOW, [0, FROM_A_PAGER, 0, 0, 0]),
    };
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ClientMessageEvent::new(32, window, kind, data))?;
    Ok(conn.flush()?)
}

impl Desk {
    fn list(&self, window: Window, name: Atom) -> Result<Vec<u32>> {
        let all = self.conn.get_property(false, window, name, AtomEnum::ANY, 0, 4096)?.reply()?;
        Ok(all.value32().map(Iterator::collect).unwrap_or_default())
    }

    fn text(&self, window: Window, name: impl Into<Atom>) -> Result<String> {
        let text = self.conn.get_property(false, window, name.into(), AtomEnum::ANY, 0, 1024)?.reply()?;
        Ok(String::from_utf8_lossy(&text.value).trim_end_matches('\0').to_string())
    }

    fn read(&mut self) -> Result<Vec<Task>> {
        let mut all = self.list(self.root, self.atoms._NET_CLIENT_LIST_STACKING)?;
        if all.is_empty() {
            all = self.list(self.root, self.atoms._NET_CLIENT_LIST)?;
        }
        let front = self.list(self.root, self.atoms._NET_ACTIVE_WINDOW)?.first().copied();
        self.known.retain(|window| all.contains(window));
        for window in &all {
            if self.known.insert(*window) {
                self.conn.change_window_attributes(*window, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE))?;
            }
        }
        // A window may be gone by the time it is asked.
        Ok(all.iter().rev().filter_map(|window| self.task(*window, front).ok().flatten()).collect())
    }

    fn task(&self, window: Window, front: Option<Window>) -> Result<Option<Task>> {
        let atoms = &self.atoms;
        let state = self.list(window, atoms._NET_WM_STATE)?;
        if state.contains(&atoms._NET_WM_STATE_SKIP_TASKBAR) {
            return Ok(None);
        }
        let title = Some(self.text(window, atoms._NET_WM_NAME)?).filter(|title| !title.is_empty());
        let title = title.map_or_else(|| self.text(window, AtomEnum::WM_NAME), Ok)?;
        // Two names with a zero in between: this window's, and that of all windows of the program.
        let class = self.text(window, AtomEnum::WM_CLASS)?;
        let class = class.split('\0').nth(1).or(class.split('\0').next()).unwrap_or_default().to_string();
        Ok(Some(Task {
            id: window as u64,
            title,
            class,
            is_front: front == Some(window),
            is_hidden: state.contains(&atoms._NET_WM_STATE_HIDDEN),
            is_full: state.contains(&atoms._NET_WM_STATE_FULLSCREEN),
        }))
    }
}
