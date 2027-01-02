//! What the tool does with Windows: everything around films, and the clipboard, files and windows there.

mod clip;
mod eye;
mod few;
mod film;
pub mod grab;
mod player;
mod press;
pub mod save;
mod shorten;
pub mod text;

use crate::choose::Taken;
use crate::grab::Shot;
use crate::wishes::Wishes;
use kit::{Canvas, Win};
use std::path::{Path, PathBuf};
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, IDataObject, COINIT_MULTITHREADED};
use windows::Win32::System::Ole::*;
use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const FILMS: bool = true;

/// Runs `job` on a thread that may use what Windows offers as objects.
pub fn with_com<T>(job: impl FnOnce() -> T) -> T {
    let is_ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = job();
    if is_ready {
        unsafe { CoUninitialize() };
    }
    result
}

pub fn prepare() {
    let _ = unsafe { OleInitialize(None) };
}

fn window(title: PCWSTR) -> Option<HWND> {
    unsafe { FindWindowW(w!("ksuite"), title).ok() }
}

/// Ends the film that is being made. False if there is none.
pub fn stop_film() -> bool {
    window(w!("ksnip film")).is_some_and(|film| unsafe { PostMessageW(Some(film), film::STOP, WPARAM(0), LPARAM(0)) }.is_ok())
}

/// Takes away what another start of this tool has over the screens. False if there is nothing.
pub fn stop_choosing() -> bool {
    window(w!("ksnip choose")).is_some_and(|open| unsafe { PostMessageW(Some(open), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok())
}

/// Takes what is still shown of the last picture off the screen, so that it is not on the next one.
pub fn clear_screen() {
    const PATIENCE: u32 = 300;
    let mut was_there = false;
    while let Some(card) = window(w!("ksnip card")).filter(|_| !was_there) {
        was_there = true;
        unsafe { SendMessageTimeoutW(card, WM_CLOSE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, PATIENCE, None) };
    }
    if was_there {
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

/// Waits until what was hidden is gone from the screen.
pub fn settle() {
    let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
}

pub fn front() -> HWND {
    unsafe { GetForegroundWindow() }
}

pub fn pointer() -> Option<POINT> {
    Some(kit::window::pointer())
}

pub fn move_pointer(to: POINT) -> bool {
    unsafe { SetCursorPos(to.x, to.y) }.is_ok()
}

/// Lets the user drag the file into another program. True once it was dropped somewhere.
pub fn drag(win: Win, file: &Path, _: &Shot) -> bool {
    let carried = || -> Result<IDataObject> {
        unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(file), None)?.BindToHandler(None, &BHID_DataObject) }
    };
    let Ok(carried) = carried() else { return false };
    let dropped = kit::window::modal(|| unsafe { SHDoDragDrop(Some(win.hwnd), &carried, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) });
    dropped.is_ok_and(|effect| effect != DROPEFFECT_NONE)
}

/// The tool of the desktop itself is not needed here.
pub fn asked(_: bool) -> Result<Taken> {
    Ok(Taken::Nothing)
}

pub fn is_film(file: &Path) -> bool {
    file.extension().is_some_and(|kind| ["mp4", "m4v", "mov", "mkv", "wmv", "avi"].iter().any(|film| kind.eq_ignore_ascii_case(film)))
}

pub fn shorten(film: PathBuf, copies: bool) -> bool {
    shorten::Shorten::open(film, copies).is_ok()
}

/// Films this part of the screen, and ends with the file and its first picture.
pub fn film(area: RECT, wishes: Wishes, after: impl FnOnce(Option<(PathBuf, Shot)>) + 'static) -> Result<()> {
    film::Film::start(area, wishes, after)
}

/// `--film-for SECONDS X Y W H OUT`. False if it is something else.
pub fn try_film(words: &[&str]) -> bool {
    let ["--film-for", seconds, x, y, w, h, out] = *words else { return false };
    let [x, y, w, h] = [x, y, w, h].map(|n| n.parse::<i32>().unwrap_or(0));
    let area = RECT { left: x, top: y, right: x + w, bottom: y + h };
    let filmed = with_com(|| film::film_for(seconds.parse().unwrap_or(3.0), area, Path::new(out), &Wishes { microphone: false, ..Default::default() }));
    std::process::exit(filmed.map_or_else(|problem| problem.code().0, |_| 0))
}

pub fn film_picture(what: &str, w: i32, h: i32) -> Option<Canvas> {
    match what {
        "shorten" => Some(shorten::picture(w, h)),
        "film-sign" => Some(film::picture()),
        _ => None,
    }
}
