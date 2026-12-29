//! The fruit in the middle of the screen until the first window is there.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SIDE: f32 = 96.0;
/// How far the fruit floats up and down.
const FLOAT: f32 = 5.0;
const SWING: f32 = 1.4;
const APPEARS: f32 = 0.16;
const LEAVES: f32 = 0.14;
/// If no window ever comes, the fruit does not stay either.
const LONGEST: Duration = Duration::from_secs(20);
/// Moving in from another browser takes a while.
const LONGEST_MOVE: Duration = Duration::from_secs(20 * 60);
const FRAME: Duration = Duration::from_millis(8);

/// Slow sites do not keep the fruit in front of the window.
const PATIENCE: Duration = Duration::from_millis(700);

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static SHOWS: AtomicBool = AtomicBool::new(false);
static ASIDE: AtomicBool = AtomicBool::new(false);

/// Makes room for a question.
pub fn step_aside(yes: bool) {
    ASIDE.store(yes, Ordering::Relaxed);
}

/// The first window exists.
pub fn has_window(window: isize) {
    let _ = WINDOW.compare_exchange(0, window, Ordering::Relaxed, Ordering::Relaxed);
}

/// The first page is there, so the fruit may leave.
pub fn has_page() {
    SHOWS.store(true, Ordering::Relaxed);
}

pub fn show(moves: bool) {
    let longest = if moves { LONGEST_MOVE } else { LONGEST };
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || unsafe {
        let _ = run(longest);
    });
}

unsafe fn run(longest: Duration) -> windows::core::Result<()> {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let mut cursor = POINT::default();
    let _ = GetCursorPos(&mut cursor);
    let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY);
    let (mut dpi, mut other) = (96, 96);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(monitor, &mut info);
    let scale = dpi as f32 / 96.0;
    let side = (SIDE * scale) as i32;
    let (x, y) = ((info.rcWork.left + info.rcWork.right - side) / 2, (info.rcWork.top + info.rcWork.bottom - side) / 2);
    let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
    let window = CreateWindowExW(style, w!("Static"), w!("Tangerine is loading"), WS_POPUP, x, y, side, side, None, None, None, None)?;
    let picture = picture(side)?;
    let show = |up: f32, seen: f32| {
        let place = POINT { x, y: y + (up * scale).round() as i32 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: (seen.clamp(0.0, 1.0) * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        let _ = UpdateLayeredWindow(window, None, Some(&place), Some(&SIZE { cx: side, cy: side }), Some(picture), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
    };
    show(0.0, 0.0);
    let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
    let start = Instant::now();
    let mut visible: Option<Instant> = None;
    let mut leaving: Option<Instant> = None;
    loop {
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
        let since = start.elapsed().as_secs_f32();
        let left = leaving.map_or(0.0, |leaving| leaving.elapsed().as_secs_f32() / LEAVES);
        if left >= 1.0 {
            break;
        }
        show(FLOAT * -(since / SWING * std::f32::consts::TAU).sin(), if ASIDE.load(Ordering::Relaxed) { 0.0 } else { (since / APPEARS).min(1.0) * (1.0 - left) });
        let browser = WINDOW.load(Ordering::Relaxed);
        if visible.is_none() && browser != 0 && IsWindowVisible(HWND(browser as _)).as_bool() {
            visible = Some(Instant::now());
        }
        let is_there = visible.is_some_and(|visible| SHOWS.load(Ordering::Relaxed) || visible.elapsed() > PATIENCE);
        if leaving.is_none() && (is_there || start.elapsed() > longest) {
            leaving = Some(Instant::now());
        }
        std::thread::sleep(FRAME);
    }
    DestroyWindow(window)
}

/// The fruit as Windows wants it: upside down as numbers go, blue first, colours already weakened by how
/// much one sees through them.
unsafe fn picture(side: i32) -> windows::core::Result<HDC> {
    let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, ..Default::default() };
    let mut bits = std::ptr::null_mut();
    let bitmap = CreateDIBSection(None, &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0)?;
    let to = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), (side * side) as usize);
    for (to, from) in to.iter_mut().zip(fruit::draw(side as usize).chunks_exact(4)) {
        let weak = |colour: u8| (colour as u32 * from[3] as u32 / 255) as u8;
        *to = [weak(from[2]), weak(from[1]), weak(from[0]), from[3]];
    }
    let picture = CreateCompatibleDC(None);
    SelectObject(picture, bitmap.into());
    Ok(picture)
}
