//! The protocols of Hyprland and its relatives, and of Plasma.

use super::{answer_with, set, Deed, Task, Tell};
use std::collections::HashMap;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_plasma::plasma_window_management::client::org_kde_plasma_window::{self as plasma_window, OrgKdePlasmaWindow};
use wayland_protocols_plasma::plasma_window_management::client::org_kde_plasma_window_management::{self as plasma, OrgKdePlasmaWindowManagement, State as Flag};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{self as toplevel, ZwlrForeignToplevelHandleV1};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{self as toplevels, ZwlrForeignToplevelManagerV1};

#[derive(Clone)]
enum Handle {
    Wlr(ZwlrForeignToplevelHandleV1),
    Plasma(OrgKdePlasmaWindow),
}

struct Window {
    handle: Handle,
    task: Task,
    /// Everything is known that there is to know at first.
    is_complete: bool,
    /// Neither a bar nor the desktop itself.
    counts: bool,
    used: u64,
}

struct Desk {
    windows: Vec<Window>,
    count: u64,
    is_new: bool,
    seat: Option<WlSeat>,
}

/// How following the windows of a display came to its end.
#[derive(PartialEq)]
pub enum End {
    /// There is no display of this kind.
    Absent,
    /// It tells this program nothing.
    Silent,
    Gone,
}

pub fn follow(tell: &Tell) -> End {
    let Ok(conn) = Connection::connect_to_env() else { return End::Absent };
    let Ok((globals, mut queue)) = registry_queue_init::<Desk>(&conn) else { return End::Absent };
    let handle = queue.handle();
    let wlr = globals.bind::<ZwlrForeignToplevelManagerV1, _, _>(&handle, 1..=3, ()).is_ok();
    if !wlr && globals.bind::<OrgKdePlasmaWindowManagement, _, _>(&handle, 1..=16, ()).is_err() {
        // Programs of X11 have nobody else to ask. Those of Wayland are not among the windows that X11 knows.
        return End::Silent;
    }
    let mut desk = Desk { windows: Vec::new(), count: 0, is_new: false, seat: globals.bind(&handle, 1..=1, ()).ok() };
    while queue.blocking_dispatch(&mut desk).is_ok() {
        if !std::mem::take(&mut desk.is_new) {
            continue;
        }
        let mut all: Vec<&Window> = desk.windows.iter().filter(|window| window.is_complete && window.counts).collect();
        all.sort_by_key(|window| std::cmp::Reverse(window.used));
        let (handles, seat, conn) = (all.iter().map(|window| (window.task.id, window.handle.clone())).collect::<HashMap<_, _>>(), desk.seat.clone(), conn.clone());
        answer_with(Box::new(move |id, deed| {
            let _ = handles.get(&id).map(|window| window.ask(deed, seat.as_ref()));
            let _ = conn.flush();
        }));
        set(all.into_iter().map(|window| window.task.clone()).collect(), tell);
    }
    End::Gone
}

impl Handle {
    fn ask(&self, deed: Deed, seat: Option<&WlSeat>) {
        let (active, hidden) = (Flag::Active as u32, Flag::Minimized as u32);
        match (self, deed) {
            (Self::Wlr(window), Deed::Raise) => {
                window.unset_minimized();
                let _ = seat.map(|seat| window.activate(seat));
            }
            (Self::Wlr(window), Deed::Hide) => window.set_minimized(),
            (Self::Wlr(window), Deed::Close) => window.close(),
            (Self::Plasma(window), Deed::Raise) => window.set_state(active | hidden, active),
            (Self::Plasma(window), Deed::Hide) => window.set_state(hidden, hidden),
            (Self::Plasma(window), Deed::Close) => window.close(),
        }
    }
}

impl Desk {
    fn add(&mut self, handle: Handle) {
        self.count += 1;
        self.windows.push(Window { handle, task: Task { id: self.count, ..Task::default() }, is_complete: false, counts: true, used: 0 });
    }

    fn find(&mut self, is_it: impl Fn(&Handle) -> bool) -> Option<&mut Window> {
        self.windows.iter_mut().find(|window| is_it(&window.handle))
    }

    fn remove(&mut self, is_it: impl Fn(&Handle) -> bool) {
        self.windows.retain(|window| !is_it(&window.handle));
        self.is_new = true;
    }
}

impl Window {
    fn is_now(&mut self, is_front: bool, is_hidden: bool, is_full: bool, turn: u64) {
        if is_front && !self.task.is_front {
            self.used = turn;
        }
        (self.task.is_front, self.task.is_hidden, self.task.is_full) = (is_front, is_hidden, is_full);
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Desk {
    fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlSeat, ()> for Desk {
    fn event(_: &mut Self, _: &WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for Desk {
    fn event(desk: &mut Self, _: &ZwlrForeignToplevelManagerV1, event: toplevels::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let toplevels::Event::Toplevel { toplevel } = event {
            desk.add(Handle::Wlr(toplevel));
        }
    }

    event_created_child!(Desk, ZwlrForeignToplevelManagerV1, [toplevels::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ())]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for Desk {
    fn event(desk: &mut Self, own: &ZwlrForeignToplevelHandleV1, event: toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let is_it = |handle: &Handle| matches!(handle, Handle::Wlr(other) if other == own);
        desk.count += 1;
        let turn = desk.count;
        let Some(window) = desk.find(is_it) else { return };
        match event {
            toplevel::Event::Title { title } => window.task.title = title,
            toplevel::Event::AppId { app_id } => window.task.class = app_id,
            toplevel::Event::State { state } => {
                let all: Vec<u32> = state.chunks_exact(4).map(|one| u32::from_ne_bytes(one.try_into().unwrap())).collect();
                let has = |state: toplevel::State| all.contains(&(state as u32));
                window.is_now(has(toplevel::State::Activated), has(toplevel::State::Minimized), has(toplevel::State::Fullscreen), turn);
            }
            toplevel::Event::Done => {
                window.is_complete = true;
                desk.is_new = true;
            }
            toplevel::Event::Closed => {
                own.destroy();
                desk.remove(is_it);
            }
            _ => {}
        }
    }
}

impl Dispatch<OrgKdePlasmaWindowManagement, ()> for Desk {
    fn event(desk: &mut Self, all: &OrgKdePlasmaWindowManagement, event: plasma::Event, _: &(), _: &Connection, handle: &QueueHandle<Self>) {
        match event {
            plasma::Event::WindowWithUuid { uuid, .. } => desk.add(Handle::Plasma(all.get_window_by_uuid(uuid, handle, ()))),
            plasma::Event::Window { id } if all.version() < 13 => desk.add(Handle::Plasma(all.get_window(id, handle, ()))),
            _ => {}
        }
    }
}

impl Dispatch<OrgKdePlasmaWindow, ()> for Desk {
    fn event(desk: &mut Self, own: &OrgKdePlasmaWindow, event: plasma_window::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let is_it = |handle: &Handle| matches!(handle, Handle::Plasma(other) if other == own);
        desk.count += 1;
        let turn = desk.count;
        let Some(window) = desk.find(is_it) else { return };
        match event {
            plasma_window::Event::TitleChanged { title } => window.task.title = title,
            plasma_window::Event::AppIdChanged { app_id } => window.task.class = app_id,
            plasma_window::Event::StateChanged { flags } => {
                let has = |flag: Flag| flags & flag as u32 != 0;
                window.is_now(has(Flag::Active), has(Flag::Minimized), has(Flag::Fullscreen), turn);
                window.counts = !has(Flag::Skiptaskbar);
            }
            plasma_window::Event::InitialState => window.is_complete = true,
            plasma_window::Event::Unmapped => {
                if own.version() >= 4 {
                    own.destroy();
                }
                return desk.remove(is_it);
            }
            _ => return,
        }
        desk.is_new = true;
    }
}
