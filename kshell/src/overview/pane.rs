//! Shows where a window would go: a pane of light glass behind the one that is dragged.

use super::stage::{Plate, Pose, Stage};
use super::swing::Feel;
use super::{counted, make, rect};
use kit::{rgb, rgba, scale, Canvas, Rect};
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::*;

const GROW: Feel = Feel(0.26, 0.90);
const FADE: Feel = Feel(0.16, 0.98);
const SEEN: f32 = 0.34;
const ROUND: f32 = 10.0;
/// Room between the pane and the edges of its place.
const ROOM: f32 = 6.0;

pub struct Pane {
    host: HWND,
    area: RECT,
    scale: f32,
    stage: Stage,
    plate: Plate,
}

impl Pane {
    /// For the free part of a screen, right behind a window.
    pub fn new(area: RECT, behind: HWND) -> Option<Self> {
        if !super::is_possible() {
            return None;
        }
        let (whole, scale) = (rect(area), scale::of_monitor(unsafe { MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST) }));
        let host = make(w!("ksuite pane"), Some(on_message), WS_EX_LAYERED | WS_EX_TRANSPARENT, whole).ok()?;
        let fill = || -> Result<(Stage, Plate)> {
            let mut stage = Stage::new(host, scale)?;
            let mut paint = Canvas::new(16, 16);
            paint.clear(rgba(0, 0));
            paint.fill(Rect::new(0.0, 0.0, 16.0, 16.0), 0.0, rgb(0x8E8E93));
            let paint = stage.drawing(&paint)?;
            let plate = stage.plate(&paint, Rect::new(4.0, 4.0, 8.0, 8.0), Pose { at: Rect::new(0.0, 0.0, 8.0, 8.0), seen: 0.0, round: ROUND })?;
            stage.settle();
            Ok((stage, plate))
        };
        let made = unsafe { SetLayeredWindowAttributes(host, COLORREF(0), 255, LWA_ALPHA) }.and_then(|()| scale::at(scale, fill));
        let Ok((stage, plate)) = made else {
            let _ = unsafe { DestroyWindow(host) };
            return None;
        };
        unsafe {
            let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = SetWindowPos(host, Some(HWND_NOTOPMOST), 0, 0, 0, 0, still);
            let _ = SetWindowPos(host, Some(behind), 0, 0, 0, 0, still | SWP_SHOWWINDOW);
        }
        Some(Self { host, area, scale, stage, plate })
    }

    pub fn is_on(&self, area: RECT) -> bool {
        self.area == area
    }

    /// Grows out of the window to where that would go.
    pub fn show(&mut self, from: RECT, to: RECT) {
        let here = |area: RECT| counted(rect(area), rect(self.area), self.scale);
        let (from, to, now) = (here(from), here(to).inset(ROOM), Instant::now());
        if self.plate.goal().seen == 0.0 {
            let _ = self.plate.jump(Pose { at: from.inset(from.w.min(from.h) * 0.1), seen: 0.0, round: ROUND });
        }
        let _ = self.stage.send(&mut self.plate, Pose { at: to, seen: SEEN, round: ROUND }, GROW, now);
        self.stage.commit();
    }

    pub fn hide(&mut self) {
        let pose = Pose { seen: 0.0, ..self.plate.goal() };
        let _ = self.stage.send(&mut self.plate, pose, FADE, Instant::now());
        self.stage.commit();
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.stage.empty();
        let _ = unsafe { DestroyWindow(self.host) };
    }
}

unsafe extern "system" fn on_message(host: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(host, message, w, l)
}
