//! The top bar: text and icons straight on the wallpaper, one bar per screen.

use crate::flyout::Kind;
use crate::status::{self, Order, Reader, Status};
use crate::vpn::{self, Tunnel};
use crate::{apps, keys, notices, spawn, volume};
use kit::popup::{self, Item};
use kit::window::monitor_area;
use kit::settings::Settings;
use kit::{rgba, scale, theme, Align, Button, Canvas, Event, Magnet, Rect, Spring, Style, Text, View, Win};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TICK: usize = 1;
/// How often the installer looks whether there is something for it to do.
const RENEWAL: Duration = Duration::from_secs(30 * 60);
/// Sent by Windows when a full-screen game starts or ends, among other things.
const APPBAR: u32 = WM_APP + 6;
/// Brings a new look at the wallpaper from the thread that took it.
const BACKDROP: u32 = WM_APP + 15;
/// The widest gap at the ends of the bar that still counts as part of the first or last button.
const CORNER: f32 = 24.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Home,
    Search,
    Browser,
    Cpu,
    Memory,
    Gpu,
    Clock,
    Media,
    Wallpaper,
    Tray,
    Mullvad,
    Volume,
    Bell,
    Power,
}

const PARTS: [(&str, Part); 14] = [
    ("home", Part::Home),
    ("search", Part::Search),
    ("browser", Part::Browser),
    ("cpu", Part::Cpu),
    ("memory", Part::Memory),
    ("gpu", Part::Gpu),
    ("clock", Part::Clock),
    ("media", Part::Media),
    ("wallpaper", Part::Wallpaper),
    ("tray", Part::Tray),
    ("mullvad", Part::Mullvad),
    ("volume", Part::Volume),
    ("bell", Part::Bell),
    ("power", Part::Power),
];

/// The user's settings for the bar, in the form it draws with.
#[derive(Clone)]
struct Look {
    height: i32,
    icon: f32,
    label: Style,
    spacing: f32,
    edge: f32,
    magnify: f32,
    reach: f32,
    damping: f32,
    /// Fixed ink, or none to follow the wallpaper.
    dark_ink: Option<bool>,
    refresh: u32,
    hides_taskbar: bool,
    sides: [Vec<Part>; 3],
}

impl Look {
    fn new(settings: &Settings) -> Self {
        let side = |name| {
            let part = |word: String| PARTS.iter().find(|(name, _)| *name == word).map(|(_, part)| *part);
            settings.words(name).into_iter().filter_map(part).collect()
        };
        Self {
            height: settings.number("height", 24.0, 80.0) as i32,
            icon: settings.number("icon size", 10.0, 48.0),
            label: Style::ui(settings.number("text size", 8.0, 32.0), 600),
            spacing: settings.number("spacing", 0.0, 60.0),
            edge: settings.number("edge", 0.0, 400.0),
            magnify: settings.number("magnify", 0.0, 150.0) / 100.0,
            reach: settings.number("reach", 20.0, 500.0),
            damping: 1.0 - settings.number("bounce", 0.0, 100.0) / 200.0,
            dark_ink: match settings.text("ink") {
                "dark" => Some(true),
                "light" => Some(false),
                _ => None,
            },
            refresh: (settings.number("refresh", 0.5, 60.0) * 1000.0) as u32,
            hides_taskbar: settings.text("hide taskbar") != "no",
            sides: [side("left"), side("center"), side("right")],
        }
    }

    fn shows(&self, part: Part) -> bool {
        self.sides.iter().any(|side| side.contains(&part))
    }
}

struct Zone {
    part: Part,
    side: usize,
    area: Rect,
    /// Where it takes clicks: its area, and the corner of the screen if it is next to one.
    target: Rect,
    glyph: Option<(&'static str, Style)>,
    label: String,
    label_width: f32,
    pressed: Spring,
    /// Dark ink on a light wallpaper, light ink on a dark one.
    dark_ink: bool,
}

/// State shared by the bars of all screens.
pub struct Hub {
    settings: Settings,
    reader: Reader,
    pub status: Status,
    long_clock: bool,
    bars: Vec<Win>,
    flyout: Win,
    menu: Win,
}

impl Hub {
    fn shows_notices(&self) -> bool {
        self.settings.text("notifications") != "no" && kit::notices::are_ours()
    }

    fn refresh(&mut self) {
        let status = self.reader.read(self.long_clock);
        self.show(status);
    }

    fn show(&mut self, status: Status) {
        if status != self.status {
            self.status = status;
            self.bars.iter().for_each(|bar| bar.redraw());
            self.flyout.redraw();
            crate::level::follow();
        }
    }
}

pub type Shared = Rc<RefCell<Hub>>;

/// Shows what was reported since the last reading. Skipped in the middle of another one.
pub fn catch_up(hub: &Shared) {
    if let Ok(mut hub) = hub.try_borrow_mut() {
        let mut status = hub.status.clone();
        status.catch_up();
        hub.show(status);
    }
}

pub struct Bar {
    hub: Shared,
    look: Look,
    text: Text,
    zones: Vec<Zone>,
    magnet: Magnet,
    /// How bright the wallpaper is along the bar, 0 to 255 for every column of pixels.
    backdrop: Vec<u8>,
    looking: bool,
    leads: bool,
    in_game: bool,
    alarms: crate::alarms::Watch,
    ticks: u32,
    /// When somebody last saw to a new version of the suite.
    renewed: Instant,
    /// Where windows find the buttons they are minimised into.
    docks: [i32; 3],
}

/// Creates a bar on every screen. `menu` is the Start menu's window.
pub fn create(menu: Win) -> Result<Shared> {
    let flyout = crate::flyout::create()?;
    let settings = Settings::load();
    let look = Look::new(&settings);
    let hub = Rc::new(RefCell::new(Hub {
        reader: Reader::new(&settings, look.shows(Part::Gpu)),
        settings,
        status: Status::default(),
        long_clock: false,
        bars: Vec::new(),
        flyout,
        menu,
    }));
    flyout.post(crate::flyout::ATTACH, Box::into_raw(Box::new(hub.clone())) as usize, 0);
    raise_bars(&hub, &look)?;
    let first = hub.borrow().bars[0].hwnd;
    status::watch_media(first);
    volume::watch(first);
    if look.shows(Part::Mullvad) {
        vpn::watch(first);
    }
    if hub.borrow().shows_notices() {
        // The same program of Windows showed the volume.
        crate::level::create(&hub)?;
        notices::start(&hub)?;
    }
    crate::tray::catch_up();
    Ok(hub)
}

fn raise_bars(hub: &Shared, look: &Look) -> Result<()> {
    let mut monitors: Vec<HMONITOR> = Vec::new();
    unsafe { EnumDisplayMonitors(None, None, Some(add_monitor), LPARAM(&mut monitors as *mut _ as isize)).ok()? };
    monitors.sort_by_key(|m| (monitor_area(*m, false).x as i32).abs());
    for (i, monitor) in monitors.into_iter().enumerate() {
        let view = Bar::new(hub.clone(), look.clone(), i == 0);
        let bar = Win::overlay("kshell bar", WS_EX_NOACTIVATE, Box::new(view))?;
        hub.borrow_mut().bars.push(bar);
        reserve_space(bar, monitor, look.height);
        bar.show(SW_SHOWNOACTIVATE);
        if game_in_front() {
            restack(bar, HWND_BOTTOM);
        }
        bar.timer(TICK, look.refresh, look.refresh / 5);
    }
    hub.borrow_mut().refresh();
    Ok(())
}

unsafe extern "system" fn add_monitor(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
    (*(list.0 as *mut Vec<HMONITOR>)).push(monitor);
    true.into()
}

fn game_in_front() -> bool {
    kit::sight::stage().is_taken()
}

fn is_behind_a_game(bar: Win) -> bool {
    let screen = |window| unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    game_in_front() && screen(unsafe { GetForegroundWindow() }) == screen(bar.hwnd)
}

fn restack(bar: Win, order: HWND) {
    let _ = unsafe { SetWindowPos(bar.hwnd, Some(order), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

/// Claims the strip at the top, so maximised windows stop below the bar.
fn reserve_space(bar: Win, monitor: HMONITOR, height: i32) {
    let (area, height) = (monitor_area(monitor, false), (height as f32 * scale::of_monitor(monitor)).round() as i32);
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: bar.hwnd,
        uCallbackMessage: APPBAR,
        uEdge: ABE_TOP,
        rc: RECT { left: area.x as i32, top: area.y as i32, right: area.right() as i32, bottom: area.y as i32 + height },
        ..Default::default()
    };
    unsafe {
        SHAppBarMessage(ABM_NEW, &mut data);
        SHAppBarMessage(ABM_QUERYPOS, &mut data);
        data.rc.bottom = data.rc.top + height;
        SHAppBarMessage(ABM_SETPOS, &mut data);
    }
    bar.place(data.rc.left, data.rc.top, data.rc.right - data.rc.left, height);
}

pub fn release_space(bar: Win) {
    let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: bar.hwnd, ..Default::default() };
    unsafe { SHAppBarMessage(ABM_REMOVE, &mut data) };
}

pub fn close_all(hub: &Shared) {
    hub.borrow().bars.iter().for_each(|bar| release_space(*bar));
}

pub fn volume_glyph(status: &Status) -> &'static str {
    match status.volume {
        _ if status.muted => "\u{E74F}",
        v if v <= 0.10 => "\u{E992}",
        v if v <= 0.30 => "\u{E993}",
        v if v <= 0.60 => "\u{E994}",
        _ => "\u{E995}",
    }
}

impl Bar {
    fn new(hub: Shared, look: Look, leads: bool) -> Self {
        Self { hub, look, text: Text::new(), zones: Vec::new(), magnet: Magnet::default(), backdrop: Vec::new(), looking: false, leads, in_game: false, alarms: Default::default(), ticks: 0, renewed: Instant::now(), docks: [0; 3] }
    }

    fn content(&mut self, part: Part, status: &Status) -> (Option<(&'static str, Style)>, String) {
        let label = self.look.label;
        let icon = |glyph| Some((glyph, Style::icon(self.look.icon)));
        match part {
            Part::Home => (icon("\u{E8A9}"), String::new()),
            Part::Search => (icon("\u{E71E}"), String::new()),
            Part::Browser => (icon("\u{E774}"), self.text.fit(status.browser.as_deref().unwrap_or_default(), label, 260.0)),
            Part::Cpu => (icon("\u{EEA1}"), format!("{}%", status.cpu)),
            Part::Memory => (icon("\u{E9D9}"), format!("{}%", status.memory)),
            Part::Gpu => (icon("\u{E7F4}"), format!("{}%", status.gpu)),
            Part::Clock => (None, status.clock.clone()),
            Part::Media => {
                let music = &status.media;
                let dash = if music.artist.is_empty() { "" } else { " - " };
                (None, self.text.fit(&format!("{}{dash}{}", music.title, music.artist), label, 190.0))
            }
            Part::Wallpaper => (icon("\u{E91B}"), String::new()),
            Part::Tray => (icon("\u{E70D}").filter(|_| status.programs > 0), String::new()),
            Part::Mullvad => match status.tunnel {
                Tunnel::Unknown => (None, String::new()),
                Tunnel::Off | Tunnel::Blocked => (icon("\u{E785}"), String::new()),
                Tunnel::Moving | Tunnel::On => (icon("\u{E72E}"), String::new()),
            },
            Part::Volume => (icon(volume_glyph(status)), String::new()),
            Part::Bell => (icon(if status.quiet { "\u{E708}" } else { "\u{F2A5}" }), String::new()),
            Part::Power => (icon("\u{E712}"), String::new()),
        }
    }

    fn layout(&mut self, width: f32) {
        let status = self.hub.borrow().status.clone();
        let mut old = std::mem::take(&mut self.zones);
        for (side, parts) in self.look.sides.clone().into_iter().enumerate() {
            let first = self.zones.len();
            let mut x = 0.0;
            for part in parts {
                let (glyph, label) = self.content(part, &status);
                if glyph.is_none() && label.is_empty() {
                    continue;
                }
                let label_width = self.text.width(&label, self.look.label);
                let icon = if glyph.is_some() { self.look.icon } else { 0.0 };
                let w = self.look.spacing + icon + gap(&glyph, label_width) + label_width;
                let before = old.iter().position(|z| z.part == part).map(|i| old.swap_remove(i));
                let (pressed, dark_ink) = before.map_or((Spring::at(0.0), true), |z| (z.pressed, z.dark_ink));
                let area = Rect::new(x, 0.0, w, self.look.height as f32);
                self.zones.push(Zone { part, side, area, target: area, glyph, label, label_width, pressed, dark_ink });
                x += w;
            }
            let start = match side {
                0 => self.look.edge,
                1 => (width - x) / 2.0,
                _ => width - self.look.edge - x,
            };
            self.zones[first..].iter_mut().for_each(|zone| {
                zone.area.x += start.round();
                zone.target = zone.area;
            });
        }
        if self.look.edge <= CORNER {
            if let Some(zone) = self.zones.iter_mut().find(|zone| zone.side == 0) {
                zone.target = Rect { x: 0.0, w: zone.area.right(), ..zone.area };
            }
            if let Some(zone) = self.zones.iter_mut().rfind(|zone| zone.side == 2) {
                zone.target.w = width - zone.area.x;
            }
        }
        self.choose_ink();
    }

    /// Writes the middle of the buttons that windows are minimised into on the bar's own window.
    fn mark_docks(&mut self, win: Win) {
        let buttons = [(Part::Home, kit::act::HOME), (Part::Cpu, kit::act::CPU), (Part::Browser, kit::act::BROWSER)];
        for (i, (part, name)) in buttons.into_iter().enumerate() {
            let x = self.zones.iter().find(|zone| zone.part == part).map_or(0, |zone| (zone.area.centre().0 * win.scale()) as i32);
            if x != self.docks[i] {
                self.docks[i] = x;
                let _ = unsafe { SetPropW(win.hwnd, name, Some(HANDLE(x as usize as *mut _))) };
            }
        }
    }

    /// How much each part's icon and text grow, and where the part then starts.
    ///
    /// Growth is spread like in the Dock: whatever is under the cursor stays there and
    /// everything else slides aside, so parts never overlap.
    fn swell(&self) -> Vec<(f32, f32, f32)> {
        let cursor = self.magnet.x.x;
        let mut swollen: Vec<(f32, f32, f32)> = Vec::with_capacity(self.zones.len());
        for side in 0..3 {
            let zones = || self.zones.iter().filter(move |zone| zone.side == side);
            let first = swollen.len();
            let (mut slid, mut anchor) = (0.0, 0.0);
            for zone in zones() {
                let Rect { x, w, .. } = zone.area;
                let half = (self.look.icon / 2.0).min(w / 2.0);
                let nearest = cursor.clamp(x + half, x + w - half);
                let growth = self.look.magnify * self.magnet.pull(nearest, self.magnet.y.x, self.look.reach, 0.0).strength;
                let icon = if zone.glyph.is_some() { growth } else { 0.0 };
                let text = if zone.label.is_empty() { 0.0 } else { (growth * 0.45).min(14.0 / zone.label_width) };
                let grown = icon * self.look.icon + text * zone.label_width;
                anchor += grown * ((cursor - x) / w).clamp(0.0, 1.0);
                swollen.push((1.0 + icon, 1.0 + text, x + slid));
                slid += grown;
            }
            swollen[first..].iter_mut().for_each(|(.., x)| *x -= anchor);
        }
        swollen
    }

    /// Picks ink that can be read on the wallpaper behind each part.
    fn choose_ink(&mut self) {
        for zone in &mut self.zones {
            if let Some(dark) = self.look.dark_ink {
                zone.dark_ink = dark;
                continue;
            }
            let real = |x: f32| (x * scale::now()) as usize;
            let end = real(zone.area.right()).min(self.backdrop.len());
            let behind = &self.backdrop[real(zone.area.x).min(end)..end];
            if !behind.is_empty() {
                let average = behind.iter().map(|light| *light as usize).sum::<usize>() / behind.len();
                // The dead band stops the ink from flickering on a moving wallpaper.
                zone.dark_ink = average > if zone.dark_ink { 115 } else { 140 };
            }
        }
    }

    /// Reading the screen can take several frames, so only the very first look is waited for.
    fn look_behind(&mut self, win: Win) {
        if self.look.dark_ink.is_some() || self.looking {
            return;
        }
        let (origin, (width, height)) = (win.screen(0.0, 0.0), win.real_size());
        let look = move || backdrop(origin, width, height);
        if self.backdrop.is_empty() {
            self.backdrop = look();
            return;
        }
        self.looking = true;
        let window = win.hwnd.0 as isize;
        std::thread::spawn(move || {
            let seen = Box::into_raw(Box::new(look()));
            Win { hwnd: HWND(window as *mut _) }.post(BACKDROP, seen as usize, 0);
        });
    }

    fn at(&self, x: f32, y: f32) -> Option<&Zone> {
        self.zones.iter().find(|zone| zone.target.has(x, y))
    }

    fn fly(&self, win: Win, kind: Kind, zone: Rect) {
        let anchor = win.screen(zone.x + zone.w / 2.0, self.look.height as f32);
        crate::flyout::open(kind, anchor);
    }

    fn click(&mut self, win: Win, button: Button, x: f32, y: f32) {
        let Some(zone) = self.at(x, y) else { return };
        let (part, area) = (zone.part, zone.area);
        match (part, button) {
            (Part::Home, Button::Right) => self.places(win, area),
            (Part::Home | Part::Search, _) => self.hub.borrow().menu.post(keys::TAPPED, 0, 0),
            (Part::Browser, button) => self.browser(button),
            (Part::Cpu | Part::Memory | Part::Gpu, _) => spawn(&["--open", apps::TASK_MANAGER, "open"]),
            (Part::Clock, Button::Left) => self.fly(win, Kind::Calendar, area),
            (Part::Clock, _) => {
                let mut hub = self.hub.borrow_mut();
                hub.long_clock = !hub.long_clock;
                hub.refresh();
            }
            (Part::Media, Button::Left) => self.fly(win, Kind::Sound, area),
            (Part::Media, _) => status::media(Order::Toggle),
            (Part::Volume, Button::Left) => self.fly(win, Kind::Sound, area),
            (Part::Volume, _) => {
                volume::toggle_mute();
                catch_up(&self.hub);
            }
            (Part::Wallpaper, Button::Left) => self.fly(win, Kind::Wallpapers, area),
            (Part::Wallpaper, _) => spawn(&["--wallpaper", "random"]),
            (Part::Tray, _) => self.fly(win, Kind::Tray, area),
            (Part::Mullvad, Button::Left) => vpn::toggle(),
            (Part::Mullvad, _) => vpn::open_app(),
            (Part::Bell, _) if !notices::are_ours() => spawn(&["--run", "ms-actioncenter:"]),
            (Part::Bell, Button::Left) => notices::toggle(win.screen(area.x, 0.0)),
            (Part::Bell, _) => {
                kit::notices::set_quiet(!kit::notices::is_quiet());
                catch_up(&self.hub);
            }
            (Part::Power, _) => self.fly(win, Kind::Power, area),
        }
    }

    fn places(&self, win: Win, area: Rect) {
        let entry = |id, name: &str, glyph| Item::new(id, name).glyph(glyph);
        let items = vec![
            entry(1, "Home", "\u{E80F}"),
            entry(2, "Downloads", "\u{E896}"),
            entry(3, "Documents", "\u{E8A5}"),
            entry(4, "Pictures", "\u{E91B}"),
            Item::line(),
            entry(8, "All windows and desktops", "\u{E7C4}").keys("Win+Tab"),
            entry(5, "Task Manager", "\u{E9D9}"),
            entry(6, "Settings", "\u{E713}"),
            entry(7, "Customise the bar", "\u{E70F}"),
        ];
        let bar = kit::settings::path();
        let bar = bar.to_string_lossy();
        let targets = ["shell:Profile", "shell:Downloads", "shell:Personal", "shell:My Pictures", "taskmgr.exe", "ms-settings:", &*bar];
        let chosen = popup::show(win, win.screen(area.x, self.look.height as f32), items);
        if chosen == Some(8) {
            return self.hub.borrow().menu.post(keys::OVERVIEW, 0, 0);
        }
        match chosen.and_then(|id| targets.get(id as usize - 1)) {
            Some(&"taskmgr.exe") => spawn(&["--open", apps::TASK_MANAGER, "open"]),
            Some(&"ms-settings:") => spawn(&["--open", "ms-settings:", "open"]),
            Some(target) => spawn(&["--run", target]),
            None => {}
        }
    }

    fn browser(&mut self, button: Button) {
        let hub = self.hub.borrow();
        let window = hub.reader.browser_windows.first().copied();
        match (button, window) {
            (Button::Left, Some(window)) => unsafe {
                if GetForegroundWindow() == window && !IsIconic(window).as_bool() {
                    // Asked like by its own button, a window of the suite leaves with an animation.
                    let _ = PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
                } else {
                    SwitchToThisWindow(window, true);
                }
            },
            (Button::Right, _) => spawn(&["--browser", hub.reader.browser_path(), "--incognito"]),
            _ => spawn(&["--browser", hub.reader.browser_path(), "--new-window"]),
        }
    }
}

impl View for Bar {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Timer(TICK) if self.leads => {
                self.ticks += 1;
                self.alarms.look(win);
                // Windows may hand out a tick in the middle of another reading; the next one will do.
                let Ok(mut hub) = self.hub.try_borrow_mut() else { return };
                if hub.settings.is_stale() {
                    drop(hub);
                    return crate::restart();
                }
                if keys::is_alone() {
                    crate::host::revive();
                } else if self.look.hides_taskbar {
                    crate::taskbar::hide();
                    crate::taskbar::keep_its_space_free();
                }
                hub.refresh();
                crate::talk::keep_awake();
                // About every half minute; ticks are further apart during a game.
                if self.ticks % if self.in_game { 2 } else { 15 } == 1 {
                    // Windows was told to leave notifications to us, or got them back.
                    if hub.shows_notices() != notices::are_ours() {
                        drop(hub);
                        return crate::restart();
                    }
                    hub.bars.iter().filter(|bar| !is_behind_a_game(**bar)).for_each(|bar| bar.post(WM_SETTINGCHANGE, 0, 0));
                    crate::thrift::see_to_spotify();
                    crate::brush::see_to_it();
                    if !self.in_game {
                        crate::wallpaper::see_to_slides();
                    }
                    crate::guarded::play(self.in_game);
                    crate::hush::keep(hub.settings.text("quiet wifi") == "yes" && hub.bars.iter().any(|bar| is_behind_a_game(*bar)));
                    if !self.in_game && self.renewed.elapsed() > RENEWAL {
                        self.renewed = Instant::now();
                        crate::renew(&hub.settings, "later");
                    }
                }
            }
            Event::Timer(crate::alarms::TIMER) => {
                win.stop_timer(crate::alarms::TIMER);
                self.alarms.look(win);
            }
            Event::User(status::MEDIA_CHANGED | vpn::CHANGED | volume::CHANGED, ..) => catch_up(&self.hub),
            Event::User(message, ..) if message == crate::host::news() => {
                crate::tray::catch_up();
                catch_up(&self.hub);
            }
            Event::User(APPBAR, what, on) if what == ABN_FULLSCREENAPP as usize => {
                self.in_game = on != 0;
                // During a game the bar only wakes to keep the other screen's clock right.
                let every = if self.in_game { self.look.refresh.max(15_000) } else { self.look.refresh };
                win.timer(TICK, every, every / 5);
                restack(win, if self.in_game { HWND_BOTTOM } else { HWND_TOP });
            }
            Event::User(APPBAR, what, _) if what == ABN_POSCHANGED as usize => {}
            Event::User(WM_SETTINGCHANGE, what, _) => {
                if self.leads && what == SPI_SETDESKWALLPAPER.0 as usize {
                    crate::dress_lock_screen();
                }
                self.look_behind(win);
            }
            Event::User(BACKDROP, seen, _) => {
                self.backdrop = *unsafe { Box::from_raw(seen as *mut Vec<u8>) };
                self.looking = false;
                win.redraw();
            }
            Event::User(WM_DISPLAYCHANGE, ..) if self.leads => crate::restart(),
            Event::User(message, ..) if self.leads && message == crate::desktop_is_back() => crate::restart(),
            Event::Move(x, y) => {
                self.magnet.follow(x, y, self.at(x, y).is_some());
                win.redraw();
            }
            Event::Leave => {
                self.magnet.release();
                self.zones.iter_mut().for_each(|zone| zone.pressed.to = 0.0);
                win.redraw();
            }
            Event::Down(_, x, y) => {
                self.zones.iter_mut().filter(|zone| zone.target.has(x, y)).for_each(|zone| zone.pressed.to = 1.0);
                win.redraw();
            }
            Event::Up(button, x, y) => {
                self.zones.iter_mut().for_each(|zone| zone.pressed.to = 0.0);
                win.redraw();
                self.click(win, button, x, y);
            }
            Event::Wheel(turns) => {
                let level = self.hub.borrow().status.volume;
                volume::set(level + turns * 0.02);
                catch_up(&self.hub);
            }
            _ => {}
        }
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        if self.backdrop.is_empty() {
            self.look_behind(win);
        }
        self.layout(c.w as f32);
        self.mark_docks(win);
        self.draw(c, dt)
    }
}

/// The brightness of the screen along the outermost rows of a bar, where nothing is ever drawn.
fn backdrop(origin: POINT, width: i32, height: i32) -> Vec<u8> {
    let canvas = Canvas::exact(width, height);
    unsafe {
        let screen = GetDC(None);
        let _ = BitBlt(canvas.dc, 0, 0, width, height, Some(screen), origin.x, origin.y, SRCCOPY);
        ReleaseDC(None, screen);
    }
    let (w, h) = (canvas.w as usize, canvas.h as usize);
    let rows = [0, 1, h - 2, h - 1].map(|y| &canvas.pixels()[y * w..][..w]);
    let light = |p: u32| ((p >> 16 & 255) * 3 + (p >> 8 & 255) * 6 + (p & 255)) / 10;
    (0..w).map(|x| (rows.iter().map(|row| light(row[x])).sum::<u32>() / 4) as u8).collect()
}

/// Room between an icon and the text that follows it.
fn gap(glyph: &Option<(&'static str, Style)>, label_width: f32) -> f32 {
    if glyph.is_some() && label_width > 0.0 { 6.0 } else { 0.0 }
}

impl Bar {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        c.clear(rgba(0, 0));
        let mut moving = self.magnet.step(dt, self.look.damping);
        let swollen = self.swell();
        let (tunnel, unseen) = { let hub = self.hub.borrow(); (hub.status.tunnel, hub.status.unseen) };
        for (zone, (icon, text, start)) in self.zones.iter_mut().zip(swollen) {
            moving |= zone.pressed.step(dt, 0.20, 0.7);
            let ink = if zone.dark_ink { rgba(0x1D1D1F, 235) } else { rgba(0xFFFFFF, 242) };
            let ink = match (zone.part, tunnel) {
                (Part::Mullvad, Tunnel::Blocked) => theme::danger(),
                (Part::Mullvad, Tunnel::Off | Tunnel::Moving) => ink.fade(0.5),
                _ => ink,
            };
            // Fully clear pixels let clicks through, so parts keep an invisible trace.
            c.fill(zone.target, 0.0, rgba(0x808080, 1));
            let shrink = 1.0 - 0.14 * zone.pressed.x;
            let y = zone.area.centre().1;
            let mut x = start + self.look.spacing / 2.0;
            if let Some((glyph, style)) = zone.glyph {
                let w = self.look.icon * icon;
                self.text.draw_zoomed(c, glyph, style, (x + w / 2.0, y), icon * shrink, Align::Centre, ink);
                if zone.part == Part::Bell && unseen > 0 {
                    let side = 6.5 * icon * shrink;
                    c.fill(Rect::around(x + w * 0.86, y - w * 0.36, side, side), side / 2.0, theme::accent());
                }
                x += w + gap(&zone.glyph, zone.label_width);
            }
            let w = zone.label_width * text;
            self.text.draw_zoomed(c, &zone.label, self.look.label, (x + w / 2.0, y - 0.5), text * shrink, Align::Centre, ink);
        }
        moving
    }
}

/// A hub with made-up values for the `--shot` modes.
pub fn sample() -> Shared {
    let status = Status {
        cpu: 16,
        memory: 40,
        gpu: 21,
        clock: "02:16".into(),
        browser: Some("(1) That one windows setup - YouTube".into()),
        media: status::Media { title: "Lurk N Twurk".into(), artist: "spytri".into(), playing: true },
        volume: 0.5,
        muted: false,
        tunnel: Tunnel::On,
        unseen: 2,
        quiet: false,
        programs: 3,
    };
    let nowhere = Win { hwnd: HWND::default() };
    let hub = Hub { settings: Settings::default(), reader: Reader::default(), status, long_clock: false, bars: Vec::new(), flyout: nowhere, menu: nowhere };
    Rc::new(RefCell::new(hub))
}

/// `--shot-bar CURSOR`: draws the bar with sample values and the cursor at that x.
pub fn shot(cursor: &str, path: &str) -> Result<()> {
    let mut bar = Bar::new(sample(), Look::new(&Settings::load()), true);
    let mut canvas = Canvas::new(2560, bar.look.height);
    bar.layout(2560.0);
    if let Ok(x) = cursor.parse() {
        bar.magnet.follow(x, 18.0, true);
        while bar.magnet.step(1.0 / 180.0, bar.look.damping) {}
    }
    bar.draw(&mut canvas, 0.0);
    canvas.save(path).map_err(|e| Error::new(E_FAIL, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wherever the cursor is, parts keep their order and what it points at stays under it.
    #[test]
    fn swelling_never_overlaps_or_escapes_the_cursor() {
        let mut bar = Bar::new(sample(), Look::new(&Settings::load()), true);
        bar.layout(2560.0);
        let rest: Vec<f32> = bar.swell().iter().map(|(.., x)| *x).collect();
        assert!(rest.iter().zip(&bar.zones).all(|(x, zone)| (x - zone.area.x).abs() < 0.01));
        for cursor in (0..2560).step_by(7) {
            let cursor = cursor as f32;
            bar.magnet = Magnet { x: Spring::at(cursor), y: Spring::at(18.0), near: Spring::at(1.0) };
            let swollen = bar.swell();
            let ends: Vec<f32> = bar.zones.iter().zip(&swollen).map(|(zone, (icon, text, x))| {
                let icon = if zone.glyph.is_some() { (icon - 1.0) * bar.look.icon } else { 0.0 };
                x + zone.area.w + icon + (text - 1.0) * zone.label_width
            }).collect();
            for (i, zone) in bar.zones.iter().enumerate() {
                if i > 0 {
                    assert!(swollen[i].2 >= ends[i - 1] - 0.01, "{:?} overlaps at {cursor}", zone.part);
                }
                if zone.area.has(cursor, 18.0) {
                    assert!(swollen[i].2 <= cursor + 0.01 && ends[i] >= cursor - 0.01, "{:?} left {cursor}", zone.part);
                }
            }
        }
    }

    #[test]
    fn ink_follows_the_wallpaper_behind_each_part() {
        let sides = [vec![Part::Home], vec![Part::Clock], vec![Part::Power]];
        let mut bar = Bar::new(sample(), Look { dark_ink: None, sides, ..Look::new(&Settings::load()) }, true);
        let mut inks = |backdrop: Vec<u8>| {
            bar.backdrop = backdrop;
            bar.layout(1920.0);
            bar.zones.iter().map(|zone| zone.dark_ink).collect::<Vec<_>>()
        };
        assert_eq!(inks(Vec::new()), [true; 3], "nothing was seen yet");
        assert_eq!(inks([[240; 640], [20; 640], [130; 640]].concat()), [true, false, true]);
        assert_eq!(inks(vec![130; 1920]), [true, false, true], "in between, ink stays as it is");
        assert_eq!(inks(vec![250; 100]), [true, false, true], "a short look changes nothing beyond it");
    }

    #[test]
    fn corners_of_the_screen_take_clicks() {
        let sides = [vec![Part::Home, Part::Cpu], vec![Part::Clock], vec![Part::Bell, Part::Power]];
        let mut bar = Bar::new(sample(), Look { edge: 16.0, sides, ..Look::new(&Settings::load()) }, true);
        let mut canvas = Canvas::new(1920, bar.look.height);
        bar.layout(1920.0);
        bar.draw(&mut canvas, 0.0);
        for (x, part) in [(0, Part::Home), (1919, Part::Power)] {
            assert_eq!(bar.at(x as f32, 0.0).map(|zone| zone.part), Some(part));
            assert!(canvas.pixels()[x] >> 24 > 0, "clicks at {x} would fall through");
        }
    }

    /// Every cursor position, on both screen widths, with parts held down and let go.
    #[test]
    fn drawing_survives_every_hover() {
        for width in [1920, 2560] {
            let mut bar = Bar::new(sample(), Look::new(&Settings::load()), true);
            let mut canvas = Canvas::new(width, bar.look.height);
            bar.layout(width as f32);
            for x in (-20..width + 20).step_by(3) {
                bar.magnet.follow(x as f32, (x % 40) as f32, x % 200 > 20);
                bar.zones.iter_mut().for_each(|zone| zone.pressed.to = (x % 90 < 30) as u8 as f32);
                bar.draw(&mut canvas, 0.05 * (x % 7) as f32 / 7.0);
            }
        }
    }

    /// `cargo test --release -p kshell cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn bar_cost() {
        kit::window::init();
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let settings = Settings::load();
        let mut bar = Bar::new(sample(), Look::new(&settings), true);
        let mut reader = Reader::new(&settings, true);
        let mut canvas = Canvas::new(2560, bar.look.height);
        bar.layout(2560.0);
        let time = |name: &str, work: &mut dyn FnMut()| {
            work();
            let start = std::time::Instant::now();
            (0..50).for_each(|_| work());
            println!("{name}: {:.1?}", start.elapsed() / 50);
        };
        time("a reading", &mut || _ = reader.read(false));
        time("a look at the wallpaper", &mut || _ = backdrop(POINT::default(), 2560, 36));
        bar.magnet.follow(400.0, 18.0, true);
        time("a frame", &mut || {
            bar.layout(2560.0);
            bar.draw(&mut canvas, 0.005);
        });
    }
}
