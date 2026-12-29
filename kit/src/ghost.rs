//! A picture of a window that Windows' compositor moves, bends and fades.
//!
//! The graphics card does the work, yet no graphics driver is loaded into the program:
//! moving the picture costs a twentieth of a millisecond, whatever its size.

use crate::canvas::{Canvas, Rect};
use std::sync::Once;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Matrix4x4;

const CLASS: PCWSTR = w!("ksuite ghost");

/// Room around a window's picture for its shadow.
pub const MARGIN: i32 = 52;

/// Hides a window from the screen while Windows and other programs still see it as open.
pub fn cloak(window: HWND, on: bool) {
    let on = BOOL(on as i32);
    let _ = unsafe { DwmSetWindowAttribute(window, DWMWA_CLOAK, &on as *const _ as *const _, size_of::<BOOL>() as u32) };
}

/// Waits until what was changed so far is on the screen.
pub fn until_shown() {
    let _ = unsafe { DwmFlush() };
}

/// A window of its own that holds the picture. Clicks on it go to the window it stands for.
pub struct Paper {
    pub hwnd: HWND,
    stands_for: HWND,
}

impl Paper {
    pub fn new(stands_for: HWND) -> Result<Self> {
        let hwnd = create(WS_EX_LAYERED, stands_for, Rect::new(0.0, 0.0, 1.0, 1.0))?;
        cloak(hwnd, true);
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNA) };
        Ok(Self { hwnd, stands_for })
    }

    /// Shows the picture with its corner at `x`, `y`. Place, size and picture change together.
    pub fn print(&self, canvas: &Canvas, x: i32, y: i32) {
        let m = canvas.margin;
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        let (wide, high) = canvas.real_size();
        let (at, size) = (POINT { x: x - m, y: y - m }, SIZE { cx: wide + m * 2, cy: high + m * 2 });
        let from = Some(&POINT { x: 0, y: 0 } as *const _);
        let _ = unsafe { UpdateLayeredWindow(self.hwnd, None, Some(&at), Some(&size), Some(canvas.dc), from, COLORREF(0), Some(&blend), ULW_ALPHA) };
    }
}

impl Drop for Paper {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// Where one line across the picture lies on the screen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Line {
    pub y: f32,
    pub left: f32,
    pub right: f32,
}

/// Shows a paper in any shape made of lines, such as the genie's.
pub struct Stage {
    pub host: HWND,
    device: IDCompositionDevice,
    _target: IDCompositionTarget,
    fade: IDCompositionEffectGroup,
    strips: Vec<IDCompositionMatrixTransform3D>,
    size: (f32, f32),
    area: Rect,
}

impl Stage {
    /// `size` is that of the picture with its margin and `area` the part of the screen it stays in.
    pub fn new(paper: &Paper, size: (f32, f32), strips: usize, area: Rect, takes_clicks: bool) -> Result<Self> {
        let through = if takes_clicks { WINDOW_EX_STYLE(0) } else { WS_EX_LAYERED | WS_EX_TRANSPARENT };
        let host = create(WS_EX_NOREDIRECTIONBITMAP | through, paper.stands_for, area)?;
        Self::fill(host, paper, size, strips, area).inspect_err(|_| _ = unsafe { DestroyWindow(host) })
    }

    fn fill(host: HWND, paper: &Paper, size: (f32, f32), count: usize, area: Rect) -> Result<Self> {
        unsafe {
            let device = device()?;
            let target = device.CreateTargetForHwnd(host, true)?;
            let picture = device.CreateSurfaceFromHwnd(paper.hwnd)?;
            let (root, fade) = (device.CreateVisual()?, device.CreateEffectGroup()?);
            root.SetEffect(&fade)?;
            let tall = size.1 / count as f32;
            let mut strips = Vec::with_capacity(count);
            for i in 0..count {
                let (outer, inner) = (device.CreateVisual()?, device.CreateVisual()?);
                inner.SetContent(&picture)?;
                inner.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                // Soft edges would let the desktop shine through between the strips.
                outer.SetBorderMode(DCOMPOSITION_BORDER_MODE_HARD)?;
                inner.SetBorderMode(DCOMPOSITION_BORDER_MODE_HARD)?;
                // Each strip reaches a little under the next one.
                let bottom = ((i + 1) as f32 * tall + 0.75).min(size.1);
                inner.SetClip2(&D2D_RECT_F { left: 0.0, top: i as f32 * tall, right: size.0, bottom })?;
                outer.AddVisual(&inner, false, None)?;
                let bend = device.CreateMatrixTransform3D()?;
                outer.SetEffect(&bend)?;
                root.AddVisual(&outer, false, None)?;
                strips.push(bend);
            }
            target.SetRoot(&root)?;
            Ok(Self { host, device, _target: target, fade, strips, size, area })
        }
    }

    /// Lays the picture along `line`, which gets 0 for its top and 1 for its bottom.
    pub fn pose(&self, opacity: f32, line: impl Fn(f32) -> Line) {
        let count = self.strips.len() as f32;
        let tall = self.size.1 / count;
        let local = |v: f32| {
            let line = line(v);
            Line { y: line.y - self.area.y, left: line.left - self.area.x, right: line.right - self.area.x }
        };
        for (i, strip) in self.strips.iter().enumerate() {
            let i = i as f32;
            let bend = bend(self.size.0, (i * tall, (i + 1.0) * tall), local(i / count), local((i + 1.0) / count));
            let _ = unsafe { strip.SetMatrix(&bend) };
        }
        unsafe {
            let _ = self.fade.SetOpacity2(opacity.clamp(0.0, 1.0));
            let _ = self.device.Commit();
        }
    }

    pub fn raise(&self) {
        unsafe {
            let _ = ShowWindow(self.host, SW_SHOWNA);
            let _ = self.device.WaitForCommitCompletion();
        }
        until_shown();
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.host) };
    }
}

/// Turns the strip between `from` and `to` of a picture `wide` across into the shape between two lines.
/// Seen as a sheet that leans towards the viewer, any such shape is exact and joins the next one.
fn bend(wide: f32, (from, to): (f32, f32), top: Line, low: Line) -> Matrix4x4 {
    let across = |line: Line| ((line.right - line.left) / wide).max(1e-4);
    let (first, lean, tall) = (across(top), across(top) / across(low), to - from);
    let (dx, dy, dw) = ((low.left * lean - top.left) / tall, (low.y * lean - top.y) / tall, (lean - 1.0) / tall);
    Matrix4x4 {
        M11: first,
        M21: dx,
        M22: dy,
        M24: dw,
        M33: 1.0,
        M41: top.left - from * dx,
        M42: top.y - from * dy,
        M44: 1.0 - from * dw,
        ..Default::default()
    }
}

/// Found by name, so programs whose windows never move this way don't load the library.
unsafe fn device() -> Result<IDCompositionDevice> {
    type Create = unsafe extern "system" fn(*mut std::ffi::c_void, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT;
    let library = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
    let create = GetProcAddress(library, s!("DCompositionCreateDevice")).ok_or_else(Error::from_thread)?;
    let create: Create = std::mem::transmute(create);
    let mut device = std::ptr::null_mut();
    create(std::ptr::null_mut(), &IDCompositionDevice::IID, &mut device).ok()?;
    Ok(IDCompositionDevice::from_raw(device))
}

fn create(extra: WINDOW_EX_STYLE, stands_for: HWND, area: Rect) -> Result<HWND> {
    static KNOWN: Once = Once::new();
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        KNOWN.call_once(|| {
            let arrow = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: instance, hCursor: arrow, lpszClassName: CLASS, ..Default::default() });
        });
        let style = extra | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let (x, y, w, h) = (area.x as i32, area.y as i32, area.w as i32, area.h as i32);
        let hwnd = CreateWindowExW(style, CLASS, w!(""), WS_POPUP, x, y, w, h, None, None, Some(instance), None)?;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, stands_for.0 as isize);
        Ok(hwnd)
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let window = HWND(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut _);
    match message {
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => SendMessageW(window, message, Some(w), Some(l)),
        WM_MOUSEFIRST..=WM_MOUSELAST => {
            let (x, y) = (l.0 as i16 as i32 - MARGIN, (l.0 >> 16) as i16 as i32 - MARGIN);
            SendMessageW(window, message, Some(w), Some(LPARAM(((y << 16) | (x & 0xFFFF)) as isize)))
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(hwnd, message, w, l),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn through(m: &Matrix4x4, x: f32, y: f32) -> (f32, f32) {
        let depth = x * m.M14 + y * m.M24 + m.M44;
        ((x * m.M11 + y * m.M21 + m.M41) / depth, (x * m.M12 + y * m.M22 + m.M42) / depth)
    }

    #[test]
    fn a_strip_ends_exactly_on_its_lines() {
        let (top, low) = (Line { y: 40.0, left: 100.0, right: 130.0 }, Line { y: 58.0, left: 90.0, right: 400.0 });
        let m = bend(800.0, (320.0, 340.0), top, low);
        for (corner, wanted) in [((0.0, 320.0), (100.0, 40.0)), ((800.0, 320.0), (130.0, 40.0)), ((0.0, 340.0), (90.0, 58.0)), ((800.0, 340.0), (400.0, 58.0))] {
            let got = through(&m, corner.0, corner.1);
            assert!((got.0 - wanted.0).abs() < 0.05 && (got.1 - wanted.1).abs() < 0.05, "{corner:?} lands on {got:?}");
        }
    }
}
