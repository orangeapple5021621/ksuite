//! What the tool does on Linux. There are no films here, and the desktop has to be asked for what is on its screens.

pub mod grab;
pub mod save;
pub mod text;

use crate::choose::Taken;
use crate::grab::Shot;
use crate::wishes::Wishes;
use kit::window::give;
use kit::{Canvas, Win};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, POINT, RECT};

pub const FILMS: bool = false;

pub fn with_com<T>(job: impl FnOnce() -> T) -> T {
    job()
}

pub fn prepare() {}

pub fn stop_film() -> bool {
    false
}

/// Takes away what another start of this tool has over the screens. False if there is nothing.
pub fn stop_choosing() -> bool {
    give(w!("ksnip choose"), "close")
}

/// Takes what is still shown of the last picture off the screen, so that it is not on the next one.
pub fn clear_screen() {
    const PAUSE: Duration = Duration::from_millis(20);
    if give(w!("ksnip card"), "close") {
        let _ = (0..15).any(|_| {
            std::thread::sleep(PAUSE);
            !give(w!("ksnip card"), "close")
        });
        settle();
    }
}

/// Waits until what was hidden is gone from the screen. Most desktops let it fade.
pub fn settle() {
    std::thread::sleep(Duration::from_millis(250));
}

/// Nobody but the desktop knows windows by a number.
pub fn front() -> HWND {
    HWND::default()
}

/// Newer desktops only say where the pointer is once it is over a window of this program.
pub fn pointer() -> Option<POINT> {
    std::env::var_os("WAYLAND_DISPLAY").is_none().then(kit::window::pointer)
}

/// Programs cannot move it here.
pub fn move_pointer(_: POINT) -> bool {
    false
}

/// Lets the user drag the file into another program. Whether it was dropped there only that program knows.
pub fn drag(win: Win, file: &Path, shot: &Shot) -> bool {
    let (w, h) = ((120.0 * win.scale()) as i32, (80.0 * win.scale()) as i32);
    let place = crate::shape::fitted(shot.w, shot.h, kit::Rect::new(0.0, 0.0, w as f32, h as f32));
    let (w, h) = ((place.w as i32).max(1), (place.h as i32).max(1));
    let mut picture = Canvas::exact(w, h);
    picture.pixels_over(&crate::card::smaller(shot, w, h, 6.0), w, 0, 0, 0.85);
    kit::window::drag(win, &[file.into()], Some(&picture));
    false
}

/// What the desktop lets the user choose with its own tool: a colour or a picture.
pub fn asked(colour: bool) -> Result<Taken> {
    Ok(if colour {
        kit::grab::asked_colour()?.map_or(Taken::Nothing, Taken::Colour)
    } else {
        kit::grab::asked()?.map_or(Taken::Nothing, |picture| Taken::Picture(Shot { w: picture.w as i32, h: picture.h as i32, px: picture.px }))
    })
}

pub fn is_film(_: &Path) -> bool {
    false
}

pub fn shorten(_: PathBuf, _: bool) -> bool {
    false
}

pub fn film(_: RECT, _: Wishes, _: impl FnOnce(Option<(PathBuf, Shot)>) + 'static) -> Result<()> {
    Err("there are no films here".into())
}

pub fn try_film(_: &[&str]) -> bool {
    false
}

pub fn film_picture(_: &str, _: i32, _: i32) -> Option<Canvas> {
    None
}
