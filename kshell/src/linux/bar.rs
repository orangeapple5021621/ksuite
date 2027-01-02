//! What the bar has to do with a Linux desktop: the strip that it claims on every screen, and what it sees to every now
//! and then.

use super::*;
use crate::{apps, keys, spaces};
use kit::battery::Battery;
pub use kit::hypr::Space;
use kit::popup::{self, Item, Mark};
use kit::window::{monitor_under, name_of, screens};
use std::path::PathBuf;
use std::time::{Instant, SystemTime};
use windows::core::GUID;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Shell::*;

/// What only matters here.
#[derive(Default)]
pub struct Own {
    /// The picture that was looked at last.
    seen: Option<(PathBuf, Option<SystemTime>)>,
    /// When it was last time to ask for a newer version of the suite.
    asked: Option<Instant>,
    screen: String,
}

impl Own {
    pub fn spaces(&self) -> Vec<Space> {
        spaces::on(&self.screen)
    }
}

pub fn raise(hub: &Shared, look: &Look) -> Result<()> {
    for (i, screen) in screens().into_iter().enumerate() {
        let screen = monitor_under(POINT { x: (screen.left + screen.right) / 2, y: (screen.top + screen.bottom) / 2 });
        let mut view = Bar::new(hub.clone(), look.clone(), i == 0);
        view.own.screen = name_of(screen.area).unwrap_or_default();
        let bar = Win::overlay("kshell bar", WS_EX_NOACTIVATE, Box::new(view))?;
        hub.borrow_mut().bars.push(bar);
        BARS.with_borrow_mut(|bars| bars.push(bar));
        bar.claim_top(screen.area, (look.height as f32 * screen.scale).round() as i32);
        bar.show(SW_SHOWNOACTIVATE);
        bar.timer(TICK, look.refresh, look.refresh / 5);
    }
    if hub.borrow().bars.is_empty() {
        return Err("there is no screen".into());
    }
    kit::tasks::watch(|| ());
    if look.shows(Part::Workspaces) {
        spaces::watch(&hub.borrow().bars);
    }
    hub.borrow_mut().refresh();
    Ok(())
}

thread_local! {
    static BARS: RefCell<Vec<Win>> = const { RefCell::new(Vec::new()) };
}

/// There is another picture behind the bars now.
pub fn look_again() {
    BARS.with_borrow(|bars| bars.iter().for_each(|bar| bar.post(WM_SETTINGCHANGE, 0, 0)));
}

pub fn open_task_manager(win: Win) {
    apps::open_task_manager(win);
}

pub fn open_power_settings(win: Win) {
    apps::open_page(win, "power");
}

pub fn open_their_notices() {}

/// Every large desktop sees to this itself.
pub fn warn_of_battery(battery: Battery) {
    if !kit::looks::has_own_menu() {
        let (title, words) = crate::battery::words(battery);
        let _ = crate::news::warn(&title, words);
    }
}

/// The bell of another desktop leads nowhere.
pub fn has_bell() -> bool {
    notices::are_ours()
}

/// The brightness of the wallpaper behind a bar, for every column of pixels. Nobody may look at the screen itself.
pub fn backdrop(bar: Win) -> impl FnOnce() -> Vec<u8> + Send {
    let (place, (width, height)) = (bar.screen(1.0, 1.0), bar.real_size());
    let screen = monitor_under(place).area;
    // Most pictures are not as bright as that. Light letters can be read on more of them than dark ones.
    move || kit::looks::wallpaper().and_then(|path| seen(&path, (width, height), (screen.w, screen.h))).unwrap_or_else(|| vec![0; width.max(1) as usize])
}

/// A picture covers the whole screen, and its middle stays in the middle.
fn seen(path: &std::path::Path, (width, height): (i32, i32), screen: (f32, f32)) -> Option<Vec<u8>> {
    let picture = kit::pictures::small(&std::fs::read(path).ok()?, screen.0.max(screen.1) as u32)?;
    let (w, h) = (picture.w as f32, picture.h as f32);
    let grow = (screen.0 / w).max(screen.1 / h);
    let corner = ((w - screen.0 / grow) / 2.0, (h - screen.1 / grow) / 2.0);
    let light = |x: f32, y: f32| {
        let at = (corner.1 + y / grow).clamp(0.0, h - 1.0) as usize * picture.w + (corner.0 + x / grow).clamp(0.0, w - 1.0) as usize;
        let p = picture.px[at];
        ((p >> 16 & 255) * 3 + (p >> 8 & 255) * 6 + (p & 255)) / 10
    };
    let rows = [0.1, 0.4, 0.6, 0.9].map(|part| height as f32 * part);
    Some((0..width).map(|x| (rows.iter().map(|y| light(x as f32, *y)).sum::<u32>() / 4) as u8).collect())
}

impl Bar {
    pub fn tick(&mut self) {
        let Ok(mut hub) = self.hub.try_borrow_mut() else { return };
        if hub.settings.is_stale() || self.ticks % 15 == 1 && crate::entry::is_replaced() {
            drop(hub);
            return crate::restart();
        }
        hub.refresh();
        // About every half minute.
        if self.ticks % 15 == 1 {
            let now = kit::looks::wallpaper().map(|path| (path.clone(), path.metadata().and_then(|about| about.modified()).ok()));
            if now != self.own.seen {
                self.own.seen = now;
                look_again();
            }
            crate::wallpaper::see_to_slides();
            if self.leads && self.own.asked.is_none_or(|at| at.elapsed() > crate::news::AGAIN) {
                self.own.asked = Some(Instant::now());
                crate::spawn(&["--newer"]);
            }
        }
    }

    pub fn system(&mut self, win: Win, event: Event) {
        match event {
            Event::User(WM_SETTINGCHANGE, ..) => self.look_behind(win),
            Event::User(spaces::CHANGED, ..) => win.redraw(),
            _ => {}
        }
    }

    pub fn places(&self, win: Win, area: Rect) {
        let entry = |id, name: &str, glyph| Item::new(id, name).glyph(glyph);
        let menu = self.hub.borrow().menu;
        let own = crate::entry::own().display().to_string();
        let (starts, listens) = (kit::startup::has_bar(&own), keys::ALL.map(keys::is_on));
        let bar = vec![
            Item::new(8, "Start it with the desktop").mark(Mark::Tick, starts),
            Item::new(9, "Super key opens Start").mark(Mark::Tick, listens[0]).off(!keys::can_take(keys::Key::Super)),
            Item::new(11, "Print key takes a picture").mark(Mark::Tick, listens[1]).off(!keys::can_take(keys::Key::Print)),
            Item::line(),
            entry(7, "Customise", "\u{E70F}"),
            entry(10, "Close the bar", "\u{E711}"),
        ];
        let items = vec![
            entry(1, "Home", "\u{E80F}"),
            entry(2, "Downloads", "\u{E896}"),
            entry(3, "Documents", "\u{E8A5}"),
            entry(4, "Pictures", "\u{E91B}"),
            Item::line(),
            entry(5, "Task Manager", "\u{E9D9}"),
            entry(6, "Settings", "\u{E713}"),
            entry(0, "This bar", "\u{E90E}").with(bar),
        ];
        const FOLDERS: [&GUID; 4] = [&FOLDERID_Profile, &FOLDERID_Downloads, &FOLDERID_Documents, &FOLDERID_Pictures];
        match popup::show(win, win.screen(area.x, self.look.height as f32), items) {
            Some(5) => apps::open_task_manager(win),
            Some(6) => apps::open_settings(win),
            Some(7) => kit::open(&kit::settings::path().to_string_lossy()),
            Some(8) => {
                if let Err(why) = kit::startup::set_bar(&own, !starts) {
                    kit::Dialog::new("The bar cannot change that", why).ask(Some(win));
                }
            }
            Some(9) => keys::switch(menu, keys::Key::Super, !listens[0]),
            Some(11) => keys::switch(menu, keys::Key::Print, !listens[1]),
            Some(10) => menu.post(crate::QUIT, 0, 0),
            Some(folder) => _ = FOLDERS.get(folder as usize - 1).and_then(|folder| kit::folder::known(folder)).map(|folder| kit::open(&folder.to_string_lossy())),
            None => {}
        }
    }

    pub fn browser(&mut self, win: Win, button: Button) {
        use kit::tasks::{ask, Deed};
        let hub = self.hub.borrow();
        let Some(browser) = &hub.reader.browser else { return };
        if let (Button::Left, Some(window)) = (button, hub.reader.window()) {
            return ask(window.id, if window.is_front { Deed::Hide } else { Deed::Raise });
        }
        let pass = kit::window::pass(win, &browser.id);
        let private = |name: &str| name.contains("rivate") || name.contains("ncognito");
        let other = browser.more.iter().find(|(name, _)| if button == Button::Right { private(name) } else { name.contains("indow") && !private(name) });
        let _ = match other {
            Some((_, command)) => browser.start_for(command, pass.as_deref()),
            None => browser.start(&[], pass.as_deref()),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_of_a_picture_behind_the_bar_is_read() {
        // Twice as high as the screen: its upper quarter cannot be seen.
        let (w, h) = (40, 40);
        let px: Vec<u32> = (0..w * h).map(|i| if i / w < 10 { 0xFFFF_FFFF } else if i % w < 20 { 0xFF00_0000 } else { 0xFF80_8080 }).collect();
        let file = std::env::temp_dir().join(format!("kshell backdrop {}.png", std::process::id()));
        std::fs::write(&file, kit::pictures::write(kit::pictures::Kind::Png, (w, h), &px, false, 96.0).unwrap()).unwrap();
        let light = seen(&file, (400, 20), (400.0, 200.0)).unwrap();
        assert_eq!((light.len(), light[10], light[390]), (400, 0, 128));
        std::fs::remove_file(file).unwrap();
    }
}
