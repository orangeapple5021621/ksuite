//! The beat of the screen a window is on.
//!
//! `DwmFlush` wakes for every screen. Next to a second one with another refresh rate that makes
//! uneven steps and draws frames nobody gets to see.

use std::time::{Duration, Instant};
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;

#[derive(Default)]
pub struct Pace {
    monitor: HMONITOR,
    adapter: u32,
    source: u32,
    /// Seconds between two pictures.
    period: f32,
}

impl Pace {
    /// Waits until the screen of `window` starts its next picture. False if that is not possible.
    pub fn wait(&mut self, window: HWND) -> bool {
        self.follow(window);
        let start = Instant::now();
        let event = D3DKMT_WAITFORVERTICALBLANKEVENT { hAdapter: self.adapter, VidPnSourceId: self.source, ..Default::default() };
        let waited = self.adapter != 0 && unsafe { D3DKMTWaitForVerticalBlankEvent(&event) }.is_ok();
        // A screen that sleeps answers straight away, which would turn the wait into a busy loop.
        if waited && start.elapsed() > Duration::from_micros(50) {
            return true;
        }
        self.close();
        unsafe { DwmFlush() }.is_ok()
    }

    /// The time to move by: whole pictures of the screen, so a late frame does not make an uneven step.
    pub fn steady(&self, seconds: f32) -> f32 {
        let whole = if self.period > 0.0 { (seconds / self.period).round() * self.period } else { 0.0 };
        // Anything else takes the time it took: a frame in between while a window is resized,
        // or a screen that follows the rate of a game.
        if whole > 0.0 && (seconds - whole).abs() < self.period * 0.3 { whole } else { seconds }
    }

    fn follow(&mut self, window: HWND) {
        let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
        if monitor == self.monitor && self.adapter != 0 {
            return;
        }
        self.close();
        self.monitor = monitor;
        let mut about = MONITORINFOEXW::default();
        about.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut open = D3DKMT_OPENADAPTERFROMGDIDISPLAYNAME::default();
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        unsafe {
            if !GetMonitorInfoW(monitor, &mut about.monitorInfo).as_bool() {
                return;
            }
            open.DeviceName = about.szDevice;
            let name = windows::core::PCWSTR(about.szDevice.as_ptr());
            if EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode).as_bool() && mode.dmDisplayFrequency > 1 {
                self.period = 1.0 / mode.dmDisplayFrequency as f32;
            }
            if D3DKMTOpenAdapterFromGdiDisplayName(&mut open).is_ok() {
                (self.adapter, self.source) = (open.hAdapter, open.VidPnSourceId);
            }
        }
    }

    fn close(&mut self) {
        if self.adapter != 0 {
            let _ = unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.adapter }) };
        }
        (self.adapter, self.period) = (0, 0.0);
    }
}

impl Drop for Pace {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_whole_pictures() {
        let pace = Pace { period: 1.0 / 180.0, ..Default::default() };
        let pictures = |ms: f32| (pace.steady(ms / 1000.0) * 180.0 * 100.0).round() / 100.0;
        assert_eq!([5.5, 4.2, 7.0, 10.9, 17.0].map(pictures), [1.0, 1.0, 1.0, 2.0, 3.0]);
        assert_eq!([0.001, 0.0083].map(|seconds| pace.steady(seconds)), [0.001, 0.0083]);
        assert_eq!(Pace::default().steady(0.0123), 0.0123);
    }
}
