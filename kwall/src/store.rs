//! The wallpapers that are kept in the suite's own folder, and which one is on.

use crate::package::Result;
use crate::{desktop, draw::Painter, ready, ready::Ready};
use std::path::{Path, PathBuf};
use windows::core::HSTRING;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A kept wallpaper: a folder with its package and what was made from it.
pub struct Kept(PathBuf);

fn folder() -> PathBuf {
    kit::settings::folder().join("wallpapers")
}

fn failed(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

impl Kept {
    /// The wallpaper that is on, if one is.
    pub fn chosen() -> Option<Self> {
        let name = std::fs::read_to_string(folder().join("now.txt")).ok()?;
        let path = folder().join(name.trim());
        path.join("scene.pkg").is_file().then_some(Self(path))
    }

    /// Copies a wallpaper from Wallpaper Engine's folder and turns it on.
    pub fn choose(from: &Path) -> Result<Self> {
        let name = from.file_name().ok_or("that is not a wallpaper's folder")?;
        let kept = Self(folder().join(name));
        std::fs::create_dir_all(&kept.0).map_err(failed(&kept.0))?;
        for file in ["scene.pkg", "preview.jpg"] {
            let (source, target) = (from.join(file), kept.0.join(file));
            if source != target && (file == "scene.pkg" || source.exists()) {
                std::fs::copy(&source, &target).map_err(failed(&source))?;
            }
        }
        kept.prepare()?;
        kept.leave_still()?;
        let now = folder().join("now.txt");
        std::fs::write(&now, name.to_string_lossy().as_bytes()).map_err(failed(&now))?;
        Ok(kept)
    }

    pub fn prepare(&self) -> Result<()> {
        let (width, height) = largest(&desktop::screens());
        ready::prepare(&self.0.join("scene.pkg"), &self.0.join("ready.bin"), width, height)
    }

    /// Opens it, if it was made for screens of this size.
    pub fn ready(&self) -> Option<Ready> {
        Ready::open(&self.0.join("ready.bin")).filter(|ready| ready.screen() == largest(&desktop::screens()))
    }

    /// Gives Windows the first moment as its own wallpaper, so nothing else shows before the program has started.
    fn leave_still(&self) -> Result<()> {
        let ready = self.ready().ok_or("the prepared wallpaper cannot be read")?;
        let path = self.0.join("still.bmp");
        picture(&ready, 0.0, largest(&desktop::screens()), &path)?;
        let before = folder().join("before.txt");
        let current = desktop_picture();
        if !is_ours(&current) {
            std::fs::write(&before, current).map_err(failed(&before))?;
        }
        set_desktop_picture(&path.to_string_lossy());
        Ok(())
    }
}

fn is_ours(picture: &str) -> bool {
    Path::new(picture).starts_with(folder())
}

/// True once the user has chosen another picture somewhere else.
pub fn is_replaced() -> bool {
    !is_ours(&desktop_picture())
}

/// Turns the moving wallpaper off and gives Windows back the picture from before.
pub fn turn_off() {
    let _ = std::fs::remove_file(folder().join("now.txt"));
    if let Ok(before) = std::fs::read_to_string(folder().join("before.txt")) {
        if !is_replaced() {
            set_desktop_picture(&before);
        }
    }
}

/// Saves what the wallpaper looks like after `seconds`.
pub fn picture(ready: &Ready, seconds: f64, size: (u32, u32), path: &Path) -> Result<()> {
    let draw = || {
        let painter = Painter::new(ready)?;
        let mut surface = painter.hidden(ready, size)?;
        painter.set_time(ready, seconds);
        painter.draw(&mut surface)?;
        painter.read(&surface)
    };
    let pixels = draw().map_err(|e: windows::core::Error| format!("the graphics card: {}", e.message()))?;
    let mut canvas = kit::Canvas::exact(size.0 as i32, size.1 as i32);
    canvas.pixels_mut().copy_from_slice(&pixels);
    canvas.save(&path.to_string_lossy()).map_err(failed(path))
}

pub fn largest(screens: &[desktop::Screen]) -> (u32, u32) {
    let sizes = screens.iter().map(desktop::Screen::size);
    sizes.fold((1, 1), |most, size| (most.0.max(size.0), most.1.max(size.1)))
}

fn desktop_picture() -> String {
    let mut path = [0u16; 1024];
    let _ = unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr().cast()), Default::default()) };
    String::from_utf16_lossy(&path[..path.iter().position(|c| *c == 0).unwrap_or(0)])
}

fn set_desktop_picture(path: &str) {
    let path = HSTRING::from(path);
    let _ = unsafe { SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(path.as_ptr() as *mut _), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
}
