//! The picture behind everything, on desktops where no other program draws one.

use kit::window::{monitor_under, screens};
use kit::{looks, small, Canvas, Event, Rect, View, Win};
use std::cell::RefCell;
use std::path::PathBuf;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, WS_EX_NOACTIVATE};

struct Ground(PathBuf);

thread_local! {
    static SHOWN: RefCell<Vec<Win>> = const { RefCell::new(Vec::new()) };
}

/// Shows the picture that was chosen last, or takes it away if somebody else draws one now.
pub fn follow() {
    SHOWN.take().into_iter().for_each(Win::close);
    let Some(path) = std::fs::read_to_string(looks::own_wallpaper()).ok().map(|path| PathBuf::from(path.trim())).filter(|path| path.is_file()) else { return };
    for screen in screens() {
        let area = monitor_under(POINT { x: (screen.left + screen.right) / 2, y: (screen.top + screen.bottom) / 2 }).area;
        let Ok(win) = Win::overlay("kshell background", WS_EX_NOACTIVATE, Box::new(Ground(path.clone()))) else { continue };
        win.claim_ground(area);
        win.show(SW_SHOWNOACTIVATE);
        SHOWN.with_borrow_mut(|shown| shown.push(win));
    }
}

impl View for Ground {
    fn event(&mut self, _: Win, _: Event) {}

    /// The picture is only kept by the display, as it is drawn again about never.
    fn frame(&mut self, _: Win, canvas: &mut Canvas, _: f32) -> bool {
        canvas.clear(kit::rgb(0x000000));
        // A picture of another shape than the screen has to be larger than it.
        let side = canvas.w.max(canvas.h) as u32 * 2;
        let picture = std::fs::read(&self.0).ok().and_then(|bytes| kit::pictures::small(&bytes, side)).map(small::squared);
        if let Some(picture) = picture {
            let all = Rect::new(0.0, 0.0, canvas.w as f32, canvas.h as f32);
            canvas.cover(&picture, all, 0.0, 1.0);
        }
        false
    }
}
