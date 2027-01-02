//! What the bar has to do with Windows: the strip it claims, games it gets out of the way of, and what it sees to
//! every now and then.

use super::*;
use crate::{apps, notices, spawn};
use kit::popup::{self, Item};
use kit::scale;
use kit::window::monitor_area;
use std::time::{Duration, Instant};
use windows::core::BOOL;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;

/// How often the installer looks whether there is something for it to do.
const RENEWAL: Duration = Duration::from_secs(30 * 60);
/// Sent by Windows when a full-screen game starts or ends, among other things.
const APPBAR: u32 = WM_APP + 6;

/// What only matters here.
pub struct Own {
    in_game: bool,
    /// When somebody last saw to a new version of the suite.
    renewed: Instant,
    /// Where windows find the buttons they are minimised into.
    docks: [i32; 3],
}

/// Windows' desktops have places of their own, and nobody makes one of these.
pub enum Space {}

impl Space {
    pub fn name(&self) -> &str {
        match *self {}
    }

    pub fn is_shown(&self) -> bool {
        match *self {}
    }

    pub fn show(&self) {
        match *self {}
    }
}

impl Own {
    pub fn spaces(&self) -> Vec<Space> {
        Vec::new()
    }
}

impl Default for Own {
    fn default() -> Self {
        Self { in_game: false, renewed: Instant::now(), docks: [0; 3] }
    }
}

pub fn raise(hub: &Shared, look: &Look) -> Result<()> {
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

pub fn open_task_manager(_: Win) {
    spawn(&["--open", apps::TASK_MANAGER, "open"]);
}

pub fn has_bell() -> bool {
    true
}

pub fn open_power_settings(_: Win) {
    spawn(&["--open", "ms-settings:powersleep", "open"]);
}

/// Explorer sees to this itself, as long as it is there.
pub fn warn_of_battery(battery: Battery) {
    if crate::keys::is_alone() {
        let (title, words) = crate::battery::words(battery);
        let _ = crate::arrivals::tell("battery", &title, words, "ksuite:power", "Power");
    }
}

pub fn open_their_notices() {
    spawn(&["--run", "ms-actioncenter:"]);
}

/// The brightness of the screen along the outermost rows of a bar, where nothing is ever drawn.
pub fn backdrop(bar: Win) -> impl FnOnce() -> Vec<u8> + Send {
    let (origin, (width, height)) = (bar.screen(0.0, 0.0), bar.real_size());
    move || seen(origin, width, height)
}

fn seen(origin: POINT, width: i32, height: i32) -> Vec<u8> {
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

impl Bar {
    pub fn tick(&mut self) {
        // Windows may hand out a tick in the middle of another reading; the next one will do.
        let Ok(mut hub) = self.hub.try_borrow_mut() else { return };
        if hub.settings.is_stale() {
            drop(hub);
            return crate::restart();
        }
        if crate::keys::is_alone() {
            crate::host::revive();
        } else if self.look.hides_taskbar {
            crate::taskbar::hide();
            crate::taskbar::keep_its_space_free();
        }
        hub.refresh();
        crate::talk::keep_awake();
        // About every half minute; ticks are further apart during a game.
        if self.ticks % if self.own.in_game { 2 } else { 15 } == 1 {
            // Windows was told to leave notifications to us, or got them back.
            if hub.shows_notices() != notices::are_ours() {
                drop(hub);
                return crate::restart();
            }
            hub.bars.iter().filter(|bar| !is_behind_a_game(**bar)).for_each(|bar| bar.post(WM_SETTINGCHANGE, 0, 0));
            crate::thrift::see_to_spotify();
            crate::brush::see_to_it();
            if !self.own.in_game {
                crate::wallpaper::see_to_slides();
            }
            crate::guarded::play(self.own.in_game);
            crate::hush::keep(hub.settings.text("quiet wifi") == "yes" && hub.bars.iter().any(|bar| is_behind_a_game(*bar)));
            if !self.own.in_game && self.own.renewed.elapsed() > RENEWAL {
                self.own.renewed = Instant::now();
                crate::renew(&hub.settings, "later");
            }
        }
    }

    pub fn system(&mut self, win: Win, event: Event) {
        match event {
            Event::User(message, ..) if message == crate::host::news() => {
                crate::tray::catch_up();
                catch_up(&self.hub);
            }
            Event::User(APPBAR, what, on) if what == ABN_FULLSCREENAPP as usize => {
                self.own.in_game = on != 0;
                // During a game the bar only wakes to keep the other screen's clock right.
                let every = if self.own.in_game { self.look.refresh.max(15_000) } else { self.look.refresh };
                win.timer(TICK, every, every / 5);
                restack(win, if self.own.in_game { HWND_BOTTOM } else { HWND_TOP });
            }
            Event::User(APPBAR, what, _) if what == ABN_POSCHANGED as usize => {}
            Event::User(WM_SETTINGCHANGE, what, _) => {
                if self.leads && what == SPI_SETDESKWALLPAPER.0 as usize {
                    crate::dress_lock_screen();
                }
                self.look_behind(win);
            }
            Event::User(message, ..) if self.leads && message == crate::desktop_is_back() => crate::restart(),
            _ => {}
        }
    }

    /// Writes the middle of the buttons that windows are minimised into on the bar's own window.
    pub fn mark_docks(&mut self, win: Win) {
        let buttons = [(Part::Home, kit::act::HOME), (Part::Cpu, kit::act::CPU), (Part::Browser, kit::act::BROWSER)];
        for (i, (part, name)) in buttons.into_iter().enumerate() {
            let x = self.zones.iter().find(|zone| zone.part == part).map_or(0, |zone| (zone.area.centre().0 * win.scale()) as i32);
            if x != self.own.docks[i] {
                self.own.docks[i] = x;
                let _ = unsafe { SetPropW(win.hwnd, name, Some(HANDLE(x as usize as *mut _))) };
            }
        }
    }

    pub fn places(&self, win: Win, area: Rect) {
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
            return self.hub.borrow().menu.post(crate::keys::OVERVIEW, 0, 0);
        }
        match chosen.and_then(|id| targets.get(id as usize - 1)) {
            Some(&"taskmgr.exe") => spawn(&["--open", apps::TASK_MANAGER, "open"]),
            Some(&"ms-settings:") => spawn(&["--open", "ms-settings:", "open"]),
            Some(target) => spawn(&["--run", target]),
            None => {}
        }
    }

    pub fn browser(&mut self, _: Win, button: Button) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
        time("a look at the wallpaper", &mut || _ = seen(POINT::default(), 2560, 36));
        bar.magnet.follow(400.0, 18.0, true);
        time("a frame", &mut || {
            bar.layout(2560.0);
            bar.draw(&mut canvas, 0.005);
        });
    }
}
