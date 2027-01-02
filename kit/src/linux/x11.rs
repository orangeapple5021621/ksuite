//! The display of Linux Mint and most older desktops. Newer ones have it as well, for programs that only know this.

mod drag;

use super::glass::{self, Piece};
use super::keys::{Keys, VK_NULL};
use super::pointers::Shape;
use super::rim::{self, Rim};
use super::screen::{in_kind, kinds_of, memory, pointer_names, program_name, Copied, Duty, Edge, Fall, Id, Load, Make, Monitor, News, Plan, Screen, State};
use crate::canvas::{Canvas, Rect};
use crate::view::{Button, Pointer};
use kbvm::xkb::x11::KbvmX11Ext;
use rustix::mm::{mmap, munmap, MapFlags, ProtFlags};
use std::collections::{HashMap, VecDeque};
use std::os::fd::{AsFd, BorrowedFd};
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::cursor::Handle as Cursors;
use x11rb::errors::ReplyOrIdError;
use x11rb::properties::{WmHints, WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{self, ConnectionExt as _, *};
use x11rb::protocol::Event;
use x11rb::resource_manager::{new_from_default, Database};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::CURRENT_TIME;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD, INCR, TARGETS, UTF8_STRING, KSUITE_CLIP, WM_DELETE_WINDOW, WM_PROTOCOLS, WM_CHANGE_STATE, WM_STATE,
        XdndAware, XdndEnter, XdndPosition, XdndStatus, XdndLeave, XdndDrop, XdndFinished, XdndSelection, XdndTypeList,
        XdndActionCopy, XdndActionMove, XdndActionLink,
        _GTK_FRAME_EXTENTS, _MOTIF_WM_HINTS, _NET_ACTIVE_WINDOW, _NET_SUPPORTED, _NET_WM_DESKTOP, _NET_WM_MOVERESIZE, _NET_WM_NAME, _NET_WM_PID, _NET_WM_STATE,
        _NET_WM_STATE_ABOVE, _NET_WM_STATE_FULLSCREEN, _NET_WM_STATE_HIDDEN, _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT, _NET_WM_STATE_SKIP_PAGER, _NET_WM_STATE_SKIP_TASKBAR, _NET_WM_STATE_STICKY, _NET_WM_STRUT,
        _NET_WM_STRUT_PARTIAL, _NET_WM_WINDOW_TYPE, _NET_WM_WINDOW_TYPE_DESKTOP, _NET_WM_WINDOW_TYPE_DIALOG, _NET_WM_WINDOW_TYPE_DOCK,
        _NET_WM_WINDOW_TYPE_NORMAL, _NET_WM_WINDOW_TYPE_POPUP_MENU, _NET_WORKAREA,
        BLUR: b"_KDE_NET_WM_BLUR_BEHIND_REGION",
        FILES: b"text/uri-list",
    }
}

const USUAL_DPI: f32 = 96.0;
const PATIENCE: Duration = Duration::from_millis(1500);
/// A request for a move or a new size comes from a program, not from a pager.
const FROM_PROGRAM: u32 = 1;

/// Memory that the display reads pictures from without having them sent.
struct Shared {
    seg: shm::Seg,
    at: *mut u32,
    /// In pixels.
    room: usize,
}

/// Something copied here that is so large that another program takes it in parts.
struct Sending {
    to: Window_,
    place: Atom,
    target: Atom,
    what: Copied,
    kind: String,
    at: usize,
}

struct Window {
    id: Id,
    x: Window_,
    gc: Gcontext,
    make: Make,
    shared: Option<Shared>,
    /// With the shadow.
    outer: (i32, i32),
    size: (i32, i32),
    at: (i32, i32),
    state: State,
    shown: bool,
    scale: f32,
    shadow: Option<Rim>,
    /// How wide a shadow the window manager was told of.
    told: Option<i32>,
    is_frosted: bool,
    /// Wants to hear of clicks elsewhere.
    is_surrounded: bool,
    /// Where it was told to blur.
    blurred: Vec<Piece>,
    /// Where it takes clicks, if that depends on its picture.
    reach: Option<Vec<Piece>>,
}

type Window_ = xproto::Window;

pub struct X11 {
    conn: RustConnection,
    root: Window_,
    atoms: Atoms,
    visual: Visualid,
    depth: u8,
    colours: Colormap,
    database: Database,
    cursors: Option<Cursors>,
    shapes: HashMap<&'static str, Cursor>,
    nothing: Cursor,
    has_shared: bool,
    blends: bool,
    /// The window manager leaves out shadows when it puts windows side by side.
    has_rims: bool,
    windows: Vec<Window>,
    keys: Keys,
    /// Read while waiting for something else.
    early: VecDeque<Event>,
    copied: Option<Copied>,
    /// Owns what is on the clipboard. Any other window may be closed before that is over.
    holder: Window_,
    sending: Vec<Sending>,
    /// A menu is open, or about to be.
    menus: bool,
    /// The menu that hears of every click.
    grabs: Option<Window_>,
    last: (Window_, u32, i32, i32, u8),
    visitor: Option<drag::Visitor>,
    carried: Option<drag::Carried>,
}

fn button(number: u8) -> Option<Button> {
    Some(match number {
        1 => Button::Left,
        2 => Button::Middle,
        3 => Button::Right,
        8 => Button::Back,
        9 => Button::Forward,
        _ => return None,
    })
}

impl X11 {
    pub fn connect() -> Option<Self> {
        let (conn, number) = RustConnection::connect(None).ok()?;
        Self::begin(conn, number).map_err(|error| eprintln!("X11: {error}")).ok()
    }

    fn begin(conn: RustConnection, number: usize) -> Result<Self, ReplyOrIdError> {
        let atoms = Atoms::new(&conn)?.reply()?;
        let screen = &conn.setup().roots[number];
        let root = screen.root;
        // Only pictures with 32 bits can be see-through.
        let deep = screen.allowed_depths.iter().find(|depth| depth.depth == 32);
        let visual = deep.and_then(|depth| depth.visuals.iter().find(|visual| visual.class == VisualClass::TRUE_COLOR));
        let (depth, visual) = visual.map_or((screen.root_depth, screen.root_visual), |visual| (32, visual.visual_id));
        let colours = conn.generate_id()?;
        conn.create_colormap(ColormapAlloc::NONE, colours, root, visual)?;
        let database = new_from_default(&conn)?;
        let cursors = Cursors::new(&conn, number, &database)?.reply().ok();
        let nothing = {
            let (cursor, picture) = (conn.generate_id()?, conn.generate_id()?);
            conn.create_pixmap(1, picture, root, 1, 1)?;
            conn.create_cursor(cursor, picture, picture, 0, 0, 0, 0, 0, 0, 0, 0)?;
            cursor
        };
        // Handing over memory came with version 1.2.
        let has_shared = conn.extension_information(shm::X11_EXTENSION_NAME)?.is_some()
            && conn.shm_query_version()?.reply().is_ok_and(|version| (version.major_version, version.minor_version) >= (1, 2));
        if conn.extension_information(x11rb::protocol::randr::X11_EXTENSION_NAME)?.is_some() {
            conn.randr_query_version(1, 5)?.reply()?;
            conn.randr_select_input(root, x11rb::protocol::randr::NotifyMask::SCREEN_CHANGE)?;
        }
        conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE))?;
        let manager = conn.intern_atom(false, format!("_NET_WM_CM_S{number}").as_bytes())?.reply()?.atom;
        let blends = depth == 32 && conn.get_selection_owner(manager)?.reply()?.owner != x11rb::NONE;
        let known = conn.get_property(false, root, atoms._NET_SUPPORTED, AtomEnum::ATOM, 0, 1024)?.reply()?;
        let has_rims = blends && known.value32().is_some_and(|mut all| all.any(|one| one == atoms._GTK_FRAME_EXTENTS));
        let holder = conn.generate_id()?;
        conn.create_window(0, holder, root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, x11rb::COPY_FROM_PARENT, &CreateWindowAux::new())?;
        let mut screen = Self {
            root, atoms, blends, has_rims, visual, depth, colours, database, cursors, nothing, has_shared,
            shapes: HashMap::new(),
            windows: Vec::new(),
            keys: Keys::new(None),
            early: VecDeque::new(),
            copied: None,
            holder,
            sending: Vec::new(),
            menus: false,
            grabs: None,
            last: (0, 0, 0, 0, 0),
            visitor: None,
            carried: None,
            conn,
        };
        screen.learn_keys(true);
        Ok(screen)
    }

    /// Asks which letters are on the keyboard, and with `listens` to be told when that changes.
    fn learn_keys(&mut self, listens: bool) {
        let conn = &self.conn;
        let read = || {
            conn.setup_xkb_extension().ok()?;
            let device = conn.get_xkb_core_device_id().ok()?;
            if listens {
                use xkb::EventType as Kind;
                let kinds = Kind::NEW_KEYBOARD_NOTIFY | Kind::MAP_NOTIFY | Kind::STATE_NOTIFY;
                let parts = xkb::MapPart::KEY_TYPES | xkb::MapPart::KEY_SYMS | xkb::MapPart::MODIFIER_MAP;
                conn.xkb_select_events(device, xkb::EventType::from(0u16), kinds, parts, parts, &xkb::SelectEventsAux::new()).ok()?;
            }
            let table = conn.get_xkb_keymap(device).ok()?.to_builder().build_lookup_table();
            Some((table, conn.get_xkb_components(device).ok()))
        };
        let Some((table, state)) = read() else { return };
        self.keys = Keys::new(Some(table));
        if let Some(state) = state {
            self.keys.follow(state.mods.0, state.group.0);
        }
    }

    /// How much the shadow of a window adds on each side.
    fn rim_of(&self, window: &Window) -> i32 {
        let has_one = self.has_rims && matches!(window.make, Make::Framed | Make::Small) && !window.state.fills();
        if has_one { rim::width(window.scale) } else { 0 }
    }

    /// Takes the size of the window from that of the window with its shadow.
    fn measure(&mut self, at: usize, news: &mut Vec<News>) {
        let rim = self.rim_of(&self.windows[at]);
        let window = &mut self.windows[at];
        let size = ((window.outer.0 - rim * 2).max(1), (window.outer.1 - rim * 2).max(1));
        if std::mem::replace(&mut window.size, size) != size {
            news.push(News::Resized(window.id, size.0, size.1));
        }
    }

    /// Tells the window manager how wide the shadow is, and lets clicks on it go to what is behind.
    fn tell_rim(&mut self, at: usize) {
        let rim = self.rim_of(&self.windows[at]);
        let window = &mut self.windows[at];
        if !self.has_rims || !matches!(window.make, Make::Framed | Make::Small) {
            return;
        }
        if window.told.replace(rim) != Some(rim) {
            let _ = self.conn.change_property32(PropMode::REPLACE, window.x, self.atoms._GTK_FRAME_EXTENTS, AtomEnum::CARDINAL, &[rim as u32; 4]);
        }
        let grip = if rim > 0 && window.make == Make::Framed { (rim::GRIP as f32 * window.scale) as i32 } else { 0 };
        let from = (rim - grip) as i16;
        let area = Rectangle { x: from, y: from, width: (window.size.0 + grip * 2) as u16, height: (window.size.1 + grip * 2) as u16 };
        let _ = self.conn.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, window.x, 0, 0, &[area]);
    }

    fn window(&self, id: Id) -> Option<&Window> {
        self.windows.iter().find(|window| window.id == id)
    }

    /// A place in the window with its shadow, as one in the window.
    fn inside(&self, x: Window_, at: (i16, i16)) -> Option<(Id, f32, f32)> {
        let window = self.windows.iter().find(|window| window.x == x)?;
        let rim = self.rim_of(window) as f32;
        Some((window.id, at.0 as f32 - rim, at.1 as f32 - rim))
    }

    fn by_x(&mut self, x: Window_) -> Option<&mut Window> {
        self.windows.iter_mut().find(|window| window.x == x)
    }

    /// Asks the window manager for something.
    fn tell_manager(&self, window: Window_, what: Atom, data: [u32; 5]) {
        let message = ClientMessageEvent::new(32, window, what, data);
        let _ = self.conn.send_event(false, self.root, EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT, message);
        let _ = self.conn.flush();
    }

    fn move_or_pull(&mut self, id: Id, way: u32) {
        let Some(window) = self.window(id).map(|window| window.x) else { return };
        let (_, _, x, y, button) = self.last;
        // The window manager takes over the mouse, which this program still holds.
        let _ = self.conn.ungrab_pointer(CURRENT_TIME);
        self.tell_manager(window, self.atoms._NET_WM_MOVERESIZE, [x as u32, y as u32, way, button.max(1) as u32, FROM_PROGRAM]);
    }

    fn mark(&self, window: Window_, on: bool, first: Atom, second: Atom) {
        self.tell_manager(window, self.atoms._NET_WM_STATE, [on as u32, first, second, FROM_PROGRAM, 0]);
    }

    fn state_of(&self, window: Window_) -> State {
        let atoms = &self.atoms;
        let list = self.conn.get_property(false, window, atoms._NET_WM_STATE, AtomEnum::ATOM, 0, 64).ok().and_then(|cookie| cookie.reply().ok());
        let list: Vec<Atom> = list.as_ref().and_then(|list| list.value32()).map(Iterator::collect).unwrap_or_default();
        let has = |atom| list.contains(&atom);
        State {
            maximised: has(atoms._NET_WM_STATE_MAXIMIZED_HORZ) && has(atoms._NET_WM_STATE_MAXIMIZED_VERT),
            minimised: has(atoms._NET_WM_STATE_HIDDEN),
            full: has(atoms._NET_WM_STATE_FULLSCREEN),
            tiled: false,
        }
    }

    fn forget_shared(&self, shared: Shared) {
        let _ = self.conn.shm_detach(shared.seg);
        let _ = unsafe { munmap(shared.at.cast(), shared.room * 4) };
    }

    fn share(&self, room: usize) -> Option<Shared> {
        let file = memory(room * 4)?;
        let at = unsafe { mmap(std::ptr::null_mut(), room * 4, ProtFlags::READ | ProtFlags::WRITE, MapFlags::SHARED, &file, 0) }.ok()?;
        let seg = self.conn.generate_id().ok()?;
        let attached = self.conn.shm_attach_fd(seg, file, false).ok().is_some_and(|cookie| cookie.check().is_ok());
        let shared = Shared { seg, at: at.cast(), room };
        if !attached {
            self.forget_shared(shared);
            return None;
        }
        Some(shared)
    }

    /// Waits for one event and keeps the others for later.
    fn wait_for<T>(&mut self, mut wanted: impl FnMut(&Event) -> Option<T>) -> Option<T> {
        let start = Instant::now();
        let _ = self.conn.flush();
        while start.elapsed() < PATIENCE {
            match self.conn.poll_for_event().ok()? {
                Some(event) => match wanted(&event) {
                    Some(found) => return Some(found),
                    None => self.early.push_back(event),
                },
                None => {
                    let mut line = [rustix::event::PollFd::new(self.conn.stream(), rustix::event::PollFlags::IN)];
                    let _ = rustix::event::poll(&mut line, Some(&rustix::event::Timespec { tv_sec: 0, tv_nsec: 50_000_000 }));
                }
            }
        }
        None
    }

    /// What another program has to give for a selection, in whatever portions it comes.
    fn received(&mut self, selection: Atom, kind: Atom, time: u32) -> Option<Vec<u8>> {
        let (window, place) = (self.windows.first()?.x, self.atoms.KSUITE_CLIP);
        let _ = self.conn.delete_property(window, place);
        self.conn.convert_selection(window, selection, kind, place, time).ok()?;
        let came = self.wait_for(|event| match event {
            Event::SelectionNotify(event) if event.selection == selection => Some(event.property),
            _ => None,
        })?;
        if came == x11rb::NONE {
            return None;
        }
        let take = |conn: &RustConnection| conn.get_property(true, window, place, AtomEnum::ANY, 0, u32::MAX / 4).ok()?.reply().ok();
        let first = take(&self.conn)?;
        if first.type_ != self.atoms.INCR {
            return Some(first.value);
        }
        let mut all = Vec::new();
        loop {
            self.wait_for(|event| matches!(event, Event::PropertyNotify(event) if event.atom == place && event.state == Property::NEW_VALUE).then_some(()))?;
            let part = take(&self.conn)?;
            if part.value.is_empty() {
                return Some(all);
            }
            all.extend(part.value);
        }
    }

    fn atom(&self, name: &str) -> Atom {
        self.conn.intern_atom(false, name.as_bytes()).ok().and_then(|asked| asked.reply().ok()).map_or(x11rb::NONE, |reply| reply.atom)
    }

    fn name_of(&self, atom: Atom) -> Option<String> {
        String::from_utf8(self.conn.get_atom_name(atom).ok()?.reply().ok()?.name).ok()
    }

    /// The most that goes to another program at once.
    fn portion(&self) -> usize {
        (self.conn.maximum_request_bytes() / 2).min(1 << 20)
    }

    /// Another program wants what was copied here.
    fn give(&mut self, event: &SelectionRequestEvent) {
        let atoms = self.atoms;
        // Very old programs leave out the place.
        let place = if event.property == x11rb::NONE { event.target } else { event.property };
        let what = if event.selection == atoms.XdndSelection { self.carried.as_ref().map(drag::Carried::what) } else { self.copied.clone() }.unwrap_or_default();
        let given = if event.target == atoms.TARGETS {
            let kinds: Vec<Atom> = [atoms.TARGETS].into_iter().chain(kinds_of(&what).iter().map(|kind| self.atom(kind))).collect();
            self.conn.change_property32(PropMode::REPLACE, event.requestor, place, AtomEnum::ATOM, &kinds).is_ok()
        } else {
            let kind = self.name_of(event.target).unwrap_or_default();
            match in_kind(&what, &kind) {
                Some(bytes) if bytes.len() > self.portion() => {
                    // The other program deletes each part as soon as it has it, and hears of the next one.
                    let _ = self.conn.change_window_attributes(event.requestor, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE));
                    let told = self.conn.change_property32(PropMode::REPLACE, event.requestor, place, atoms.INCR, &[bytes.len() as u32]).is_ok();
                    self.sending.push(Sending { to: event.requestor, place, target: event.target, what: what.clone(), kind, at: 0 });
                    told
                }
                Some(bytes) => self.conn.change_property8(PropMode::REPLACE, event.requestor, place, event.target, bytes).is_ok(),
                None => false,
            }
        };
        let conn = &self.conn;
        let answer = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: event.time,
            requestor: event.requestor,
            selection: event.selection,
            target: event.target,
            property: if given { place } else { x11rb::NONE },
        };
        let _ = conn.send_event(false, event.requestor, EventMask::NO_EVENT, answer);
    }

    fn send_more(&mut self, to: Window_, place: Atom) {
        let Some(number) = self.sending.iter().position(|one| (one.to, one.place) == (to, place)) else { return };
        let most = self.portion();
        let one = &mut self.sending[number];
        let rest = in_kind(&one.what, &one.kind).and_then(|bytes| bytes.get(one.at..)).unwrap_or_default();
        let part = &rest[..rest.len().min(most)];
        // An empty part says that this was all.
        let sent = self.conn.change_property8(PropMode::REPLACE, to, place, one.target, part).is_ok();
        one.at += part.len();
        if part.is_empty() || !sent {
            self.sending.remove(number);
        }
    }

    fn look_for_grab(&mut self) {
        let shown = |wanted: fn(&Window) -> bool| self.windows.iter().find(|window| window.shown && wanted(window)).map(|window| window.x);
        let menu = shown(|window| window.make == Make::Menu).filter(|_| self.menus);
        let holder = menu.or(shown(|window| window.is_surrounded));
        if holder == self.grabs {
            return;
        }
        self.grabs = holder;
        // What a menu belongs to may have no keyboard of its own.
        let _ = match menu {
            Some(window) => self.conn.grab_keyboard(true, window, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC).map(drop),
            None => self.conn.ungrab_keyboard(CURRENT_TIME).map(drop),
        };
        let _ = match holder {
            // With `owner_events` this program's other windows still hear of the mouse themselves.
            Some(window) => {
                let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
                self.conn.grab_pointer(true, window, mask, GrabMode::ASYNC, GrabMode::ASYNC, x11rb::NONE, x11rb::NONE, CURRENT_TIME).map(drop)
            }
            None => self.conn.ungrab_pointer(CURRENT_TIME).map(drop),
        };
    }

    fn translate(&mut self, event: Event, news: &mut Vec<News>) {
        if self.carried.is_some() && self.carry_on(&event) {
            return;
        }
        match event {
            Event::ConfigureNotify(event) => {
                let root = self.root;
                let conn = &self.conn;
                // Inside the frame of a window manager only it knows where that is, unless it says so itself.
                let at = if event.response_type & 0x80 != 0 { Some((event.x as i32, event.y as i32)) } else {
                    conn.translate_coordinates(event.window, root, 0, 0).ok().and_then(|cookie| cookie.reply().ok()).map(|at| (at.dst_x as i32, at.dst_y as i32))
                };
                let Some(number) = self.windows.iter().position(|window| window.x == event.window) else { return };
                let rim = self.rim_of(&self.windows[number]);
                let window = &mut self.windows[number];
                window.outer = (event.width as i32, event.height as i32);
                if let Some(at) = at.map(|(x, y)| (x + rim, y + rim)).filter(|at| *at != window.at) {
                    window.at = at;
                    news.push(News::Moved(window.id, at.0, at.1));
                }
                self.measure(number, news);
            }
            Event::Expose(event) if event.count == 0 => news.extend(self.by_x(event.window).map(|window| News::Paint(window.id))),
            Event::MotionNotify(event) => {
                self.last = (event.event, event.time, event.root_x as i32, event.root_y as i32, self.last.4);
                news.extend(self.inside(event.event, (event.event_x, event.event_y)).map(|(id, x, y)| News::Pointer(id, x, y)));
            }
            Event::EnterNotify(event) if event.mode == NotifyMode::NORMAL => {
                news.extend(self.inside(event.event, (event.event_x, event.event_y)).map(|(id, x, y)| News::Pointer(id, x, y)));
            }
            Event::LeaveNotify(event) if event.mode == NotifyMode::NORMAL || event.mode == NotifyMode::GRAB => {
                news.extend(self.by_x(event.event).map(|window| News::Left(window.id)));
            }
            Event::ButtonPress(event) => {
                self.last = (event.event, event.time, event.root_x as i32, event.root_y as i32, event.detail);
                let Some((id, x, y)) = self.inside(event.event, (event.event_x, event.event_y)) else { return };
                match event.detail {
                    4 => news.push(News::Wheel(id, 1.0)),
                    5 => news.push(News::Wheel(id, -1.0)),
                    other => news.extend(button(other).map(|button| News::Press(id, button, x, y))),
                }
            }
            Event::ButtonRelease(event) => {
                let Some((id, x, y)) = self.inside(event.event, (event.event_x, event.event_y)) else { return };
                news.extend(button(event.detail).map(|button| News::Release(id, button, x, y)));
            }
            Event::KeyPress(event) => {
                self.last = (event.event, event.time, event.root_x as i32, event.root_y as i32, self.last.4);
                let Some(id) = self.by_x(event.event).map(|window| window.id) else { return };
                let press = self.keys.press(event.detail as u32);
                if press.key != VK_NULL {
                    news.push(News::Key(id, press.key, press.sign));
                }
                news.extend(press.letters.into_iter().map(|letter| News::Text(id, letter)));
            }
            Event::XkbStateNotify(event) => {
                let mods = u16::from(event.mods) as u32;
                self.keys.follow(mods, u8::from(event.group) as u32);
                news.push(News::Held(self.keys.held()));
            }
            Event::XkbMapNotify(_) | Event::XkbNewKeyboardNotify(_) => self.learn_keys(false),
            Event::FocusIn(event) if event.detail != NotifyDetail::POINTER && event.mode != NotifyMode::GRAB && event.mode != NotifyMode::UNGRAB => {
                news.extend(self.by_x(event.event).map(|window| News::Focus(window.id, true)));
            }
            Event::FocusOut(event) if event.detail != NotifyDetail::POINTER && event.mode != NotifyMode::GRAB && event.mode != NotifyMode::UNGRAB => {
                news.extend(self.by_x(event.event).map(|window| News::Focus(window.id, false)));
            }
            Event::PropertyNotify(event) if event.atom == self.atoms._NET_WM_STATE => {
                let state = self.state_of(event.window);
                let Some(number) = self.windows.iter().position(|window| window.x == event.window && window.state != state) else { return };
                self.windows[number].state = state;
                news.push(News::State(self.windows[number].id, state));
                self.measure(number, news);
            }
            Event::PropertyNotify(event) if event.state == Property::DELETE => self.send_more(event.window, event.atom),
            Event::PropertyNotify(event) if event.window == self.root && event.atom == self.atoms._NET_WORKAREA => news.push(News::Screens),
            Event::RandrScreenChangeNotify(_) => news.push(News::Screens),
            Event::SelectionRequest(event) => self.give(&event),
            Event::SelectionClear(event) if event.selection == self.atoms.CLIPBOARD => self.copied = None,
            Event::ClientMessage(event) => self.message(event, news),
            _ => {}
        }
    }

    fn message(&mut self, event: ClientMessageEvent, news: &mut Vec<News>) {
        let Some(id) = self.by_x(event.window).map(|window| window.id) else { return };
        let is_close = event.type_ == self.atoms.WM_PROTOCOLS && event.data.as_data32()[0] == self.atoms.WM_DELETE_WINDOW;
        if !self.hear_of_drag(&event, id, news) && is_close {
            news.push(News::Close(id));
        }
    }

    fn try_create(&mut self, id: Id, plan: &Plan) -> Result<(), ReplyOrIdError> {
        let scale = plan.scale;
        let rim = if self.has_rims && matches!(plan.make, Make::Framed | Make::Small) { rim::width(scale) } else { 0 };
        let (conn, atoms) = (&self.conn, &self.atoms);
        let (x, gc) = (conn.generate_id()?, conn.generate_id()?);
        let (left, top, w, h) = plan.place;
        let (x0, y0, wide, tall) = (left - rim, top - rim, w + rim * 2, h + rim * 2);
        let is_free = matches!(plan.make, Make::Menu | Make::Card | Make::Overlay);
        let events = EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE | EventMask::FOCUS_CHANGE
            | EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION | EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW;
        let about = CreateWindowAux::new().background_pixmap(x11rb::NONE).border_pixel(0).colormap(self.colours)
            .bit_gravity(Gravity::NORTH_WEST).override_redirect(is_free as u32).event_mask(events);
        conn.create_window(self.depth, x, self.root, x0 as i16, y0 as i16, wide.max(1) as u16, tall.max(1) as u16, 0, WindowClass::INPUT_OUTPUT, self.visual, &about)?;
        conn.create_gc(gc, x, &CreateGCAux::new().graphics_exposures(0))?;
        conn.change_property32(PropMode::REPLACE, x, atoms.WM_PROTOCOLS, AtomEnum::ATOM, &[atoms.WM_DELETE_WINDOW])?;
        conn.change_property32(PropMode::REPLACE, x, atoms._NET_WM_PID, AtomEnum::CARDINAL, &[std::process::id()])?;
        // Its view draws the title bar: only the second number counts, and says that there is no frame.
        conn.change_property32(PropMode::REPLACE, x, atoms._MOTIF_WM_HINTS, atoms._MOTIF_WM_HINTS, &[2, 0, 0, 0, 0])?;
        let kind = match plan.make {
            Make::Framed => atoms._NET_WM_WINDOW_TYPE_NORMAL,
            Make::Small => atoms._NET_WM_WINDOW_TYPE_DIALOG,
            Make::Overlay | Make::Card | Make::Menu => atoms._NET_WM_WINDOW_TYPE_POPUP_MENU,
        };
        conn.change_property32(PropMode::REPLACE, x, atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, &[kind])?;
        let program = program_name();
        conn.change_property8(PropMode::REPLACE, x, AtomEnum::WM_CLASS, AtomEnum::STRING, format!("{program}\0{program}\0").as_bytes())?;
        let mut hints = WmSizeHints::new();
        hints.min_size = Some(if plan.make == Make::Small { (wide, tall) } else { (plan.least.0 + rim * 2, plan.least.1 + rim * 2) });
        hints.max_size = (plan.make == Make::Small).then_some((wide, tall));
        hints.position = Some((WmSizeHintsSpecification::ProgramSpecified, x0, y0));
        hints.size = Some((WmSizeHintsSpecification::ProgramSpecified, wide, tall));
        hints.set_normal_hints(conn, x)?;
        if let Some(owner) = plan.owner.and_then(|id| self.window(id)) {
            conn.change_property32(PropMode::REPLACE, x, AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW, &[owner.x])?;
        }
        if !is_free {
            conn.change_property32(PropMode::REPLACE, x, atoms.XdndAware, AtomEnum::ATOM, &[5])?;
        }
        self.windows.push(Window { id, x, gc, make: plan.make, shared: None, outer: (wide, tall), size: (w, h), at: (left, top), state: State::default(), shown: false, scale, shadow: None, told: None, is_frosted: false, is_surrounded: false, blurred: Vec::new(), reach: (plan.make != Make::Framed).then(Vec::new) });
        self.tell_rim(self.windows.len() - 1);
        self.title(id, plan.title);
        Ok(())
    }
}

impl Screen for X11 {
    fn fd(&self) -> BorrowedFd<'_> {
        self.conn.stream().as_fd()
    }

    fn blends(&self) -> bool {
        self.blends
    }

    fn take(&mut self) -> Vec<News> {
        let mut news = Vec::new();
        self.look_for_grab();
        let _ = self.conn.flush();
        while let Some(event) = self.early.pop_front() {
            self.translate(event, &mut news);
        }
        loop {
            match self.conn.poll_for_event() {
                Ok(Some(event)) => self.translate(event, &mut news),
                Ok(None) => break,
                // The display is gone, and with it every window.
                Err(_) => std::process::exit(1),
            }
        }
        let _ = self.conn.flush();
        news
    }

    fn settle(&mut self) -> Option<Instant> {
        let _ = self.conn.flush();
        // While waiting for an answer more may have been read than was asked for.
        if let Ok(Some(event)) = self.conn.poll_for_event() {
            self.early.push_back(event);
        }
        if self.early.is_empty() { self.carried.as_ref().and_then(drag::Carried::end) } else { Some(Instant::now()) }
    }

    fn monitors(&mut self) -> Vec<Monitor> {
        let conn = &self.conn;
        let scale = match self.database.get_value::<f32>("Xft.dpi", "") {
            Ok(Some(dpi)) if dpi > 0.0 => (dpi / USUAL_DPI).clamp(0.5, 5.0),
            _ => 1.0,
        };
        let work = conn.get_property(false, self.root, self.atoms._NET_WORKAREA, AtomEnum::CARDINAL, 0, 4).ok().and_then(|cookie| cookie.reply().ok());
        let work: Vec<f32> = work.as_ref().and_then(|work| work.value32()).map(|all| all.map(|one| one as f32).collect()).unwrap_or_default();
        let list = conn.randr_get_monitors(self.root, true).ok().and_then(|cookie| cookie.reply().ok());
        let mut all: Vec<Rect> = list.map(|list| list.monitors.iter().map(|one| Rect::new(one.x as f32, one.y as f32, one.width as f32, one.height as f32)).collect()).unwrap_or_default();
        if all.is_empty() {
            let whole = conn.get_geometry(self.root).ok().and_then(|cookie| cookie.reply().ok());
            all.extend(whole.map(|whole| Rect::new(0.0, 0.0, whole.width as f32, whole.height as f32)));
        }
        let rate = conn.randr_get_screen_info(self.root).ok().and_then(|cookie| cookie.reply().ok()).map_or(60.0, |about| about.rate as f32);
        let inner = |area: Rect| match work[..] {
            [x, y, w, h] => {
                let (left, top) = (area.x.max(x), area.y.max(y));
                let (right, bottom) = (area.right().min(x + w), area.bottom().min(y + h));
                // With several screens the bars of one say nothing about another.
                if right > left && bottom > top { Rect::new(left, top, right - left, bottom - top) } else { area }
            }
            _ => area,
        };
        all.into_iter().map(|area| Monitor { area, work: inner(area), scale, rate: if rate < 20.0 { 60.0 } else { rate } }).collect()
    }

    fn pointer(&mut self) -> (i32, i32) {
        self.conn.query_pointer(self.root).ok().and_then(|cookie| cookie.reply().ok()).map_or((0, 0), |at| (at.root_x as i32, at.root_y as i32))
    }

    fn named(&self, _: &str) -> Option<Rect> {
        None
    }

    fn create(&mut self, id: Id, plan: &Plan) {
        if let Err(error) = self.try_create(id, plan) {
            eprintln!("X11: {error}");
        }
    }

    fn can_claim(&self) -> bool {
        true
    }

    fn assign(&mut self, id: Id, duty: Duty) {
        let atoms = self.atoms;
        let Some(window) = self.windows.iter_mut().find(|window| window.id == id) else { return };
        window.reach = None;
        let (window, (left, top), (wide, high)) = (window.x, window.at, window.size);
        let conn = &self.conn;
        let set = |name: Atom, kind: AtomEnum, values: &[u32]| _ = conn.change_property32(PropMode::REPLACE, window, name, kind, values);
        if duty == Duty::Ghost {
            let _ = conn.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, window, 0, 0, &[]);
            return;
        }
        // The window manager keeps it there, on every desktop.
        let _ = conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().override_redirect(0));
        set(atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, &[if duty == Duty::Strip { atoms._NET_WM_WINDOW_TYPE_DOCK } else { atoms._NET_WM_WINDOW_TYPE_DESKTOP }]);
        set(atoms._NET_WM_STATE, AtomEnum::ATOM, &[atoms._NET_WM_STATE_STICKY, atoms._NET_WM_STATE_SKIP_TASKBAR, atoms._NET_WM_STATE_SKIP_PAGER]);
        set(atoms._NET_WM_DESKTOP, AtomEnum::CARDINAL, &[u32::MAX]);
        if duty == Duty::Strip {
            // Counted from the upper edge of all screens together: how deep, and from where to where.
            let (deep, left, right) = ((top + high) as u32, left as u32, (left + wide - 1) as u32);
            set(atoms._NET_WM_STRUT_PARTIAL, AtomEnum::CARDINAL, &[0, 0, deep, 0, 0, 0, 0, 0, left, right, 0, 0]);
            set(atoms._NET_WM_STRUT, AtomEnum::CARDINAL, &[0, 0, deep, 0]);
        }
        let never = WmHints { input: Some(false), ..WmHints::new() };
        let _ = never.set(conn, window);
    }

    fn surround(&mut self, id: Id, on: bool) {
        self.windows.iter_mut().filter(|window| window.id == id).for_each(|window| window.is_surrounded = on);
        self.look_for_grab();
    }

    fn close(&mut self, id: Id) {
        let Some(at) = self.windows.iter().position(|window| window.id == id) else { return };
        let window = self.windows.remove(at);
        window.shared.into_iter().for_each(|shared| self.forget_shared(shared));
        let _ = self.conn.free_gc(window.gc);
        let _ = self.conn.destroy_window(window.x);
        self.look_for_grab();
        let _ = self.conn.flush();
    }

    fn show(&mut self, id: Id) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id == id) else { return };
        window.shown = true;
        let _ = self.conn.configure_window(window.x, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = self.conn.map_window(window.x);
        let _ = self.conn.sync();
        self.look_for_grab();
    }

    fn hide(&mut self, id: Id) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id == id) else { return };
        window.shown = false;
        let _ = self.conn.unmap_window(window.x);
        self.look_for_grab();
    }

    fn place(&mut self, id: Id, x: i32, y: i32, w: i32, h: i32) {
        let Some(number) = self.windows.iter().position(|window| window.id == id) else { return };
        let rim = self.rim_of(&self.windows[number]);
        let window = &mut self.windows[number];
        (window.at, window.size, window.outer) = ((x, y), (w, h), (w + rim * 2, h + rim * 2));
        let (wide, tall) = (window.outer.0.max(1) as u32, window.outer.1.max(1) as u32);
        let _ = self.conn.configure_window(window.x, &ConfigureWindowAux::new().x(x - rim).y(y - rim).width(wide).height(tall));
    }

    fn title(&mut self, id: Id, title: &str) {
        let Some(window) = self.window(id) else { return };
        let _ = self.conn.change_property8(PropMode::REPLACE, window.x, self.atoms._NET_WM_NAME, self.atoms.UTF8_STRING, title.as_bytes());
        let _ = self.conn.change_property8(PropMode::REPLACE, window.x, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes());
    }

    fn focus(&mut self, id: Id) {
        let Some(window) = self.window(id) else { return };
        if window.make == Make::Overlay {
            let _ = self.conn.set_input_focus(InputFocus::PARENT, window.x, CURRENT_TIME);
            return;
        }
        self.tell_manager(window.x, self.atoms._NET_ACTIVE_WINDOW, [FROM_PROGRAM, self.last.1, 0, 0, 0]);
    }

    /// Passes end with the moment of the click that they stand for.
    fn allow(&mut self, pass: &str) {
        if let Some(time) = pass.rsplit_once("_TIME").and_then(|(_, time)| time.parse().ok()) {
            self.last.1 = time;
        }
    }

    fn stay_on_top(&mut self, id: Id, on: bool) {
        if let Some(window) = self.window(id) {
            self.mark(window.x, on, self.atoms._NET_WM_STATE_ABOVE, 0);
        }
    }

    fn can_stay_on_top(&self) -> bool {
        true
    }

    fn set_state(&mut self, id: Id, state: State) {
        let Some((x, before)) = self.window(id).map(|window| (window.x, window.state)) else { return };
        let atoms = self.atoms;
        if state.maximised != before.maximised {
            self.mark(x, state.maximised, atoms._NET_WM_STATE_MAXIMIZED_HORZ, atoms._NET_WM_STATE_MAXIMIZED_VERT);
        }
        if state.full != before.full {
            self.mark(x, state.full, atoms._NET_WM_STATE_FULLSCREEN, 0);
        }
        match (before.minimised, state.minimised) {
            (false, true) => {
                const ICONIC: u32 = 3;
                self.tell_manager(x, atoms.WM_CHANGE_STATE, [ICONIC, 0, 0, 0, 0]);
            }
            (true, false) => {
                let _ = self.conn.map_window(x);
                self.focus(id);
            }
            _ => {}
        }
    }

    fn drag(&mut self, id: Id) {
        const MOVE: u32 = 8;
        self.move_or_pull(id, MOVE);
    }

    fn pull(&mut self, id: Id, edge: Edge) {
        let way = match edge {
            (-1, -1) => 0,
            (0, -1) => 1,
            (1, -1) => 2,
            (1, 0) => 3,
            (1, 1) => 4,
            (0, 1) => 5,
            (-1, 1) => 6,
            _ => 7,
        };
        self.move_or_pull(id, way);
    }

    fn glass(&mut self, id: Id, is_frosted: bool) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id == id) else { return };
        window.is_frosted = is_frosted;
        if !is_frosted && !std::mem::take(&mut window.blurred).is_empty() {
            let _ = self.conn.delete_property(window.x, self.atoms.BLUR);
        }
    }

    fn present(&mut self, id: Id, canvas: &Canvas) -> bool {
        let Some(at) = self.windows.iter().position(|window| window.id == id) else { return false };
        let size = canvas.real_size();
        self.windows[at].scale = canvas.scale;
        let rim = self.rim_of(&self.windows[at]);
        let (w, h) = (size.0 + rim * 2, size.1 + rim * 2);
        let count = (w * h) as usize;
        self.tell_rim(at);
        if rim > 0 && !self.windows[at].shadow.as_ref().is_some_and(|shadow| shadow.fits(size, (w, h), canvas.scale)) {
            self.windows[at].shadow = Some(Rim::new(size, (w, h), canvas.scale));
        }
        if self.has_shared && self.windows[at].shared.as_ref().is_none_or(|shared| shared.room < count) {
            if let Some(old) = self.windows[at].shared.take() {
                self.forget_shared(old);
            }
            // A little more than needed, so that a window being pulled larger does not ask every time.
            self.windows[at].shared = self.share(count + count / 4);
            self.has_shared = self.windows[at].shared.is_some();
        }
        if let Some(before) = &self.windows[at].reach {
            let reach = glass::reach(canvas);
            if *before != reach {
                let areas: Vec<Rectangle> = reach.iter().map(|(x, y, w, h)| Rectangle { x: *x as i16, y: *y as i16, width: *w as u16, height: *h as u16 }).collect();
                let _ = self.conn.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, self.windows[at].x, 0, 0, &areas);
                self.windows[at].reach = Some(reach);
            }
        }
        if self.windows[at].is_frosted {
            let pieces = glass::pieces(canvas);
            if self.windows[at].blurred != pieces {
                let numbers: Vec<u32> = pieces.iter().flat_map(|(x, y, w, h)| [x + rim, y + rim, *w, *h]).map(|number| number as u32).collect();
                let _ = self.conn.change_property32(PropMode::REPLACE, self.windows[at].x, self.atoms.BLUR, AtomEnum::CARDINAL, &numbers);
                self.windows[at].blurred = pieces;
            }
        }
        let window = &self.windows[at];
        let (conn, depth, x, gc) = (&self.conn, self.depth, window.x, window.gc);
        let paint = |to: &mut [u32]| match &window.shadow {
            Some(shadow) if rim > 0 => shadow.compose(canvas, to),
            _ => to.copy_from_slice(canvas.whole()),
        };
        if let Some(shared) = &window.shared {
            paint(unsafe { std::slice::from_raw_parts_mut(shared.at, count) });
            let (w, h) = (w as u16, h as u16);
            let _ = conn.shm_put_image(x, gc, w, h, 0, 0, w, h, 0, 0, depth, ImageFormat::Z_PIXMAP.into(), false, shared.seg, 0);
            // The memory is free again once the display has answered something later.
            let _ = conn.sync();
            return false;
        }
        let mut pixels = vec![0; count];
        paint(&mut pixels);
        let room = (conn.maximum_request_bytes() - 64) / 4;
        let lines = (room / w as usize).max(1);
        for (part, y) in pixels.chunks(lines * w as usize).zip((0..).step_by(lines)) {
            let bytes = unsafe { std::slice::from_raw_parts(part.as_ptr().cast(), part.len() * 4) };
            let _ = conn.put_image(ImageFormat::Z_PIXMAP, x, gc, w as u16, (part.len() / w as usize) as u16, 0, y as i16, 0, depth, bytes);
        }
        let _ = conn.flush();
        false
    }

    fn point_with(&mut self, id: Id, pointer: Pointer, edge: Edge) {
        let Some(window) = self.window(id).map(|window| window.x) else { return };
        let cursor = if pointer == Pointer::Hidden && edge == (0, 0) { Some(self.nothing) } else {
            let wanted = pointer_names(pointer, edge);
            let known = wanted.iter().find_map(|name| self.shapes.get(name).copied());
            known.or_else(|| {
                let (name, cursor) = wanted.iter().find_map(|name| {
                    let cursor = self.cursors.as_ref()?.load_cursor(&self.conn, name).ok()?;
                    (cursor != x11rb::NONE).then_some((*name, cursor))
                })?;
                self.shapes.insert(name, cursor);
                Some(cursor)
            })
        };
        if let Some(cursor) = cursor {
            let _ = self.conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().cursor(cursor));
        }
    }

    fn menus(&mut self, on: bool) {
        self.menus = on;
        self.look_for_grab();
    }

    fn copy(&mut self, what: Copied) {
        self.copied = Some(what);
        let _ = self.conn.set_selection_owner(self.holder, self.atoms.CLIPBOARD, self.last.1);
    }

    fn has_copied(&self) -> bool {
        self.copied.is_some()
    }

    fn give_copied(&mut self) {
        let _ = self.conn.flush();
        while let (true, Ok(event)) = (self.copied.is_some(), self.conn.wait_for_event()) {
            self.translate(event, &mut Vec::new());
            let _ = self.conn.flush();
        }
    }

    fn kinds(&mut self) -> Vec<String> {
        if let Some(own) = &self.copied {
            return kinds_of(own);
        }
        let kinds = self.received(self.atoms.CLIPBOARD, self.atoms.TARGETS, self.last.1).unwrap_or_default();
        kinds.chunks_exact(4).filter_map(|atom| self.name_of(u32::from_ne_bytes(atom.try_into().ok()?))).collect()
    }

    fn paste(&mut self, kind: &str) -> Option<Vec<u8>> {
        if let Some(own) = &self.copied {
            return in_kind(own, kind).map(<[u8]>::to_vec);
        }
        self.received(self.atoms.CLIPBOARD, self.atom(kind), self.last.1)
    }

    fn answer(&mut self, fall: Fall) {
        self.reply(fall);
    }

    fn carry(&mut self, id: Id, load: Load, picture: Option<&Canvas>) -> bool {
        self.begin_carry(id, load, picture.map(|canvas| Shape { size: canvas.real_size(), hot: (0, 0), pixels: canvas.whole().to_vec() }))
    }

    fn is_carrying(&mut self) -> bool {
        self.carried = self.carried.take().filter(|carried| carried.end().is_none_or(|end| Instant::now() < end));
        self.carried.is_some()
    }

    fn pass(&mut self, _: Id, program: &str) -> Option<String> {
        Some(format!("{program}-{}_TIME{}", std::process::id(), self.last.1))
    }
}
