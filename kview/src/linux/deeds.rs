//! What the desktop does with a picture.

use crate::deeds::{hand_to, QUARTER};
use crate::load::Picture;
use kit::{bus, looks, pictures, uri};
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use windows::Win32::Foundation::HWND;

/// Writes into the file that it is to be seen turned. Nothing of the picture itself is touched, so nothing is lost.
/// Of the kinds that have a place for that, only these are read right by other programs.
pub fn turn_file(path: &Path, quarters: u32) -> Result<()> {
    if !["jpg", "jpeg", "jfif", "tif", "tiff"].contains(&kpaint::files::kind(path).as_str()) {
        return Err(ErrorKind::Unsupported.into());
    }
    let mut bytes = std::fs::read(path)?;
    let held = (0..quarters).fold(pictures::held(&bytes).unwrap_or(1) as u32, |held, _| QUARTER[held as usize]);
    if !pictures::hold(&mut bytes, held as u16) {
        return Err(Error::from(ErrorKind::Unsupported));
    }
    kpaint::files::write_over(path, &bytes)
}

/// Copies the file, for folders and chats, and what is seen of it, for programs that draw.
pub fn copy(_: HWND, picture: &Picture) -> bool {
    let whole = &picture.levels[0];
    let straight: Vec<u32> = whole.px.iter().map(|p| match p >> 24 {
        0 => 0,
        a => [16, 8, 0].iter().fold(a, |all, shift| all << 8 | ((p >> shift & 255) * 255 / a).min(255)),
    }).collect();
    let Ok(png) = kpaint::files::png(whole.w, whole.h, &straight, 96.0) else { return false };
    let link = uri::of_path(&picture.path);
    kit::window::copy_as(vec![("text/uri-list", format!("{link}\r\n").into()), ("x-special/gnome-copied-files", format!("copy\n{link}").into()), ("image/png", png)]);
    true
}

pub fn put_on_desktop(path: &Path) -> bool {
    if hand_to("kshell.exe", &["--wallpaper"], path) {
        return true;
    }
    if looks::set_wallpaper(path) {
        return true;
    }
    let ask = || -> windows::core::Result<()> {
        let options = bus::Value::options([("show-preview", false.into()), ("set-on", "background".into())]);
        bus::Bus::session()?.ask("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Wallpaper", "SetWallpaperURI", &["".into(), (&*uri::of_path(path)).into(), options]).map(drop)
    };
    ask().is_ok()
}

/// Shows what the desktop knows about it.
pub fn properties(_: HWND, path: &Path) {
    if !hand_to("ksettings.exe", &["--file"], path) {
        kit::ask_files("ShowItemProperties", path);
    }
}
