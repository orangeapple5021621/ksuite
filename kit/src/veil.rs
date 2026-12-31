//! A see-through sheet inside a window, for what lies on a film that the graphics card draws there itself.

use crate::canvas::Canvas;
use crate::Win;
use std::sync::Once;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("ksuite veil");

/// A window inside another one that lets the mouse through.
pub fn child(parent: Win, extra: WINDOW_EX_STYLE) -> Result<HWND> {
    static KNOWN: Once = Once::new();
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        KNOWN.call_once(|| {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: instance, lpszClassName: CLASS, ..Default::default() });
        });
        CreateWindowExW(extra | WS_EX_NOPARENTNOTIFY, CLASS, w!(""), WS_CHILD | WS_CLIPSIBLINGS, 0, 0, 1, 1, Some(parent.hwnd), None, Some(instance), None)
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => LRESULT(1),
        _ => DefWindowProcW(hwnd, message, w, l),
    }
}

pub struct Veil {
    hwnd: HWND,
}

impl Veil {
    pub fn new(parent: Win) -> Result<Self> {
        Ok(Self { hwnd: child(parent, WS_EX_LAYERED | WS_EX_TRANSPARENT)? })
    }

    /// Shows the picture above everything else in the window, with its corner at a place there in real pixels.
    pub fn show(&self, canvas: &Canvas, (x, y): (i32, i32), opacity: f32) {
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0) as u8;
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        let (w, h) = canvas.real_size();
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let _ = UpdateLayeredWindow(self.hwnd, None, None, Some(&SIZE { cx: w, cy: h }), Some(canvas.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }

    pub fn hide(&self) {
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }
}

impl Drop for Veil {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}
