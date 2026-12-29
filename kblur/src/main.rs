#![windows_subsystem = "windows"]

mod cursor;
mod render;
mod settings;
mod trail;
mod tray;

use render::Renderer;
use settings::{ENABLED, LENGTH_MS, STRENGTH};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use trail::{Stamp, Trail};
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How long the still overlay stays up, so short pauses don't show and hide it.
const LINGER: Duration = Duration::from_millis(1000);
/// Raw input wakes us at once; polling covers elevated windows, which block it.
const IDLE_POLL_MS: u32 = 30;
const HIDDEN_POLL_MS: u32 = 100;
const FIRST_FRAME: f64 = 0.008;
/// Frames between sampling the mouse and that frame appearing on screen.
const LATENCY_FRAMES: f64 = 2.0;

fn main() -> Result<()> {
    let demo = std::env::args().any(|a| a == "--demo");
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        run_at_full_speed();
    }
    settings::load();
    if demo {
        return run_demo();
    }
    unsafe {
        CreateMutexW(None, true, w!("Local\\kblur"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
    }
    std::thread::spawn(|| {
        if tray::run().is_err() {
            tray::QUIT.store(true, Relaxed);
        }
    });
    let window = create_overlay()?;
    while !tray::QUIT.load(Relaxed) {
        // Monitor changes and driver resets end the session; build a fresh one.
        if Session::new(window).and_then(|mut session| session.run()).is_err() {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    Ok(())
}

/// Windows slows down background processes, which would make the trail stutter.
unsafe fn run_at_full_speed() {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    let (data, size) = (&state as *const _ as *const _, size_of_val(&state) as u32);
    let _ = SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, data, size);
    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
}

/// Graphics drivers touch far more memory while starting than they need to run.
fn release_startup_memory() {
    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => DefWindowProcW(window, message, w, l),
    }
}

fn create_overlay() -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            lpszClassName: w!("kblurOverlay"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let style = WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | WS_EX_NOREDIRECTIONBITMAP;
        let name = class.lpszClassName;
        let window =
            CreateWindowExW(style, name, None, WS_POPUP, 0, 0, 1, 1, None, None, Some(instance), None)?;
        SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
        // Stops the taskbar treating a screen-sized window as a fullscreen app.
        SetPropW(window, w!("NonRudeHWND"), Some(HANDLE(1 as _)))?;
        Ok(window)
    }
}

fn desktop_bounds() -> RECT {
    unsafe {
        let (left, top) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        RECT {
            left,
            top,
            right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

fn ticks_per_second() -> f64 {
    let mut frequency = 0;
    let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
    frequency as f64
}

fn now() -> f64 {
    let mut ticks = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut ticks) };
    ticks as f64 / ticks_per_second()
}

/// Asks for a message on every mouse movement. Off while drawing or while a game
/// hides the cursor, so a 1000 Hz mouse never floods us.
fn watch_mouse(window: HWND, on: bool) {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { window } else { HWND::default() },
    };
    let _ = unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) };
}

fn pump_messages() {
    let mut message = MSG::default();
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

struct Session {
    window: HWND,
    renderer: Renderer,
    trail: Trail,
    stamps: Vec<Stamp>,
    shown: bool,
    cursor: HCURSOR,
    cursor_width: f32,
    frame_time: f64,
}

impl Session {
    fn new(window: HWND) -> Result<Self> {
        tray::DISPLAY_CHANGED.store(false, Relaxed);
        let bounds = desktop_bounds();
        let (width, height) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
        let flags = SWP_NOACTIVATE | SWP_HIDEWINDOW;
        unsafe { SetWindowPos(window, Some(HWND_TOPMOST), bounds.left, bounds.top, width, height, flags)? };
        Ok(Self {
            window,
            renderer: Renderer::new(window, bounds)?,
            trail: Trail::default(),
            stamps: Vec::with_capacity(trail::MAX_STAMPS),
            shown: false,
            cursor: HCURSOR::default(),
            cursor_width: 12.0,
            frame_time: 1.0 / 60.0,
        })
    }

    fn should_stop(&self) -> bool {
        tray::QUIT.load(Relaxed) || tray::DISPLAY_CHANGED.load(Relaxed)
    }

    fn run(&mut self) -> Result<()> {
        release_startup_memory();
        while self.wait_for_movement() {
            self.animate()?;
        }
        self.show(false);
        Ok(())
    }

    fn show(&mut self, on: bool) {
        if on == self.shown {
            return;
        }
        // Showing again also lifts the overlay above newer topmost windows.
        let visibility = if on { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
        let flags = visibility | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
        let _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
        self.shown = on;
    }

    /// Sleeps until the visible cursor moves. Returns false when the session is over.
    fn wait_for_movement(&mut self) -> bool {
        let started = Instant::now();
        let mut watching = false;
        let moved = loop {
            pump_messages();
            if self.should_stop() {
                break false;
            }
            let position = if ENABLED.get() == 1 { cursor::current() } else { None };
            if position.is_some() != watching {
                watching = position.is_some();
                watch_mouse(self.window, watching);
            }
            match (position, self.trail.last()) {
                (None, _) => self.trail.clear(),
                (Some((x, y, _)), None) => self.trail.push(x, y, now(), 1.0),
                (Some((x, y, _)), Some(last)) if (x, y) != (last.x, last.y) => break true,
                _ => {}
            }
            if position.is_none() || started.elapsed() > LINGER {
                self.show(false);
            }
            let timeout = if watching { IDLE_POLL_MS } else { HIDDEN_POLL_MS };
            unsafe { MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        };
        if watching {
            watch_mouse(self.window, false);
        }
        self.trail.rest_until(now() - FIRST_FRAME);
        moved
    }

    /// Draws a frame per screen refresh until the trail has faded away.
    fn animate(&mut self) -> Result<()> {
        self.show(true);
        let mut previous = None;
        while !self.should_stop() && ENABLED.get() == 1 {
            self.wait_for_frame();
            pump_messages();
            let Some((x, y, handle)) = cursor::current() else { break };
            let t = now();
            if let Some(previous) = previous.replace(t) {
                self.track_frame_time(t - previous);
            }
            self.use_cursor(handle)?;
            self.trail.push(x, y, t, trail_length());
            if self.trail.is_still() {
                break;
            }
            self.draw()?;
        }
        self.renderer.draw(&mut [], 0.0)
    }

    fn wait_for_frame(&self) {
        unsafe { WaitForSingleObject(self.renderer.frame_ready, 100) };
    }

    fn track_frame_time(&mut self, measured: f64) {
        self.frame_time += (measured.clamp(0.002, 0.04) - self.frame_time) * 0.1;
    }

    fn draw(&mut self) -> Result<()> {
        let lead = self.frame_time * LATENCY_FRAMES;
        self.trail.stamps(trail_length(), lead, self.cursor_width, &mut self.stamps);
        self.renderer.draw(&mut self.stamps, STRENGTH.get() as f32 / 100.0)
    }

    fn use_cursor(&mut self, handle: HCURSOR) -> Result<()> {
        let theme_changed = tray::CURSOR_CHANGED.swap(false, Relaxed);
        if handle == self.cursor && !theme_changed {
            return Ok(());
        }
        self.cursor = handle;
        // An app can destroy its cursor before we read it; keep the last image then.
        if let Ok(sprite) = cursor::load(handle) {
            self.cursor_width = sprite.solid_width;
            self.renderer.set_cursor(&sprite)?;
        }
        Ok(())
    }
}

fn trail_length() -> f64 {
    LENGTH_MS.get() as f64 / 1000.0
}

/// `--demo`: sweeps a fake cursor over the desktop and prints timing. Moves nothing real.
fn run_demo() -> Result<()> {
    let mut session = Session::new(create_overlay()?)?;
    session.use_cursor(unsafe { LoadCursorW(None, IDC_ARROW)? })?;
    session.show(true);
    let bounds = desktop_bounds();
    let centre = ((bounds.left + bounds.right) as f32 / 2.0, (bounds.top + bounds.bottom) as f32 / 2.0);

    let start = now();
    let (mut sampled, mut latency, mut work) = (Vec::new(), Vec::new(), Vec::new());
    while now() - start < 4.0 {
        session.wait_for_frame();
        pump_messages();
        let t = now();
        if let Some(previous) = sampled.last() {
            session.track_frame_time(t - previous);
        }
        let phase = ((t - start) * 5.0) as f32;
        let (x, y) = (centre.0 + phase.sin() * 1500.0, centre.1 + (phase * 2.0).sin() * 350.0);
        session.trail.push(x, y, t, trail_length());
        session.draw()?;
        sampled.push(t);
        work.push(now() - t);
        if let Some((shown, ticks)) = session.renderer.last_shown() {
            if let Some(sample) = (shown as usize).checked_sub(1).and_then(|i| sampled.get(i)) {
                latency.push(ticks as f64 / ticks_per_second() - sample);
            }
        }
    }
    let frames = sampled.windows(2).map(|t| t[1] - t[0]).collect();
    for (name, mut values) in [("frame", frames), ("sample to screen", latency), ("cpu work", work)] {
        values.sort_by(f64::total_cmp);
        let at = |q: f64| values.get((values.len() as f64 * q) as usize).map_or(f64::NAN, |v| v * 1000.0);
        println!("{name}: {} samples, median {:.2} ms, 99% {:.2} ms", values.len(), at(0.5), at(0.99));
    }
    Ok(())
}
