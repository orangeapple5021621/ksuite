//! Where the windows are, from the front to the back. Not every display tells.

use super::real;
use crate::canvas::Rect;
use crate::linux::hypr;
use std::collections::HashMap;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection as Display, Dispatch, QueueHandle};
use wayland_protocols_plasma::plasma_window_management::client::org_kde_plasma_window::{self as plasma_window, OrgKdePlasmaWindow};
use wayland_protocols_plasma::plasma_window_management::client::org_kde_plasma_window_management::{self as plasma, OrgKdePlasmaWindowManagement, State};
use x11rb::atom_manager;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt, Window};
use x11rb::rust_connection::RustConnection;

/// Smaller than this, nobody points at it.
const LEAST: f32 = 24.0;

/// Each in real pixels, without the shadow around it.
pub fn windows() -> Vec<Rect> {
    let mut all = if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        of_x11().unwrap_or_default()
    } else if hypr::is_here() {
        of_hyprland(&hypr::ask("clients").unwrap_or_default(), &hypr::ask("monitors").unwrap_or_default()).into_iter().filter_map(|[x, y, w, h]| real(x, y, w, h)).collect()
    } else {
        of_plasma().unwrap_or_default()
    };
    all.retain(|area| area.w >= LEAST && area.h >= LEAST);
    all
}

/// Its answers have a line for each thing, with a name and a value, and a line without a gap in front for each window.
fn of_hyprland(clients: &str, monitors: &str) -> Vec<[f32; 4]> {
    let shown: Vec<&str> = monitors.lines().filter_map(|line| line.trim().strip_prefix("active workspace: ").or_else(|| line.trim().strip_prefix("special workspace: "))).filter(|one| !one.ends_with("()")).collect();
    let mut all: Vec<HashMap<&str, &str>> = Vec::new();
    for line in clients.lines() {
        if line.starts_with("Window ") {
            all.push(HashMap::new());
        } else if let (Some(window), Some((name, value))) = (all.last_mut(), line.trim().split_once(": ")) {
            window.entry(name).or_insert(value);
        }
    }
    let pair = |text: &str| text.split_once(',').and_then(|(a, b)| Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?)));
    let mut seen: Vec<(bool, i32, [f32; 4])> = all.iter().filter_map(|window| {
        let has = |name: &str, value: &str| window.get(name) == Some(&value);
        if !has("mapped", "1") || has("hidden", "1") || !shown.contains(window.get("workspace")?) {
            return None;
        }
        let ((x, y), (w, h)) = (pair(window.get("at")?)?, pair(window.get("size")?)?);
        Some((!has("floating", "1"), window.get("focusHistoryID").and_then(|turn| turn.parse().ok()).unwrap_or(i32::MAX), [x, y, w, h]))
    }).collect();
    // What floats lies over what has its place.
    seen.sort_by_key(|(is_fixed, turn, _)| (*is_fixed, *turn));
    seen.into_iter().map(|(.., area)| area).collect()
}

atom_manager! {
    Atoms: AtomsCookie {
        _GTK_FRAME_EXTENTS, _NET_CLIENT_LIST_STACKING, _NET_CURRENT_DESKTOP, _NET_FRAME_EXTENTS, _NET_WM_DESKTOP, _NET_WM_STATE,
        _NET_WM_STATE_HIDDEN, _NET_WM_WINDOW_TYPE, _NET_WM_WINDOW_TYPE_DESKTOP,
    }
}

fn of_x11() -> Result<Vec<Rect>, Box<dyn std::error::Error>> {
    const EVERYWHERE: u32 = u32::MAX;
    let (conn, number) = x11rb::connect(None)?;
    let root = x11rb::connection::Connection::setup(&conn).roots[number].root;
    let atoms = Atoms::new(&conn)?.reply()?;
    let desktop = list(&conn, root, atoms._NET_CURRENT_DESKTOP).first().copied().unwrap_or(0);
    let place = |window: Window| -> Result<Option<Rect>, Box<dyn std::error::Error>> {
        let is_here = list(&conn, window, atoms._NET_WM_DESKTOP).first().is_none_or(|own| [desktop, EVERYWHERE].contains(own));
        if !is_here || list(&conn, window, atoms._NET_WM_STATE).contains(&atoms._NET_WM_STATE_HIDDEN) || list(&conn, window, atoms._NET_WM_WINDOW_TYPE).contains(&atoms._NET_WM_WINDOW_TYPE_DESKTOP) {
            return Ok(None);
        }
        let about = conn.get_geometry(window)?.reply()?;
        let at = conn.translate_coordinates(window, root, 0, 0)?.reply()?;
        let sides = |name: Atom| <[u32; 4]>::try_from(list(&conn, window, name)).unwrap_or_default().map(|side| side as f32);
        // The frame of the window manager is around a window, and the shadow that a program draws itself is within it.
        let (frame, shade) = (sides(atoms._NET_FRAME_EXTENTS), sides(atoms._GTK_FRAME_EXTENTS));
        let [left, right, top, bottom] = [0, 1, 2, 3].map(|side| frame[side] - shade[side]);
        Ok(Some(Rect::new(at.dst_x as f32 - left, at.dst_y as f32 - top, about.width as f32 + left + right, about.height as f32 + top + bottom)))
    };
    Ok(list(&conn, root, atoms._NET_CLIENT_LIST_STACKING).into_iter().rev().filter_map(|window| place(window).ok().flatten()).collect())
}

fn list(conn: &RustConnection, window: Window, name: Atom) -> Vec<u32> {
    let answer = conn.get_property(false, window, name, AtomEnum::ANY, 0, 4096).ok().and_then(|answer| answer.reply().ok());
    answer.and_then(|all| Some(all.value32()?.collect())).unwrap_or_default()
}

#[derive(Default)]
struct Desk {
    /// By the name that Plasma has for each: where it is, and whether it can be seen.
    windows: Vec<(String, Option<[f32; 4]>, bool)>,
    /// From the back to the front.
    order: Vec<String>,
}

fn of_plasma() -> Option<Vec<Rect>> {
    let conn = Display::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<Desk>(&conn).ok()?;
    let _all: OrgKdePlasmaWindowManagement = globals.bind(&queue.handle(), 13..=16, ()).ok()?;
    let mut desk = Desk::default();
    // First it names them, and then it tells about each.
    for _ in 0..2 {
        queue.roundtrip(&mut desk).ok()?;
    }
    let turn = |name: &str| desk.order.iter().position(|own| own == name).map_or(0, |at| at + 1);
    let mut seen: Vec<_> = desk.windows.iter().filter(|(.., is_seen)| *is_seen).filter_map(|(name, area, _)| Some((turn(name), (*area)?))).collect();
    seen.sort_by_key(|(turn, _)| std::cmp::Reverse(*turn));
    Some(seen.into_iter().filter_map(|(_, [x, y, w, h])| real(x, y, w, h)).collect())
}

impl Dispatch<OrgKdePlasmaWindowManagement, ()> for Desk {
    fn event(desk: &mut Self, all: &OrgKdePlasmaWindowManagement, event: plasma::Event, _: &(), _: &Display, handle: &QueueHandle<Self>) {
        match event {
            plasma::Event::WindowWithUuid { uuid, .. } => {
                all.get_window_by_uuid(uuid.clone(), handle, desk.windows.len());
                desk.windows.push((uuid, None, true));
            }
            plasma::Event::StackingOrderUuidChanged { uuids } => desk.order = uuids.split(';').map(String::from).collect(),
            _ => {}
        }
    }
}

impl Dispatch<OrgKdePlasmaWindow, usize> for Desk {
    fn event(desk: &mut Self, _: &OrgKdePlasmaWindow, event: plasma_window::Event, i: &usize, _: &Display, _: &QueueHandle<Self>) {
        let (_, area, is_seen) = &mut desk.windows[*i];
        match event {
            plasma_window::Event::Geometry { x, y, width, height } => *area = Some([x as f32, y as f32, width as f32, height as f32]),
            plasma_window::Event::StateChanged { flags } => *is_seen = flags & (State::Minimized as u32 | State::Skiptaskbar as u32) == 0,
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Desk {
    fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Display, _: &QueueHandle<Self>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_of_hyprland_are_understood() {
        let monitors = "Monitor DP-1 (ID 0):\n\t2560x1440@60.00000 at 0x0\n\tactive workspace: 2 (2)\n\tspecial workspace: 0 ()\n\tfocused: yes\n";
        let one = |at: &str, workspace: i32, floating: i32, turn: i32| format!("Window 55aa -> A title: with more:\n\tmapped: 1\n\thidden: 0\n\tat: {at}\n\tsize: 800,600\n\tworkspace: {workspace} ({workspace})\n\tfloating: {floating}\n\tfocusHistoryID: {turn}\n\n");
        let clients = [one("0,40", 2, 0, 0), one("10,50", 2, 0, 3), one("300,200", 2, 1, 1), one("1,1", 5, 1, 2)].concat();
        assert_eq!(of_hyprland(&clients, monitors), [[300.0, 200.0, 800.0, 600.0], [0.0, 40.0, 800.0, 600.0], [10.0, 50.0, 800.0, 600.0]]);
    }

    #[test]
    fn a_workspace_may_have_words_for_a_name() {
        let monitors = "Monitor DP-1 (ID 0):\n\tactive workspace: name:web work (web work)\n\tspecial workspace:  ()\n\tfocused: true\n";
        let one = |at: &str, workspace: &str| format!("Window 55aa -> A title:\n\tmapped: 1\n\thidden: 0\n\tat: {at}\n\tsize: 800,600\n\tworkspace: {workspace}\n\tfloating: 0\n\tfocusHistoryID: 0\n\n");
        let clients = [one("1,1", "name:web play (web play)"), one("0,40", "name:web work (web work)"), one("2,2", " ()")].concat();
        assert_eq!(of_hyprland(&clients, monitors), [[0.0, 40.0, 800.0, 600.0]]);
    }
}
