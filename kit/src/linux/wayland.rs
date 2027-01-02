//! The display of Hyprland, KDE Plasma, GNOME and other newer desktops. It never says where on the screen a window is,
//! so each counts as lying in the corner of its screen, and menus are placed from there.

mod control;

use control::Control;
use super::keys::{Keys, VK_NULL};
use super::glass::{self, Piece};
use super::pointers::Pointers;
use super::rim::{self, Rim};
use super::screen::{in_kind, kinds_of, memory, pointer_names, program_name, Copied, Drag, Duty, Edge, Fall, Id, Load, Make, Monitor, News, Paths, Plan, Screen, State, FAR};
use super::window::FILES;
use crate::canvas::{Canvas, Rect};
use crate::view::{Button, Pointer};
use kbvm::xkb::Context;
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::mm::{mmap, munmap, MapFlags, ProtFlags};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice, EVT_DATA_OFFER_OPCODE};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_keyboard::{self, KeyState, KeymapFormat, WlKeyboard};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_pointer::{self, Axis, ButtonState, WlPointer};
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::protocol::wl_touch::{self, WlTouch};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{self, WpFractionalScaleV1};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::ext::background_effect::v1::client::{ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1, ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1};
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1::{self, XdgActivationTokenV1};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::{Mode, ZxdgToplevelDecorationV1};
use wayland_protocols::xdg::shell::client::xdg_popup::{self, XdgPopup};
use wayland_protocols::xdg::shell::client::xdg_positioner::{self, ConstraintAdjustment, Gravity, XdgPositioner};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, ResizeEdge, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::{self, ZxdgOutputV1};
use wayland_protocols_plasma::blur::client::{org_kde_kwin_blur::OrgKdeKwinBlur, org_kde_kwin_blur_manager::OrgKdeKwinBlurManager};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_source_v1::ZwlrDataControlSourceV1;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1};

const PATIENCE: Duration = Duration::from_millis(1500);
/// The keyboard is nobody's for a moment while a menu closes.
const BETWEEN: Duration = Duration::from_millis(80);
/// How far a step of a wheel goes, in the measure that touchpads use.
const STEP: f32 = 15.0;

pub struct Wayland {
    conn: Connection,
    queue: EventQueue<Desk>,
    desk: Desk,
}

/// What the display can do, and what it has said so far.
struct Desk {
    conn: Connection,
    qh: QueueHandle<Desk>,
    compositor: WlCompositor,
    shm: WlShm,
    shell: XdgWmBase,
    viewporter: Option<WpViewporter>,
    fine_scales: Option<WpFractionalScaleManagerV1>,
    frames: Option<ZxdgDecorationManagerV1>,
    layers: Option<ZwlrLayerShellV1>,
    activation: Option<XdgActivationV1>,
    sizes: Option<ZxdgOutputManagerV1>,
    shapes: Option<WpCursorShapeManagerV1>,
    clipboards: Option<WlDataDeviceManager>,
    /// Two ways to ask for a blur: the one for all displays, and that of KDE from before there was one.
    effects: Option<ExtBackgroundEffectManagerV1>,
    blurs: Option<OrgKdeKwinBlurManager>,
    seat: Option<WlSeat>,
    pointer: Option<WlPointer>,
    keyboard: Option<WlKeyboard>,
    touch: Option<WlTouch>,
    shape: Option<WpCursorShapeDeviceV1>,
    clipboard: Option<WlDataDevice>,
    outputs: Vec<Output>,
    windows: Vec<Window>,
    news: Vec<News>,
    keys: Keys,
    /// The last press of a button or a key, which the display wants to hear with most requests.
    press: u32,
    /// The last press of a button or a finger, which is what a drag begins with.
    grip: u32,
    /// The window that was used last.
    used: Option<Id>,
    curtains: Vec<Curtain>,
    entered: u32,
    over: Option<(Id, f32, f32)>,
    finger: Option<(i32, Id)>,
    turned: f32,
    steps: Option<f32>,
    typed: Option<Id>,
    told: Option<Id>,
    lost: Option<Instant>,
    /// How long until a held key comes again, and then how long between two.
    pace: (Duration, Duration),
    held: Option<(u32, Instant)>,
    menus: bool,
    copied: Option<(Source, Copied)>,
    control: Option<Control>,
    offers: Vec<(WlDataOffer, Vec<String>)>,
    selection: Option<WlDataOffer>,
    visitor: Option<Visitor>,
    carried: Option<Carried>,
    drawn: Option<Drawn>,
    /// From the program that started this one: lets its first window come to the front.
    pass: Option<String>,
}

struct Output {
    wl: WlOutput,
    name: u32,
    /// What the display calls it, such as HDMI-A-1.
    called: String,
    xdg: Option<ZxdgOutputV1>,
    at: (i32, i32),
    plain: (i32, i32),
    mode: (i32, i32),
    rate: f32,
    whole: i32,
    lies: bool,
}

struct Window {
    id: Id,
    make: Make,
    title: String,
    least: (i32, i32),
    owner: Option<Id>,
    /// In real pixels, as everywhere in the suite.
    at: (i32, i32),
    size: (i32, i32),
    /// In the measures of the display.
    plain: (i32, i32),
    /// How wide the clear edge around a menu is, which does not count for where it goes.
    air: i32,
    /// Before it filled the screen.
    usual: (i32, i32),
    scale: f32,
    state: State,
    is_frosted: bool,
    duty: Option<Duty>,
    /// Wants to hear of clicks elsewhere.
    is_surrounded: bool,
    body: Option<Body>,
}

/// Lies unseen over a whole screen, behind a window that wants to hear of clicks elsewhere.
struct Curtain {
    id: Id,
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    port: WpViewport,
    /// A single clear point, stretched.
    cloth: Option<Picture>,
}

impl Drop for Curtain {
    fn drop(&mut self) {
        self.layer.destroy();
        self.port.destroy();
        self.surface.destroy();
    }
}

/// What the display has of a window while it shows.
struct Body {
    surface: WlSurface,
    role: Role,
    port: Option<WpViewport>,
    fine: Option<WpFractionalScaleV1>,
    pictures: Vec<Picture>,
    parent: Option<Id>,
    ready: bool,
    /// What the display wants it to be, until it has said everything.
    wanted: Option<((i32, i32), State)>,
    /// The most room that the display has for it, where it says so.
    room: (i32, i32),
    whole: i32,
    rim: Option<Rim>,
    /// What the display was told about the size of the window and the shadow around it.
    told: Option<((i32, i32), i32)>,
    effect: Option<ExtBackgroundEffectSurfaceV1>,
    blur: Option<OrgKdeKwinBlur>,
    /// Where it was told to blur what lies behind.
    blurred: Vec<Piece>,
    /// Where it takes clicks, if that is not everywhere.
    reach: Vec<Piece>,
}

enum Role {
    Top(XdgSurface, XdgToplevel, Option<ZxdgToplevelDecorationV1>),
    Menu(XdgSurface, XdgPopup),
    Layer(ZwlrLayerSurfaceV1),
}

/// A piece of memory that the display reads a picture from.
struct Picture {
    buffer: WlBuffer,
    at: *mut u32,
    size: (i32, i32),
    is_read: bool,
}

/// What is dragged over a window of ours.
struct Visitor {
    offer: WlDataOffer,
    id: Id,
    serial: u32,
    at: (f32, f32),
    paths: Paths,
    /// What we would do with it, and what the display makes of that.
    answer: Option<Fall>,
    decided: Option<Fall>,
}

/// What is dragged out of one.
struct Carried {
    source: WlDataSource,
    load: Load,
    icon: Option<(WlSurface, Option<WpViewport>, Picture)>,
    /// The pointer has left the window for it.
    began: bool,
    over: Option<Instant>,
}

impl Drop for Carried {
    fn drop(&mut self) {
        self.source.destroy();
        if let Some((surface, port, _)) = &self.icon {
            port.iter().for_each(WpViewport::destroy);
            surface.destroy();
        }
    }
}

/// Pointers as pictures, for displays that do not draw them by name.
struct Drawn {
    pointers: Pointers,
    surface: WlSurface,
    known: HashMap<&'static str, (Picture, (i32, i32))>,
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.buffer.destroy();
        let _ = unsafe { munmap(self.at.cast(), (self.size.0 * self.size.1) as usize * 4) };
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        match &self.role {
            Role::Top(xdg, top, frame) => {
                frame.iter().for_each(ZxdgToplevelDecorationV1::destroy);
                top.destroy();
                xdg.destroy();
            }
            Role::Menu(xdg, popup) => {
                popup.destroy();
                xdg.destroy();
            }
            Role::Layer(layer) => layer.destroy(),
        }
        self.effect.iter().for_each(ExtBackgroundEffectSurfaceV1::destroy);
        self.blur.iter().for_each(OrgKdeKwinBlur::release);
        self.fine.iter().for_each(WpFractionalScaleV1::destroy);
        self.port.iter().for_each(WpViewport::destroy);
        self.surface.destroy();
    }
}

impl Output {
    fn scale(&self) -> f32 {
        let wide = if self.lies { self.mode.1 } else { self.mode.0 };
        if self.plain.0 <= 0 || wide <= 0 {
            return self.whole as f32;
        }
        // Displays count scales in parts of 120.
        ((wide as f32 / self.plain.0 as f32 * 120.0).round() / 120.0).clamp(0.5, 5.0)
    }

    fn area(&self) -> Rect {
        let (scale, (w, h)) = (self.scale(), if self.lies { (self.mode.1, self.mode.0) } else { self.mode });
        Rect::new(self.at.0 as f32 * scale, self.at.1 as f32 * scale, w as f32, h as f32)
    }
}

impl Window {
    fn real(&self) -> (i32, i32) {
        let real = |long: i32| ((long as f32 * self.scale).round() as i32).max(1);
        (real(self.plain.0), real(self.plain.1))
    }

    /// Without the clear edge around it.
    fn solid(&self) -> (i32, i32) {
        ((self.plain.0 - self.air * 2).max(1), (self.plain.1 - self.air * 2).max(1))
    }

    /// How much its shadow adds on each side, in the measures of the display.
    fn rim(&self) -> i32 {
        let has_one = matches!(self.make, Make::Framed | Make::Small) && !self.state.fills();
        if has_one { rim::WIDE } else { 0 }
    }

    fn measure(&mut self, size: (i32, i32)) {
        let plain = |long: i32| ((long as f32 / self.scale).round() as i32).max(1);
        (self.size, self.plain) = (size, (plain(size.0), plain(size.1)));
    }
}

impl Desk {
    fn window(&mut self, id: Id) -> Option<&mut Window> {
        self.windows.iter_mut().find(|window| window.id == id)
    }

    fn body(&mut self, id: Id) -> Option<&mut Body> {
        self.window(id)?.body.as_mut()
    }

    /// The window that a menu belongs to, however deep it is.
    fn root(&mut self, id: Id) -> Id {
        let mut at = id;
        while let Some(parent) = self.body(at).and_then(|body| body.parent) {
            at = parent;
        }
        at
    }

    fn picture(&self, w: i32, h: i32) -> Option<Picture> {
        let bytes = w as usize * h as usize * 4;
        let file = memory(bytes)?;
        let at = unsafe { mmap(std::ptr::null_mut(), bytes, ProtFlags::READ | ProtFlags::WRITE, MapFlags::SHARED, &file, 0) }.ok()?;
        let pool = self.shm.create_pool(file.as_fd(), bytes as i32, &self.qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &self.qh, ());
        pool.destroy();
        Some(Picture { buffer, at: at.cast(), size: (w, h), is_read: false })
    }

    /// What a new menu or hint hangs on.
    fn parent_for(&self) -> Option<Id> {
        let has_body = |window: &&Window| window.body.is_some();
        let menu = self.windows.iter().filter(has_body).rev().find(|window| self.menus && window.make == Make::Menu);
        let used = self.windows.iter().filter(has_body).find(|window| Some(window.id) == self.used);
        menu.or(used).map(|window| window.id)
    }

    fn place_menu(&self, window: &Window, parent: &Window) -> XdgPositioner {
        let place = self.shell.create_positioner(&self.qh, ());
        let away = |to: i32, from: i32| ((to - from) as f32 / parent.scale).round() as i32 + window.air - parent.air;
        let (x, y) = (away(window.at.0, parent.at.0), away(window.at.1, parent.at.1));
        // What it hangs on has to lie in the parent.
        let (inside_x, inside_y) = (x.clamp(0, parent.solid().0 - 1), y.clamp(0, parent.solid().1 - 1));
        place.set_size(window.solid().0, window.solid().1);
        place.set_anchor_rect(inside_x, inside_y, 1, 1);
        place.set_anchor(xdg_positioner::Anchor::TopLeft);
        place.set_gravity(Gravity::BottomRight);
        place.set_offset(x - inside_x, y - inside_y);
        place.set_constraint_adjustment(ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY);
        place
    }

    /// Gives a window what the display shows of it, and asks how large that may be.
    fn unfold(&mut self, id: Id) {
        let Some(at) = self.windows.iter().position(|window| window.id == id && window.body.is_none()) else { return };
        let window = &self.windows[at];
        let qh = &self.qh;
        // Where nothing may lie over everything, it at least lies over the window that was used last.
        let hangs = window.make == Make::Menu || window.make == Make::Card && self.layers.is_none();
        let parent = if hangs { self.parent_for() } else { None };
        let parent = parent.and_then(|id| self.windows.iter().find(|window| window.id == id));
        let curtains = if window.is_surrounded { self.hang(id) } else { Vec::new() };
        let surface = self.compositor.create_surface(qh, id);
        let port = self.viewporter.as_ref().map(|port| port.get_viewport(&surface, qh, ()));
        let fine = self.fine_scales.as_ref().filter(|_| port.is_some()).map(|fine| fine.get_fractional_scale(&surface, qh, id));
        let role = match (window.make, parent, &self.layers) {
            (Make::Menu | Make::Card, Some(parent), _) => {
                let xdg = self.shell.get_xdg_surface(&surface, qh, id);
                let place = self.place_menu(window, parent);
                let over = match parent.body.as_ref().map(|body| &body.role) {
                    Some(Role::Top(xdg, ..) | Role::Menu(xdg, _)) => Some(xdg),
                    _ => None,
                };
                let popup = xdg.get_popup(over, &place, qh, id);
                xdg.set_window_geometry(window.air, window.air, window.solid().0, window.solid().1);
                if let Some(Role::Layer(layer)) = parent.body.as_ref().map(|body| &body.role) {
                    layer.get_popup(&popup);
                }
                place.destroy();
                if let Some(seat) = self.seat.as_ref().filter(|_| self.menus) {
                    popup.grab(seat, self.press);
                }
                Role::Menu(xdg, popup)
            }
            (Make::Menu | Make::Card | Make::Overlay, _, Some(layers)) => {
                let centre = (window.at.0 as f32 + window.size.0 as f32 / 2.0, window.at.1 as f32 + window.size.1 as f32 / 2.0);
                let output = self.outputs.iter().find(|output| output.area().has(centre.0, centre.1)).or(self.outputs.first());
                let level = match window.duty {
                    Some(Duty::Strip) => Layer::Top,
                    // Above whatever else may draw a background.
                    Some(Duty::Ground) => Layer::Bottom,
                    _ => Layer::Overlay,
                };
                let layer = layers.get_layer_surface(&surface, output.map(|output| &output.wl), level, "ksuite".into(), qh, id);
                let corner = output.map_or((0.0, 0.0), |output| (output.area().x, output.area().y));
                let (anchor, zone) = match window.duty {
                    Some(Duty::Strip) => (Anchor::Top | Anchor::Left | Anchor::Right, window.plain.1),
                    Some(Duty::Ground) => (Anchor::all(), -1),
                    _ => (Anchor::Top | Anchor::Left, -1),
                };
                layer.set_anchor(anchor);
                layer.set_exclusive_zone(zone);
                let keys = if window.make == Make::Overlay { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None };
                layer.set_keyboard_interactivity(keys);
                if window.duty == Some(Duty::Ghost) {
                    let nowhere = self.compositor.create_region(qh, ());
                    surface.set_input_region(Some(&nowhere));
                    nowhere.destroy();
                }
                lay(&layer, window, corner);
                Role::Layer(layer)
            }
            _ => {
                let xdg = self.shell.get_xdg_surface(&surface, qh, id);
                let top = xdg.get_toplevel(qh, id);
                top.set_title(window.title.clone());
                top.set_app_id(program_name());
                let plain = |long: i32| (long as f32 / window.scale).ceil() as i32;
                if window.make == Make::Framed {
                    top.set_min_size(plain(window.least.0), plain(window.least.1));
                } else {
                    top.set_min_size(window.plain.0, window.plain.1);
                    top.set_max_size(window.plain.0, window.plain.1);
                }
                let owner = window.owner.and_then(|id| self.windows.iter().find(|window| window.id == id)?.body.as_ref());
                if let Some(Role::Top(_, owner, _)) = owner.map(|body| &body.role) {
                    top.set_parent(Some(owner));
                }
                let frame = self.frames.as_ref().map(|frames| frames.get_toplevel_decoration(&top, qh, ()));
                frame.iter().for_each(|frame| frame.set_mode(Mode::ClientSide));
                Role::Top(xdg, top, frame)
            }
        };
        surface.commit();
        let parent = parent.map(|parent| parent.id);
        self.curtains.extend(curtains);
        self.windows[at].body = Some(Body { surface, role, port, fine, pictures: Vec::new(), parent, ready: false, wanted: None, room: (i32::MAX, i32::MAX), whole: 1, rim: None, told: None, effect: None, blur: None, blurred: Vec::new(), reach: Vec::new() });
    }

    /// Covers every screen for a window that is about to appear. What others keep free for themselves stays free.
    fn hang(&self, id: Id) -> Vec<Curtain> {
        let (Some(layers), Some(viewporter)) = (&self.layers, &self.viewporter) else { return Vec::new() };
        let hang = |output: &Output| {
            let surface = self.compositor.create_surface(&self.qh, id);
            let port = viewporter.get_viewport(&surface, &self.qh, ());
            let layer = layers.get_layer_surface(&surface, Some(&output.wl), Layer::Overlay, "ksuite-curtain".into(), &self.qh, id);
            layer.set_anchor(Anchor::all());
            surface.commit();
            Curtain { id, surface, layer, port, cloth: None }
        };
        self.outputs.iter().map(hang).collect()
    }

    /// Takes a window from the screen, and first what hangs on it.
    fn fold(&mut self, id: Id) {
        while let Some(child) = self.windows.iter().rev().find(|window| window.body.as_ref().is_some_and(|body| body.parent == Some(id))).map(|window| window.id) {
            self.fold(child);
        }
        if let Some(window) = self.window(id) {
            (window.body, window.state) = (None, State::default());
        }
        self.curtains.retain(|curtain| curtain.id != id);
        self.over = self.over.filter(|(over, ..)| *over != id);
        if self.typed == Some(id) {
            self.typed = None;
        }
    }

    /// The display has said everything about a window's new size and state.
    fn settled(&mut self, id: Id) {
        let Some(window) = self.window(id) else { return };
        let Some(body) = window.body.as_mut() else { return };
        body.ready = true;
        let room = body.room;
        let Some((size, state)) = body.wanted.take() else { return self.news.push(News::Paint(id)) };
        if !window.state.fills() {
            window.usual = window.plain;
        }
        window.plain = match size {
            (w, h) if w > 0 && h > 0 => (w, h),
            _ if window.state.fills() && !state.fills() => window.usual,
            _ if window.make == Make::Framed => (window.plain.0.min(room.0), window.plain.1.min(room.1)),
            _ => window.plain,
        };
        let (real, before) = (window.real(), window.size);
        // Going there and back may end a pixel beside what was asked for.
        if (real.0 - before.0).abs() > 1 || (real.1 - before.1).abs() > 1 {
            window.size = real;
            self.news.push(News::Resized(id, real.0, real.1));
        }
        let Some(window) = self.window(id) else { return };
        if std::mem::replace(&mut window.state, state) != state {
            self.news.push(News::State(id, state));
        }
        self.news.push(News::Paint(id));
    }

    /// Tells the display where it has to blur what lies behind a window.
    fn blur(&mut self, at: usize, rim: i32) {
        let (qh, scale) = (self.qh.clone(), self.windows[at].scale);
        let Some(body) = self.windows[at].body.as_mut() else { return };
        let region = self.compositor.create_region(&qh, ());
        // KDE counts from the window itself, and not from the shadow around it.
        let rim = if self.effects.is_some() { rim } else { 0 };
        for (x, y, w, h) in &body.blurred {
            let plain = |long: i32| (long as f32 / scale).round() as i32;
            let (left, top) = (plain(*x), plain(*y));
            region.add(left + rim, top + rim, plain(x + w) - left, plain(y + h) - top);
        }
        let region_there = Some(&region).filter(|_| !body.blurred.is_empty());
        if let Some(effects) = &self.effects {
            body.effect.get_or_insert_with(|| effects.get_background_effect(&body.surface, &qh, ())).set_blur_region(region_there);
        } else if let Some(blurs) = &self.blurs {
            let old = body.blur.take();
            if region_there.is_some() {
                let blur = blurs.create(&body.surface, &qh, ());
                blur.set_region(region_there);
                blur.commit();
                body.blur = Some(blur);
            } else {
                blurs.unset(&body.surface);
            }
            old.iter().for_each(OrgKdeKwinBlur::release);
        }
        region.destroy();
    }

    fn scaled(&mut self, id: Id, scale: f32) {
        let Some(window) = self.window(id).filter(|window| window.scale != scale) else { return };
        window.scale = scale;
        let size = window.real();
        window.size = size;
        self.news.extend([News::Scale(id, scale), News::Resized(id, size.0, size.1), News::Paint(id)]);
    }

    fn here(&mut self, surface: &WlSurface) -> Option<Id> {
        let id = *surface.data::<Id>()?;
        self.body(id).filter(|body| body.surface == *surface)?;
        Some(id)
    }

    fn real(&mut self, id: Id, x: f64, y: f64) -> (f32, f32) {
        let (scale, rim) = self.window(id).map_or((1.0, 0.0), |window| (window.scale, window.rim() as f32));
        ((x as f32 - rim) * scale, (y as f32 - rim) * scale)
    }

    fn pressed(&mut self, serial: u32, id: Id) {
        self.press = serial;
        self.used = Some(self.root(id));
    }

    fn type_key(&mut self, code: u32) {
        let Some(id) = self.typed else { return };
        let id = self.root(id);
        let press = self.keys.press(code);
        if press.key != VK_NULL {
            self.news.push(News::Key(id, press.key, press.sign));
        }
        self.news.extend(press.letters.into_iter().map(|letter| News::Text(id, letter)));
    }

    fn repeat(&mut self) {
        let now = Instant::now();
        let Some((code, at)) = self.held.filter(|(_, at)| *at <= now) else { return };
        // After a long pause the key comes once, not as often as it was missed.
        self.held = Some((code, (at + self.pace.1).max(now)));
        self.type_key(code);
    }

    /// Menus have the keyboard for themselves here, which for the suite is still with the window under them.
    fn tell_focus(&mut self) {
        let now = self.typed.map(|id| self.root(id));
        if now == self.told || self.menus {
            return self.lost = None;
        }
        if now.is_none() && self.lost.get_or_insert_with(Instant::now).elapsed() < BETWEEN {
            return;
        }
        self.lost = None;
        self.news.extend(self.told.map(|id| News::Focus(id, false)));
        self.news.extend(now.map(|id| News::Focus(id, true)));
        self.told = now;
    }

    fn read(&self, offer: &WlDataOffer, kind: &str) -> Option<Vec<u8>> {
        let (from, to) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).ok()?;
        offer.receive(kind.into(), to.as_fd());
        self.conn.flush().ok()?;
        drop(to);
        let (mut file, mut all, mut part) = (File::from(from), Vec::new(), [0; 1 << 16]);
        while is_ready(file.as_fd(), PATIENCE) {
            match file.read(&mut part) {
                Ok(0) => return Some(all),
                Ok(count) => all.extend(&part[..count]),
                Err(_) => return None,
            }
        }
        None
    }

    fn forget_offer(&mut self, offer: &WlDataOffer) {
        self.offers.retain(|(own, _)| own != offer);
        offer.destroy();
    }

    fn draw_pointer(&mut self, pointer: Pointer, edge: Edge) -> Option<()> {
        let wl = self.pointer.clone()?;
        if self.drawn.is_none() {
            self.drawn = Some(Drawn { pointers: Pointers::new(None, None), surface: self.compositor.create_surface(&self.qh, 0), known: HashMap::new() });
        }
        let names = pointer_names(pointer, edge);
        let drawn = self.drawn.as_ref()?;
        if !names.iter().any(|name| drawn.known.contains_key(name)) {
            let (name, shape) = drawn.pointers.find(names)?;
            let picture = self.picture_of(shape.size, &shape.pixels)?;
            self.drawn.as_mut()?.known.insert(name, (picture, shape.hot));
        }
        let drawn = self.drawn.as_ref()?;
        let (picture, hot) = names.iter().find_map(|name| drawn.known.get(name))?;
        wl.set_cursor(self.entered, Some(&drawn.surface), hot.0, hot.1);
        drawn.surface.attach(Some(&picture.buffer), 0, 0);
        drawn.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        drawn.surface.commit();
        Some(())
    }

    fn picture_of(&self, (w, h): (i32, i32), pixels: &[u32]) -> Option<Picture> {
        let picture = self.picture(w, h)?;
        unsafe { std::slice::from_raw_parts_mut(picture.at, (w * h) as usize) }.copy_from_slice(pixels);
        Some(picture)
    }

    /// Something is over a window, here or somewhere else than before.
    fn visit(&mut self) {
        let Some(visitor) = self.visitor.as_ref().filter(|visitor| !visitor.paths.is_empty()) else { return };
        let ((x, y), paths) = (visitor.at, visitor.paths.clone());
        // Only where it is by now matters.
        if let Some(News::Drag(_, Drag::Over { x: old_x, y: old_y, .. })) = self.news.last_mut() {
            (*old_x, *old_y) = (x, y);
            return;
        }
        self.news.push(News::Drag(visitor.id, Drag::Over { x, y, paths }));
    }

    /// Some displays choose between moving and copying by the keys that are held, and some take what they like best.
    fn minds_keys(&self) -> bool {
        self.blurs.is_some() || self.layers.is_none()
    }

    /// The button is up again. If nobody says what came of it, that is all.
    fn carried_ends(&mut self) {
        self.carried.iter_mut().for_each(|carried| _ = carried.over.get_or_insert_with(Instant::now));
    }
}

impl Visitor {
    fn what_happens(&self) -> Fall {
        match self.decided {
            Some(fall @ (Fall::Copy | Fall::Move)) if self.answer != Some(Fall::Link) => fall,
            _ => self.answer.unwrap_or(Fall::Nothing),
        }
    }

    /// Whoever it is from may only hear of an end if both sides had agreed on something.
    fn is_agreed(&self) -> bool {
        self.answer.is_some_and(|fall| fall != Fall::Nothing) && self.decided.is_some_and(|fall| fall != Fall::Nothing)
    }
}

/// Puts something that lies over everything where it belongs on its screen, whose corner this is.
fn lay(layer: &ZwlrLayerSurfaceV1, window: &Window, corner: (f32, f32)) {
    let plain = |long: i32, from: f32| ((long as f32 - from) / window.scale).round() as i32;
    match window.duty {
        // It is as wide as the screen.
        Some(Duty::Strip) => return layer.set_size(0, window.plain.1 as u32),
        Some(Duty::Ground) => return layer.set_size(0, 0),
        _ => {}
    }
    layer.set_size(window.plain.0 as u32, window.plain.1 as u32);
    layer.set_margin(plain(window.at.1, corner.1), 0, 0, plain(window.at.0, corner.0));
}

fn is_ready(fd: BorrowedFd, patience: Duration) -> bool {
    let patience = Timespec { tv_sec: patience.as_secs() as _, tv_nsec: patience.subsec_nanos() as _ };
    poll(&mut [PollFd::from_borrowed_fd(fd, PollFlags::IN)], Some(&patience)).is_ok_and(|count| count > 0)
}

fn button(number: u32) -> Option<Button> {
    Some(match number {
        0x110 => Button::Left,
        0x111 => Button::Right,
        0x112 => Button::Middle,
        0x113 | 0x116 => Button::Back,
        0x114 | 0x115 => Button::Forward,
        _ => return None,
    })
}

fn shape(pointer: Pointer, edge: Edge) -> Shape {
    match (edge, pointer) {
        ((-1, 0), _) => Shape::WResize,
        ((1, 0), _) => Shape::EResize,
        ((0, -1), _) => Shape::NResize,
        ((0, 1), _) => Shape::SResize,
        ((-1, -1), _) => Shape::NwResize,
        ((1, -1), _) => Shape::NeResize,
        ((-1, 1), _) => Shape::SwResize,
        ((1, 1), _) => Shape::SeResize,
        (_, Pointer::Arrow | Pointer::Hidden) => Shape::Default,
        (_, Pointer::Text) => Shape::Text,
        (_, Pointer::Hand) => Shape::Pointer,
        (_, Pointer::Across) => Shape::EwResize,
        (_, Pointer::Down) => Shape::NsResize,
        (_, Pointer::Falling) => Shape::NwseResize,
        (_, Pointer::Rising) => Shape::NeswResize,
        (_, Pointer::Everywhere) => Shape::AllScroll,
        (_, Pointer::Cross) => Shape::Crosshair,
    }
}

impl Wayland {
    pub fn connect() -> Option<Self> {
        let conn = Connection::connect_to_env().ok()?;
        let (globals, mut queue) = registry_queue_init::<Desk>(&conn).ok()?;
        let qh = queue.handle();
        let mut desk = Desk {
            conn: conn.clone(),
            compositor: globals.bind(&qh, 4..=6, ()).ok()?,
            shm: globals.bind(&qh, 1..=1, ()).ok()?,
            shell: globals.bind(&qh, 1..=6, ()).ok()?,
            viewporter: globals.bind(&qh, 1..=1, ()).ok(),
            fine_scales: globals.bind(&qh, 1..=1, ()).ok(),
            frames: globals.bind(&qh, 1..=1, ()).ok(),
            layers: globals.bind(&qh, 1..=4, ()).ok(),
            activation: globals.bind(&qh, 1..=1, ()).ok(),
            sizes: globals.bind(&qh, 1..=3, ()).ok(),
            shapes: globals.bind(&qh, 1..=1, ()).ok(),
            clipboards: globals.bind(&qh, 3..=3, ()).ok(),
            effects: globals.bind(&qh, 1..=1, ()).ok(),
            blurs: globals.bind(&qh, 1..=1, ()).ok(),
            seat: globals.bind(&qh, 5..=9, ()).ok(),
            pointer: None,
            keyboard: None,
            touch: None,
            shape: None,
            clipboard: None,
            outputs: Vec::new(),
            windows: Vec::new(),
            news: Vec::new(),
            keys: Keys::new(None),
            press: 0,
            grip: 0,
            used: None,
            curtains: Vec::new(),
            entered: 0,
            over: None,
            finger: None,
            turned: 0.0,
            steps: None,
            typed: None,
            told: None,
            lost: None,
            pace: (Duration::from_millis(500), Duration::from_millis(33)),
            held: None,
            menus: false,
            copied: None,
            control: globals.bind(&qh, 1..=2, ()).ok().map(Control::new),
            offers: Vec::new(),
            selection: None,
            visitor: None,
            carried: None,
            drawn: None,
            pass: std::env::var("XDG_ACTIVATION_TOKEN").ok().filter(|pass| !pass.is_empty()),
            qh: qh.clone(),
        };
        desk.clipboard = desk.clipboards.as_ref().zip(desk.seat.as_ref()).map(|(all, seat)| all.get_data_device(seat, &qh, ()));
        let outputs = globals.contents().with_list(|list| list.iter().filter(|one| one.interface == WlOutput::interface().name).map(|one| (one.name, one.version)).collect::<Vec<_>>());
        outputs.into_iter().for_each(|(name, version)| desk.add_output(globals.registry(), name, version));
        // The first answers say what there is, the second what it is like.
        queue.roundtrip(&mut desk).ok()?;
        queue.roundtrip(&mut desk).ok()?;
        Some(Self { conn, queue, desk })
    }

    /// Reads everything that has come in.
    fn pump(&mut self) {
        loop {
            if let Err(error) = self.queue.dispatch_pending(&mut self.desk) {
                end(&self.conn, &error.to_string());
            }
            let _ = self.conn.flush();
            let Some(guard) = self.queue.prepare_read() else { continue };
            if !is_ready(guard.connection_fd(), Duration::ZERO) {
                return;
            }
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => return,
                Err(error) => end(&self.conn, &error.to_string()),
            }
        }
    }
}

/// The display is gone, and with it every window.
fn end(conn: &Connection, why: &str) -> ! {
    match conn.protocol_error() {
        Some(error) => eprintln!("Wayland: {} (code {}, {})", error.message, error.code, error.object_interface),
        None => eprintln!("Wayland: {why}"),
    }
    std::process::exit(1)
}

impl Desk {
    fn add_output(&mut self, registry: &WlRegistry, name: u32, version: u32) {
        let wl: WlOutput = registry.bind(name, version.min(4), &self.qh, name);
        let xdg = self.sizes.as_ref().map(|sizes| sizes.get_xdg_output(&wl, &self.qh, name));
        self.outputs.push(Output { wl, name, called: String::new(), xdg, at: (0, 0), plain: (0, 0), mode: (0, 0), rate: 60.0, whole: 1, lies: false });
    }

    fn output(&mut self, name: u32) -> Option<&mut Output> {
        self.outputs.iter_mut().find(|output| output.name == name)
    }
}

impl Screen for Wayland {
    fn fd(&self) -> BorrowedFd<'_> {
        self.conn.as_fd()
    }

    fn blends(&self) -> bool {
        true
    }

    fn take(&mut self) -> Vec<News> {
        self.pump();
        self.desk.repeat();
        self.desk.tell_focus();
        std::mem::take(&mut self.desk.news)
    }

    fn settle(&mut self) -> Option<Instant> {
        let _ = self.queue.dispatch_pending(&mut self.desk);
        let _ = self.conn.flush();
        if !self.desk.news.is_empty() {
            return Some(Instant::now());
        }
        let carried = self.desk.carried.as_ref().and_then(|carried| carried.over).map(|over| over + PATIENCE);
        [self.desk.held.map(|(_, at)| at), self.desk.lost.map(|lost| lost + BETWEEN), carried].into_iter().flatten().min()
    }

    fn monitors(&mut self) -> Vec<Monitor> {
        let free = |area: Rect| {
            // Of other programs' bars nobody is told.
            let strips = self.desk.windows.iter().filter(|window| window.duty == Some(Duty::Strip) && area.has(window.at.0 as f32 + 1.0, window.at.1 as f32 + 1.0));
            let tall = strips.map(|window| window.size.1 as f32).sum::<f32>();
            Rect::new(area.x, area.y + tall, area.w, area.h - tall)
        };
        self.desk.outputs.iter().map(|output| Monitor { area: output.area(), work: free(output.area()), scale: output.scale(), rate: output.rate }).collect()
    }

    fn pointer(&mut self) -> (i32, i32) {
        let Some((id, x, y)) = self.desk.over else { return (0, 0) };
        self.desk.window(id).map_or((0, 0), |window| (window.at.0 + x as i32, window.at.1 + y as i32))
    }

    fn named(&self, name: &str) -> Option<Rect> {
        self.desk.outputs.iter().find(|output| output.called == name).map(Output::area)
    }

    fn name_of(&self, area: Rect) -> Option<String> {
        self.desk.outputs.iter().find(|output| output.area() == area).map(|output| output.called.clone())
    }

    fn create(&mut self, id: Id, plan: &Plan) {
        let (x, y, w, h) = plan.place;
        let centre = ((x + w / 2) as f32, (y + h / 2) as f32);
        let output = self.desk.outputs.iter().find(|output| output.area().has(centre.0, centre.1)).or(self.desk.outputs.first());
        let (scale, corner) = output.map_or((1.0, (x, y)), |output| (output.scale(), (output.area().x as i32, output.area().y as i32)));
        let is_loose = matches!(plan.make, Make::Framed | Make::Small);
        let mut window = Window {
            id,
            make: plan.make,
            title: plan.title.into(),
            least: plan.least,
            owner: plan.owner,
            at: if is_loose { corner } else { (x, y) },
            size: (w, h),
            plain: (w, h),
            air: 0,
            usual: (w, h),
            scale,
            state: State::default(),
            is_frosted: false,
            duty: None,
            is_surrounded: false,
            body: None,
        };
        window.measure((w, h));
        window.usual = window.plain;
        if is_loose {
            self.desk.news.push(News::Moved(id, corner.0, corner.1));
        }
        self.desk.windows.push(window);
    }

    fn can_claim(&self) -> bool {
        self.desk.layers.is_some()
    }

    fn assign(&mut self, id: Id, duty: Duty) {
        self.desk.window(id).into_iter().for_each(|window| window.duty = Some(duty));
    }

    fn air(&mut self, id: Id, wide: i32) {
        self.desk.window(id).into_iter().for_each(|window| window.air = (wide as f32 / window.scale).round() as i32);
    }

    fn surround(&mut self, id: Id, on: bool) {
        let Some(window) = self.desk.window(id) else { return };
        window.is_surrounded = on;
        let is_shown = window.body.is_some();
        self.desk.curtains.retain(|curtain| curtain.id != id);
        // Curtains only end up behind a window that appears after them.
        if on && is_shown {
            self.desk.fold(id);
            self.show(id);
        }
    }

    fn close(&mut self, id: Id) {
        self.desk.fold(id);
        self.desk.windows.retain(|window| window.id != id);
        let _ = self.conn.flush();
    }

    fn show(&mut self, id: Id) {
        self.desk.unfold(id);
        let start = Instant::now();
        while self.desk.body(id).is_some_and(|body| !body.ready) && start.elapsed() < PATIENCE {
            if let Err(error) = self.queue.roundtrip(&mut self.desk) {
                end(&self.conn, &error.to_string());
            }
        }
        let Some(pass) = self.desk.pass.take() else { return };
        if let (Some(activation), Some(body)) = (self.desk.activation.clone(), self.desk.body(id)) {
            activation.activate(pass, &body.surface);
        }
    }

    fn hide(&mut self, id: Id) {
        self.desk.fold(id);
        let _ = self.conn.flush();
    }

    fn place(&mut self, id: Id, x: i32, y: i32, w: i32, h: i32) {
        let centre = ((x + w / 2) as f32, (y + h / 2) as f32);
        let output = self.desk.outputs.iter().find(|output| output.area().has(centre.0, centre.1));
        let (scale, corner) = output.map_or((None, (0.0, 0.0)), |output| (Some(output.scale()), (output.area().x, output.area().y)));
        let desk = &mut self.desk;
        let Some(at) = desk.windows.iter().position(|window| window.id == id) else { return };
        let window = &mut desk.windows[at];
        window.scale = scale.unwrap_or(window.scale);
        window.measure((w, h));
        if matches!(window.make, Make::Overlay | Make::Card | Make::Menu) {
            window.at = (x, y);
        }
        let window = &desk.windows[at];
        match window.body.as_ref().map(|body| (&body.role, body)) {
            Some((Role::Menu(_, popup), body)) if popup.version() >= 3 => {
                let Some(parent) = body.parent.and_then(|id| desk.windows.iter().find(|window| window.id == id)) else { return };
                let place = desk.place_menu(window, parent);
                popup.reposition(&place, 0);
                place.destroy();
            }
            Some((Role::Layer(layer), body)) => {
                lay(layer, window, corner);
                body.surface.commit();
            }
            _ => {}
        }
    }

    fn title(&mut self, id: Id, title: &str) {
        let Some(window) = self.desk.window(id) else { return };
        window.title = title.into();
        if let Some(Role::Top(_, top, _)) = window.body.as_ref().map(|body| &body.role) {
            top.set_title(title.into());
        }
    }

    fn focus(&mut self, id: Id) {
        let desk = &mut self.desk;
        if desk.told == Some(id) {
            return;
        }
        if let (Some(pass), Some(activation)) = (desk.pass.take(), desk.activation.clone()) {
            desk.body(id).iter().for_each(|body| activation.activate(pass.clone(), &body.surface));
            return;
        }
        // A new window gets the keyboard by itself. For one that is open already the display wants to know who asks.
        let from = desk.told.or(desk.used).and_then(|id| desk.body(id)).map(|body| body.surface.clone());
        let Some(to) = desk.body(id).map(|body| body.surface.clone()) else { return };
        let Some(activation) = &desk.activation else { return };
        let pass = activation.get_activation_token(&desk.qh, to);
        if let Some(seat) = &desk.seat {
            pass.set_serial(desk.press, seat);
        }
        from.iter().for_each(|from| pass.set_surface(from));
        pass.commit();
    }

    fn allow(&mut self, pass: &str) {
        self.desk.pass = Some(pass.into());
    }

    fn stay_on_top(&mut self, _: Id, _: bool) {}

    fn can_stay_on_top(&self) -> bool {
        false
    }

    fn set_state(&mut self, id: Id, state: State) {
        let Some(window) = self.desk.window(id) else { return };
        let before = window.state;
        let Some(Role::Top(_, top, _)) = window.body.as_ref().map(|body| &body.role) else { return };
        match (before.maximised, state.maximised) {
            (false, true) => top.set_maximized(),
            (true, false) => top.unset_maximized(),
            _ => {}
        }
        match (before.full, state.full) {
            (false, true) => top.set_fullscreen(None),
            (true, false) => top.unset_fullscreen(),
            _ => {}
        }
        if state.minimised && !before.minimised {
            top.set_minimized();
        }
    }

    fn drag(&mut self, id: Id) {
        let (press, seat) = (self.desk.press, self.desk.seat.clone());
        if let (Some(Role::Top(_, top, _)), Some(seat)) = (self.desk.body(id).map(|body| &body.role), seat) {
            top._move(&seat, press);
        }
    }

    fn pull(&mut self, id: Id, edge: Edge) {
        let side = match edge {
            (-1, -1) => ResizeEdge::TopLeft,
            (0, -1) => ResizeEdge::Top,
            (1, -1) => ResizeEdge::TopRight,
            (1, 0) => ResizeEdge::Right,
            (1, 1) => ResizeEdge::BottomRight,
            (0, 1) => ResizeEdge::Bottom,
            (-1, 1) => ResizeEdge::BottomLeft,
            _ => ResizeEdge::Left,
        };
        let (press, seat) = (self.desk.press, self.desk.seat.clone());
        if let (Some(Role::Top(_, top, _)), Some(seat)) = (self.desk.body(id).map(|body| &body.role), seat) {
            top.resize(&seat, press, side);
        }
    }

    fn present(&mut self, id: Id, canvas: &Canvas) -> bool {
        const MOST: usize = 4;
        let desk = &mut self.desk;
        let (w, h) = canvas.real_size();
        let Some(at) = desk.windows.iter().position(|window| window.id == id && window.size == (w, h)) else { return false };
        let window = &mut desk.windows[at];
        // Fully clear pixels let clicks through.
        let takes_part = window.make != Make::Framed && window.duty.is_none();
        let (plain, rim, scale, is_framed, is_frosted) = (window.plain, window.rim(), window.scale, window.make == Make::Framed, window.is_frosted);
        let Some(body) = window.body.as_mut().filter(|body| body.ready) else { return false };
        let outer = (plain.0 + rim * 2, plain.1 + rim * 2);
        // Without fine scales a picture has to be a whole number of times as large as the window.
        let size = match body.port {
            Some(_) if rim == 0 => (w, h),
            Some(_) => ((outer.0 as f32 * scale).round() as i32, (outer.1 as f32 * scale).round() as i32),
            None => (outer.0 * body.whole, outer.1 * body.whole),
        };
        body.pictures.retain(|picture| picture.is_read || picture.size == size);
        let free = body.pictures.iter().position(|picture| !picture.is_read);
        if free.is_none() && body.pictures.len() >= MOST {
            return true;
        }
        if rim > 0 && !body.rim.as_ref().is_some_and(|rim| rim.fits((w, h), size, scale)) {
            body.rim = Some(Rim::new((w, h), size, scale));
        }
        let mut picture = match free {
            Some(at) => body.pictures.swap_remove(at),
            None => match desk.picture(size.0, size.1) {
                Some(picture) => picture,
                None => return false,
            },
        };
        let Some(body) = desk.windows[at].body.as_mut() else { return false };
        let to = unsafe { std::slice::from_raw_parts_mut(picture.at, (size.0 * size.1) as usize) };
        let pixels = canvas.whole();
        match &body.rim {
            Some(shadow) if rim > 0 => shadow.compose(canvas, to),
            _ if size == (w, h) => to.copy_from_slice(pixels),
            _ => {
                let wide = w.min(size.0) as usize;
                to.fill(0);
                to.chunks_exact_mut(size.0 as usize).zip(pixels.chunks_exact(w as usize)).for_each(|(to, from)| to[..wide].copy_from_slice(&from[..wide]));
            }
        }
        match &body.port {
            Some(port) => port.set_destination(outer.0, outer.1),
            None => body.surface.set_buffer_scale(body.whole),
        }
        if let Role::Top(xdg, ..) = &body.role {
            if body.told.replace((plain, rim)) != Some((plain, rim)) {
                xdg.set_window_geometry(rim, rim, plain.0, plain.1);
                let grip = if is_framed && rim > 0 { rim::GRIP } else { 0 };
                let region = desk.compositor.create_region(&desk.qh, ());
                region.add(rim - grip, rim - grip, plain.0 + grip * 2, plain.1 + grip * 2);
                body.surface.set_input_region(Some(&region));
                region.destroy();
            }
        }
        if takes_part {
            let reach = glass::reach(canvas);
            if body.reach != reach {
                let region = desk.compositor.create_region(&desk.qh, ());
                for (x, y, w, h) in &reach {
                    let (left, top) = ((*x as f32 / scale).floor() as i32, (*y as f32 / scale).floor() as i32);
                    region.add(left, top, ((x + w) as f32 / scale).ceil() as i32 - left, ((y + h) as f32 / scale).ceil() as i32 - top);
                }
                body.surface.set_input_region(Some(&region));
                region.destroy();
                body.reach = reach;
            }
        }
        if is_frosted || !body.blurred.is_empty() {
            let pieces = if is_frosted { glass::pieces(canvas) } else { Vec::new() };
            if body.blurred != pieces {
                body.blurred = pieces;
                desk.blur(at, rim);
            }
        }
        let Some(body) = desk.windows[at].body.as_mut() else { return false };
        body.surface.attach(Some(&picture.buffer), 0, 0);
        body.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        body.surface.frame(&desk.qh, id);
        body.surface.commit();
        picture.is_read = true;
        body.pictures.push(picture);
        let _ = self.conn.flush();
        true
    }

    fn glass(&mut self, id: Id, is_frosted: bool) {
        self.desk.window(id).into_iter().for_each(|window| window.is_frosted = is_frosted);
    }

    fn point_with(&mut self, _: Id, pointer: Pointer, edge: Edge) {
        let desk = &mut self.desk;
        let Some(wl) = desk.pointer.clone() else { return };
        if pointer == Pointer::Hidden && edge == (0, 0) {
            return wl.set_cursor(desk.entered, None, 0, 0);
        }
        match &desk.shape {
            Some(device) => device.set_shape(desk.entered, shape(pointer, edge)),
            None => _ = desk.draw_pointer(pointer, edge),
        }
    }

    fn menus(&mut self, on: bool) {
        self.desk.menus = on;
    }

    fn copy(&mut self, what: Copied) {
        let desk = &mut self.desk;
        let unseen = if desk.typed.is_none() { desk.offer_unseen(&what) } else { None };
        let Some(source) = unseen.or_else(|| desk.offer(&what)) else { return };
        if let Some((old, _)) = desk.copied.replace((source, what)) {
            old.destroy();
        }
    }

    fn has_copied(&self) -> bool {
        self.desk.copied.is_some()
    }

    fn give_copied(&mut self) {
        while self.desk.copied.is_some() && self.queue.blocking_dispatch(&mut self.desk).is_ok() {}
    }

    fn kinds(&mut self) -> Vec<String> {
        if let Some((_, own)) = &self.desk.copied {
            return kinds_of(own);
        }
        let Some(offer) = &self.desk.selection else { return Vec::new() };
        self.desk.offers.iter().find(|(own, _)| own == offer).map(|(_, kinds)| kinds.clone()).unwrap_or_default()
    }

    fn paste(&mut self, kind: &str) -> Option<Vec<u8>> {
        if let Some((_, own)) = &self.desk.copied {
            return in_kind(own, kind).map(<[u8]>::to_vec);
        }
        let offer = self.desk.selection.clone()?;
        self.desk.read(&offer, kind)
    }

    fn answer(&mut self, fall: Fall) {
        let minds_keys = self.desk.minds_keys();
        let Some(visitor) = &mut self.desk.visitor else { return };
        if visitor.answer.replace(fall) == Some(fall) {
            return;
        }
        let first = match fall {
            Fall::Nothing => DndAction::None,
            Fall::Move => DndAction::Move,
            Fall::Copy | Fall::Link => DndAction::Copy,
        };
        let is_open = minds_keys && matches!(fall, Fall::Copy | Fall::Move);
        visitor.offer.accept(visitor.serial, (fall != Fall::Nothing).then(|| FILES.into()));
        visitor.offer.set_actions(if is_open { DndAction::Copy | DndAction::Move } else { first }, first);
        let _ = self.conn.flush();
    }

    fn carry(&mut self, id: Id, load: Load, picture: Option<&Canvas>) -> bool {
        let desk = &mut self.desk;
        let window = desk.windows.iter().find(|window| window.id == id);
        let (Some(all), Some(device), Some(window)) = (&desk.clipboards, &desk.clipboard, window) else { return false };
        let Some(body) = &window.body else { return false };
        let source = all.create_data_source(&desk.qh, ());
        kinds_of(&load.what).into_iter().for_each(|kind| source.offer(kind));
        source.set_actions(DndAction::Copy | DndAction::Move);
        let icon = picture.and_then(|canvas| {
            let (w, h) = canvas.real_size();
            let picture = desk.picture_of((w, h), canvas.whole())?;
            let surface = desk.compositor.create_surface(&desk.qh, 0);
            let port = desk.viewporter.as_ref().map(|all| all.get_viewport(&surface, &desk.qh, ()));
            let plain = |long: i32| (long as f32 / window.scale).round().max(1.0) as i32;
            port.iter().for_each(|port| port.set_destination(plain(w), plain(h)));
            Some((surface, port, picture))
        });
        device.start_drag(Some(&source), &body.surface, icon.as_ref().map(|(surface, ..)| surface), desk.grip);
        if let Some((surface, _, picture)) = &icon {
            surface.attach(Some(&picture.buffer), 0, 0);
            surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
            surface.commit();
        }
        desk.carried = Some(Carried { source, load, icon, began: false, over: None });
        let _ = self.conn.flush();
        true
    }

    fn is_carrying(&mut self) -> bool {
        self.desk.carried.take_if(|carried| carried.over.is_some_and(|over| over.elapsed() >= PATIENCE));
        self.desk.carried.is_some()
    }

    fn pass(&mut self, id: Id, program: &str) -> Option<String> {
        let (desk, given) = (&self.desk, Given::default());
        let pass = desk.activation.as_ref()?.get_activation_token(&desk.qh, given.clone());
        if let Some(seat) = &desk.seat {
            pass.set_serial(desk.press, seat);
        }
        let window = desk.windows.iter().find(|window| window.id == id);
        window.and_then(|window| window.body.as_ref()).iter().for_each(|body| pass.set_surface(&body.surface));
        pass.set_app_id(program.into());
        pass.commit();
        let came = self.queue.roundtrip(&mut self.desk);
        pass.destroy();
        came.ok()?;
        let given = given.lock().ok()?.take();
        given
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Desk {
    fn event(desk: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == WlOutput::interface().name => desk.add_output(registry, name, version),
            wl_registry::Event::GlobalRemove { name } => {
                let Some(at) = desk.outputs.iter().position(|output| output.name == name) else { return };
                desk.outputs.remove(at).xdg.iter().for_each(ZxdgOutputV1::destroy);
                desk.news.push(News::Screens);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for Desk {
    fn event(desk: &mut Self, _: &WlOutput, event: wl_output::Event, name: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let has_sizes = desk.sizes.is_some();
        let Some(output) = desk.output(*name) else { return };
        match event {
            wl_output::Event::Geometry { x, y, transform, .. } => {
                use wl_output::Transform as Turn;
                output.lies = matches!(transform, WEnum::Value(Turn::_90 | Turn::_270 | Turn::Flipped90 | Turn::Flipped270));
                if !has_sizes {
                    output.at = (x, y);
                }
            }
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, refresh } if flags.contains(wl_output::Mode::Current) => {
                output.mode = (width, height);
                output.rate = if refresh > 0 { refresh as f32 / 1000.0 } else { 60.0 };
            }
            wl_output::Event::Scale { factor } => output.whole = factor.max(1),
            wl_output::Event::Name { name } => output.called = name,
            wl_output::Event::Done => desk.news.push(News::Screens),
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, u32> for Desk {
    fn event(desk: &mut Self, _: &ZxdgOutputV1, event: zxdg_output_v1::Event, name: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let Some(output) = desk.output(*name) else { return };
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => output.at = (x, y),
            zxdg_output_v1::Event::LogicalSize { width, height } => output.plain = (width, height),
            _ => return,
        }
        desk.news.push(News::Screens);
    }
}

impl Dispatch<WlSurface, Id> for Desk {
    fn event(desk: &mut Self, surface: &WlSurface, event: wl_surface::Event, _: &Id, _: &Connection, _: &QueueHandle<Self>) {
        let Some(id) = desk.here(surface) else { return };
        match event {
            wl_surface::Event::Enter { output } => {
                let Some(output) = desk.outputs.iter().find(|own| own.wl == output) else { return };
                let (corner, whole) = ((output.area().x as i32, output.area().y as i32), output.whole);
                let has_own_word = surface.version() >= wl_surface::EVT_PREFERRED_BUFFER_SCALE_SINCE;
                let Some(window) = desk.window(id) else { return };
                let Some(body) = window.body.as_mut() else { return };
                let scales = body.fine.is_none() && !has_own_word && body.whole != whole;
                if scales {
                    body.whole = whole;
                }
                if matches!(window.make, Make::Framed | Make::Small) && window.at != corner {
                    window.at = corner;
                    desk.news.push(News::Moved(id, corner.0, corner.1));
                }
                if scales {
                    desk.scaled(id, whole as f32);
                }
            }
            wl_surface::Event::PreferredBufferScale { factor } => {
                let Some(body) = desk.body(id).filter(|body| body.fine.is_none()) else { return };
                body.whole = factor.max(1);
                desk.scaled(id, factor.max(1) as f32);
            }
            _ => {}
        }
    }
}

impl Dispatch<WpFractionalScaleV1, Id> for Desk {
    fn event(desk: &mut Self, fine: &WpFractionalScaleV1, event: wp_fractional_scale_v1::Event, id: &Id, _: &Connection, _: &QueueHandle<Self>) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if desk.body(*id).is_some_and(|body| body.fine.as_ref() == Some(fine)) {
                desk.scaled(*id, scale as f32 / 120.0);
            }
        }
    }
}

impl Dispatch<XdgWmBase, ()> for Desk {
    fn event(_: &mut Self, shell: &XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            shell.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, Id> for Desk {
    fn event(desk: &mut Self, xdg: &XdgSurface, event: xdg_surface::Event, id: &Id, _: &Connection, _: &QueueHandle<Self>) {
        let xdg_surface::Event::Configure { serial } = event else { return };
        if desk.body(*id).is_some_and(|body| matches!(&body.role, Role::Top(own, ..) | Role::Menu(own, _) if own == xdg)) {
            xdg.ack_configure(serial);
            desk.settled(*id);
        }
    }
}

impl Dispatch<XdgToplevel, Id> for Desk {
    fn event(desk: &mut Self, top: &XdgToplevel, event: xdg_toplevel::Event, id: &Id, _: &Connection, _: &QueueHandle<Self>) {
        let Some(body) = desk.body(*id).filter(|body| matches!(&body.role, Role::Top(_, own, _) if own == top)) else { return };
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                const MAXIMISED: u32 = 1;
                const FULL: u32 = 2;
                const TILED: std::ops::RangeInclusive<u32> = 5..=8;
                const UNSEEN: u32 = 9;
                let has = |wanted: &dyn Fn(u32) -> bool| states.chunks_exact(4).any(|one| wanted(u32::from_ne_bytes([one[0], one[1], one[2], one[3]])));
                let state = State { maximised: has(&|one| one == MAXIMISED), minimised: has(&|one| one == UNSEEN), full: has(&|one| one == FULL), tiled: has(&|one| TILED.contains(&one)) };
                body.wanted = Some(((width, height), state));
            }
            xdg_toplevel::Event::ConfigureBounds { width, height } => {
                body.room = if width > 0 && height > 0 { (width, height) } else { (i32::MAX, i32::MAX) };
            }
            xdg_toplevel::Event::Close => desk.news.push(News::Close(*id)),
            _ => {}
        }
    }
}

impl Dispatch<XdgPopup, Id> for Desk {
    fn event(desk: &mut Self, popup: &XdgPopup, event: xdg_popup::Event, id: &Id, _: &Connection, _: &QueueHandle<Self>) {
        let Some(body) = desk.body(*id).filter(|body| matches!(&body.role, Role::Menu(_, own) if own == popup)) else { return };
        match event {
            xdg_popup::Event::Configure { x, y, .. } => {
                let Some((from, scale, air)) = body.parent.and_then(|id| desk.window(id)).map(|parent| (parent.at, parent.scale, parent.air)) else { return };
                let Some(window) = desk.window(*id) else { return };
                let real = |from: i32, to: i32| from + ((to + air - window.air) as f32 * scale).round() as i32;
                let at = (real(from.0, x), real(from.1, y));
                if std::mem::replace(&mut window.at, at) != at {
                    desk.news.push(News::Moved(*id, at.0, at.1));
                }
            }
            xdg_popup::Event::PopupDone => desk.news.push(News::Dismissed),
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, Id> for Desk {
    fn event(desk: &mut Self, layer: &ZwlrLayerSurfaceV1, event: zwlr_layer_surface_v1::Event, id: &Id, _: &Connection, _: &QueueHandle<Self>) {
        if let Some(at) = desk.curtains.iter().position(|curtain| curtain.layer == *layer) {
            let zwlr_layer_surface_v1::Event::Configure { serial, width, height } = event else { return };
            layer.ack_configure(serial);
            let cloth = desk.picture(1, 1);
            let curtain = &mut desk.curtains[at];
            curtain.port.set_destination(width.max(1) as i32, height.max(1) as i32);
            curtain.surface.attach(cloth.as_ref().map(|cloth| &cloth.buffer), 0, 0);
            curtain.surface.damage_buffer(0, 0, 1, 1);
            curtain.surface.commit();
            curtain.cloth = cloth;
            return;
        }
        let Some(body) = desk.body(*id).filter(|body| matches!(&body.role, Role::Layer(own) if own == layer)) else { return };
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                layer.ack_configure(serial);
                body.ready = true;
                desk.news.push(News::Paint(*id));
            }
            zwlr_layer_surface_v1::Event::Closed => desk.news.push(News::Close(*id)),
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, Id> for Desk {
    fn event(desk: &mut Self, _: &WlCallback, event: wl_callback::Event, id: &Id, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = event {
            desk.news.push(News::Ready(*id));
        }
    }
}

impl Dispatch<WlBuffer, ()> for Desk {
    fn event(desk: &mut Self, buffer: &WlBuffer, event: wl_buffer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = event {
            let pictures = desk.windows.iter_mut().filter_map(|window| window.body.as_mut()).flat_map(|body| &mut body.pictures);
            pictures.filter(|picture| picture.buffer == *buffer).for_each(|picture| picture.is_read = false);
        }
    }
}

impl Dispatch<WlSeat, ()> for Desk {
    fn event(desk: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event else { return };
        if has.contains(Capability::Pointer) && desk.pointer.is_none() {
            let pointer = seat.get_pointer(qh, ());
            desk.shape = desk.shapes.as_ref().map(|shapes| shapes.get_pointer(&pointer, qh, ()));
            desk.pointer = Some(pointer);
        } else if !has.contains(Capability::Pointer) {
            desk.shape.take().into_iter().for_each(|shape| shape.destroy());
            desk.pointer.take().into_iter().for_each(|pointer| pointer.release());
        }
        if has.contains(Capability::Keyboard) && desk.keyboard.is_none() {
            desk.keyboard = Some(seat.get_keyboard(qh, ()));
        } else if !has.contains(Capability::Keyboard) {
            desk.keyboard.take().into_iter().for_each(|keyboard| keyboard.release());
        }
        if has.contains(Capability::Touch) && desk.touch.is_none() {
            desk.touch = Some(seat.get_touch(qh, ()));
        } else if !has.contains(Capability::Touch) {
            desk.touch.take().into_iter().for_each(|touch| touch.release());
        }
    }
}

impl Dispatch<WlPointer, ()> for Desk {
    fn event(desk: &mut Self, _: &WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_pointer::Event::Enter { serial, surface, surface_x, surface_y } => {
                desk.entered = serial;
                if let Some(curtain) = desk.curtains.iter().find(|curtain| curtain.surface == surface) {
                    desk.over = Some((curtain.id, FAR, FAR));
                    return;
                }
                let Some(id) = desk.here(&surface) else { return };
                let (x, y) = desk.real(id, surface_x, surface_y);
                desk.over = Some((id, x, y));
                desk.news.push(News::Pointer(id, x, y));
                if desk.carried.as_ref().is_some_and(|carried| carried.began) {
                    desk.carried_ends();
                }
            }
            wl_pointer::Event::Leave { .. } => {
                desk.carried.iter_mut().for_each(|carried| carried.began = true);
                desk.news.extend(desk.over.take().map(|(id, ..)| News::Left(id)));
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                let Some((id, ..)) = desk.over.filter(|(_, x, _)| *x != FAR) else { return };
                let (x, y) = desk.real(id, surface_x, surface_y);
                desk.over = Some((id, x, y));
                desk.news.push(News::Pointer(id, x, y));
            }
            wl_pointer::Event::Button { serial, button: number, state, .. } => {
                let (Some((id, x, y)), Some(button)) = (desk.over, button(number)) else { return };
                if state == WEnum::Value(ButtonState::Pressed) {
                    desk.grip = serial;
                    desk.pressed(serial, id);
                    desk.news.push(News::Press(id, button, x, y));
                } else {
                    // Too short for a drag.
                    desk.carried = None;
                    desk.news.push(News::Release(id, button, x, y));
                }
            }
            wl_pointer::Event::Axis { axis: WEnum::Value(Axis::VerticalScroll), value, .. } => desk.turned += value as f32,
            wl_pointer::Event::AxisDiscrete { axis: WEnum::Value(Axis::VerticalScroll), discrete } => *desk.steps.get_or_insert(0.0) += discrete as f32,
            wl_pointer::Event::AxisValue120 { axis: WEnum::Value(Axis::VerticalScroll), value120 } => *desk.steps.get_or_insert(0.0) += value120 as f32 / 120.0,
            wl_pointer::Event::Frame => {
                let by = desk.steps.take().unwrap_or(desk.turned / STEP);
                desk.turned = 0.0;
                if by != 0.0 {
                    desk.news.extend(desk.over.map(|(id, ..)| News::Wheel(id, -by)));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Desk {
    fn event(desk: &mut Self, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        /// X11 and the tables of letters count keys from 8 on.
        const FIRST: u32 = 8;
        match event {
            wl_keyboard::Event::Keymap { format: WEnum::Value(KeymapFormat::XkbV1), fd, size } => {
                if let Some(table) = letters(&fd, size as usize) {
                    desk.keys = Keys::new(Some(table));
                }
            }
            wl_keyboard::Event::Enter { surface, .. } => {
                desk.typed = desk.here(&surface);
                if let Some(id) = desk.typed {
                    desk.used = Some(desk.root(id));
                }
            }
            wl_keyboard::Event::Leave { surface, .. } => {
                if desk.typed.is_some() && desk.here(&surface) == desk.typed {
                    desk.typed = None;
                }
                desk.held = None;
            }
            wl_keyboard::Event::Key { serial, key, state, .. } => {
                let code = key + FIRST;
                if state != WEnum::Value(KeyState::Pressed) {
                    desk.held = desk.held.filter(|(held, _)| *held != code);
                    return;
                }
                let Some(id) = desk.typed else { return };
                desk.pressed(serial, id);
                desk.type_key(code);
                if desk.keys.repeats(code) && !desk.pace.1.is_zero() {
                    desk.held = Some((code, Instant::now() + desk.pace.0));
                }
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                desk.keys.follow(mods_depressed | mods_latched | mods_locked, group);
                desk.news.push(News::Held(desk.keys.held()));
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                let between = if rate > 0 { Duration::from_secs_f32(1.0 / rate as f32) } else { Duration::ZERO };
                desk.pace = (Duration::from_millis(delay.max(0) as u64), between);
            }
            _ => {}
        }
    }
}

/// Which letters are on the keys.
fn letters(file: &OwnedFd, size: usize) -> Option<kbvm::lookup::LookupTable> {
    let at = unsafe { mmap(std::ptr::null_mut(), size, ProtFlags::READ, MapFlags::PRIVATE, file, 0) }.ok()?;
    let text = unsafe { std::slice::from_raw_parts(at.cast::<u8>(), size) }.to_vec();
    let _ = unsafe { munmap(at, size) };
    let text = text.split(|byte| *byte == 0).next()?;
    let map = Context::default().keymap_from_bytes(Vec::new(), None, text).ok()?;
    Some(map.to_builder().build_lookup_table())
}

impl Dispatch<WlTouch, ()> for Desk {
    /// The first finger is the mouse with its left button down.
    fn event(desk: &mut Self, _: &WlTouch, event: wl_touch::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_touch::Event::Down { serial, surface, id: finger, x, y, .. } if desk.finger.is_none() => {
                let Some(id) = desk.here(&surface) else { return };
                let (x, y) = desk.real(id, x, y);
                desk.grip = serial;
                desk.pressed(serial, id);
                (desk.finger, desk.over) = (Some((finger, id)), Some((id, x, y)));
                desk.news.extend([News::Pointer(id, x, y), News::Press(id, Button::Left, x, y)]);
            }
            wl_touch::Event::Motion { id: finger, x, y, .. } => {
                let Some((_, id)) = desk.finger.filter(|(own, _)| *own == finger) else { return };
                let (x, y) = desk.real(id, x, y);
                desk.over = Some((id, x, y));
                desk.news.push(News::Pointer(id, x, y));
            }
            wl_touch::Event::Up { id: finger, .. } if desk.finger.is_some_and(|(own, _)| own == finger) => {
                desk.finger = None;
                desk.news.extend(desk.over.take().into_iter().flat_map(|(id, x, y)| [News::Release(id, Button::Left, x, y), News::Left(id)]));
            }
            wl_touch::Event::Cancel => {
                desk.finger = None;
                desk.news.extend(desk.over.take().map(|(id, ..)| News::Left(id)));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Desk {
    fn event(desk: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_device::Event::DataOffer { id } => desk.offers.push((id, Vec::new())),
            wl_data_device::Event::Selection { id } => {
                if let Some(old) = std::mem::replace(&mut desk.selection, id) {
                    desk.forget_offer(&old);
                }
            }
            wl_data_device::Event::Enter { serial, surface, x, y, id: Some(offer) } => {
                let Some(id) = desk.here(&surface) else { return };
                let has_files = desk.offers.iter().any(|(own, kinds)| *own == offer && kinds.iter().any(|kind| kind == FILES));
                let paths = match &desk.carried {
                    // Nobody can wait for an answer from itself.
                    Some(carried) => carried.load.paths.clone(),
                    None if has_files => Paths::new(desk.read(&offer, FILES).map(|list| super::uri::to_paths(&String::from_utf8_lossy(&list))).unwrap_or_default()),
                    None => Paths::default(),
                };
                offer.accept(serial, None);
                let at = desk.real(id, x, y);
                desk.visitor = Some(Visitor { offer, id, serial, at, paths, answer: None, decided: None });
                desk.visit();
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                let Some(id) = desk.visitor.as_ref().map(|visitor| visitor.id) else { return };
                let at = desk.real(id, x, y);
                desk.visitor.iter_mut().for_each(|visitor| visitor.at = at);
                desk.visit();
            }
            wl_data_device::Event::Leave => {
                if let Some(visitor) = desk.visitor.take() {
                    desk.forget_offer(&visitor.offer);
                    desk.news.push(News::Drag(visitor.id, Drag::Gone));
                }
            }
            wl_data_device::Event::Drop => {
                let Some(visitor) = desk.visitor.take() else { return };
                let (how, (x, y)) = (visitor.what_happens(), visitor.at);
                if visitor.is_agreed() {
                    visitor.offer.finish();
                }
                desk.forget_offer(&visitor.offer);
                desk.news.push(News::Drag(visitor.id, if how == Fall::Nothing { Drag::Gone } else { Drag::Fell { x, y, paths: visitor.paths, how } }));
            }
            _ => {}
        }
    }

    event_created_child!(Desk, WlDataDevice, [EVT_DATA_OFFER_OPCODE => (WlDataOffer, ())]);
}

impl Dispatch<WlDataOffer, ()> for Desk {
    fn event(desk: &mut Self, offer: &WlDataOffer, event: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => desk.offers.iter_mut().filter(|(own, _)| own == offer).for_each(|(_, kinds)| kinds.push(mime_type.clone())),
            wl_data_offer::Event::Action { dnd_action: WEnum::Value(action) } => {
                let fall = if action.contains(DndAction::Move) { Fall::Move } else if action.contains(DndAction::Copy) { Fall::Copy } else { Fall::Nothing };
                desk.visitor.iter_mut().filter(|visitor| visitor.offer == *offer).for_each(|visitor| visitor.decided = Some(fall));
            }
            _ => {}
        }
    }
}

/// What others ask for what was copied here.
enum Source {
    Usual(WlDataSource),
    Unseen(ZwlrDataControlSourceV1),
}

impl Source {
    fn destroy(&self) {
        match self {
            Self::Usual(source) => source.destroy(),
            Self::Unseen(source) => source.destroy(),
        }
    }
}

impl Desk {
    fn offer(&mut self, what: &Copied) -> Option<Source> {
        let source = self.clipboards.as_ref()?.create_data_source(&self.qh, ());
        kinds_of(what).into_iter().for_each(|kind| source.offer(kind));
        self.clipboard.as_ref()?.set_selection(Some(&source), self.press);
        Some(Source::Usual(source))
    }
}

impl Dispatch<WlDataSource, ()> for Desk {
    fn event(desk: &mut Self, source: &WlDataSource, event: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let is_carried = desk.carried.as_ref().is_some_and(|carried| carried.source == *source);
        let what = desk.carried.as_ref().filter(|_| is_carried).map(|carried| &carried.load.what);
        let Some(what) = what.or(desk.copied.as_ref().filter(|(own, _)| matches!(own, Source::Usual(own) if own == source)).map(|(_, what)| what)) else { return };
        match event {
            wl_data_source::Event::Send { fd, mime_type } => {
                let what = what.clone();
                // Whoever asked may take its time to read.
                std::thread::spawn(move || File::from(fd).write_all(in_kind(&what, &mime_type).unwrap_or_default()));
            }
            wl_data_source::Event::DndDropPerformed => desk.carried_ends(),
            wl_data_source::Event::DndFinished | wl_data_source::Event::Cancelled if is_carried => desk.carried = None,
            wl_data_source::Event::Cancelled => {
                source.destroy();
                desk.copied = None;
            }
            _ => {}
        }
    }
}

/// A pass that is given to another program.
type Given = Arc<Mutex<Option<String>>>;

impl Dispatch<XdgActivationTokenV1, Given> for Desk {
    fn event(_: &mut Self, _: &XdgActivationTokenV1, event: xdg_activation_token_v1::Event, given: &Given, _: &Connection, _: &QueueHandle<Self>) {
        if let (xdg_activation_token_v1::Event::Done { token }, Ok(mut given)) = (event, given.lock()) {
            *given = Some(token);
        }
    }
}

impl Dispatch<XdgActivationTokenV1, WlSurface> for Desk {
    fn event(desk: &mut Self, pass: &XdgActivationTokenV1, event: xdg_activation_token_v1::Event, surface: &WlSurface, _: &Connection, _: &QueueHandle<Self>) {
        if let (xdg_activation_token_v1::Event::Done { token }, Some(activation)) = (event, &desk.activation) {
            activation.activate(token, surface);
            pass.destroy();
        }
    }
}

delegate_noop!(Desk: WlCompositor);
delegate_noop!(Desk: WlRegion);
delegate_noop!(Desk: WlShmPool);
delegate_noop!(Desk: WlDataDeviceManager);
delegate_noop!(Desk: WpViewporter);
delegate_noop!(Desk: WpViewport);
delegate_noop!(Desk: WpFractionalScaleManagerV1);
delegate_noop!(Desk: WpCursorShapeManagerV1);
delegate_noop!(Desk: WpCursorShapeDeviceV1);
delegate_noop!(Desk: XdgActivationV1);
delegate_noop!(Desk: XdgPositioner);
delegate_noop!(Desk: ignore ExtBackgroundEffectManagerV1);
delegate_noop!(Desk: ExtBackgroundEffectSurfaceV1);
delegate_noop!(Desk: OrgKdeKwinBlurManager);
delegate_noop!(Desk: OrgKdeKwinBlur);
delegate_noop!(Desk: ZxdgDecorationManagerV1);
delegate_noop!(Desk: ZxdgOutputManagerV1);
delegate_noop!(Desk: ZwlrLayerShellV1);
delegate_noop!(Desk: ignore WlShm);
delegate_noop!(Desk: ignore ZxdgToplevelDecorationV1);
