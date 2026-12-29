//! The running wallpaper: one window per screen behind the icons, drawn together.

use crate::desktop::{self, Screen};
use crate::draw::{Painter, Surface};
use crate::news;
use crate::ready::Ready;
use kit::settings::Settings;
use std::time::{Duration, Instant};
use windows::core::{w, Error, Owned, Result};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How often it looks whether the desktop can be seen.
const LOOK: Duration = Duration::from_millis(500);
/// Gaps between windows are not worth moving for.
const WORTH_IT: f32 = 0.05;

struct Pane {
    window: HWND,
    surface: Surface,
    seen: bool,
}

impl Drop for Pane {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

pub struct Stage {
    ready: Ready,
    painter: Painter,
    host: HWND,
    screens: Vec<Screen>,
    panes: Vec<Pane>,
    settings: Settings,
}

impl Stage {
    pub fn set(ready: Ready, clock: f64) -> Result<Self> {
        let host = desktop::behind_icons().ok_or_else(Error::empty)?;
        let painter = Painter::new(&ready)?;
        painter.set_time(&ready, clock);
        let mut stage = Self { ready, painter, host, screens: desktop::screens(), panes: Vec::new(), settings: Settings::load() };
        for screen in stage.screens.clone() {
            let window = pane(host, &screen)?;
            let surface = stage.painter.window(&stage.ready, window, screen.size());
            let mut pane = Pane { window, surface: surface.inspect_err(|_| _ = unsafe { DestroyWindow(window) })?, seen: false };
            while pane.surface.is_new() {
                stage.painter.draw(&mut pane.surface)?;
            }
            // Windows puts new ones below their neighbours.
            unsafe { SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)? };
            stage.panes.push(pane);
        }
        Ok(stage)
    }

    /// Runs until something changed that it cannot adapt to, or it has to stop.
    pub fn play(&mut self, clock: &mut f64) -> Result<()> {
        let timer = Timer::new()?;
        let frame = |settings: &Settings| Duration::from_secs_f32(1.0 / settings.number("wallpaper frames", 1.0, 60.0));
        let mut every = frame(&self.settings);
        let (mut looked, mut last) = (None::<Instant>, Instant::now());
        timer.every(every)?;
        let mut resting = false;
        while timer.wait() {
            if looked.is_none_or(|then| then.elapsed() >= LOOK - every / 2) {
                looked = Some(Instant::now());
                if self.settings.is_stale() {
                    self.settings = Settings::load();
                    every = frame(&self.settings);
                }
                if !self.look() {
                    return Ok(());
                }
            }
            let moving = self.panes.iter().any(|pane| pane.seen && pane.surface.moves());
            let passed = last.elapsed();
            last = Instant::now();
            if moving {
                *clock += passed.min(every * 2).as_secs_f64();
                self.painter.set_time(&self.ready, *clock);
                for pane in self.panes.iter_mut().filter(|pane| pane.seen) {
                    self.painter.draw(&mut pane.surface)?;
                }
            }
            if moving == resting {
                resting = !moving;
                timer.every(if resting { LOOK } else { every })?;
                if resting {
                    kit::window::trim_memory();
                }
            }
        }
        Ok(())
    }

    /// Notes which screens can be seen. False if the desktop or the screens are not the same any more.
    fn look(&mut self) -> bool {
        if !unsafe { IsWindow(Some(self.host)) }.as_bool() || desktop::screens() != self.screens {
            return false;
        }
        // Everything stops for a game, as it did in Wallpaper Engine.
        let away = news::is_away() || desktop::is_busy();
        for (pane, open) in self.panes.iter_mut().zip(desktop::uncovered(&self.screens)) {
            pane.seen = !away && open > WORTH_IT && !desktop::is_buried(pane.window);
        }
        true
    }
}

fn pane(host: HWND, screen: &Screen) -> Result<HWND> {
    let mut corner = [POINT { x: screen.area.left, y: screen.area.top }];
    let (width, height) = screen.size();
    let style = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP;
    unsafe {
        windows::Win32::Graphics::Gdi::MapWindowPoints(None, Some(host), &mut corner);
        CreateWindowExW(style, news::CLASS, w!("kwall screen"), WS_CHILD, corner[0].x, corner[0].y, width as i32, height as i32, Some(host), None, None, None)
    }
}

/// Wakes the program at even steps.
struct Timer(Owned<HANDLE>);

impl Timer {
    fn new() -> Result<Self> {
        let made = unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)? };
        Ok(Self(unsafe { Owned::new(made) }))
    }

    fn every(&self, time: Duration) -> Result<()> {
        let first = -(time.as_nanos() as i64 / 100);
        unsafe { SetWaitableTimer(*self.0, &first, time.as_millis() as i32, None, None, false) }
    }

    /// Waits for the next step. False when the stage has to end.
    fn wait(&self) -> bool {
        loop {
            let woken = unsafe { MsgWaitForMultipleObjectsEx(Some(&[*self.0]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            if news::read() {
                return false;
            }
            if woken == WAIT_OBJECT_0 {
                return true;
            }
        }
    }
}

/// The whole program on a desktop nobody sees, with a stand-in for the window behind the icons.
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering::Relaxed;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    use windows::Win32::System::StationsAndDesktops::*;
    use windows::Win32::UI::HiDpi::*;

    unsafe extern "system" fn plain(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
        DefWindowProcW(window, message, wide, long)
    }

    fn window(class: PCWSTR, parent: Option<HWND>, area: RECT) -> HWND {
        unsafe {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), lpszClassName: class, ..Default::default() });
            let style = if parent.is_some() { WS_CHILD } else { WS_POPUP } | WS_VISIBLE;
            let size = (area.right - area.left, area.bottom - area.top);
            CreateWindowExW(Default::default(), class, None, style, area.left, area.top, size.0, size.1, parent, None, None, None).unwrap()
        }
    }

    enum Ask {
        Cover(RECT),
        Uncover,
        /// Another wallpaper program puts its window on top.
        Bury,
        EndDesktop,
    }

    /// Plays the desktop program: icons, the window behind them, and windows on top when asked.
    fn act(ask: Receiver<Ask>, done: Sender<()>) {
        let all = desktop::screens().iter().fold(RECT::default(), |a, s| RECT {
            left: a.left.min(s.area.left), top: a.top.min(s.area.top), right: a.right.max(s.area.right), bottom: a.bottom.max(s.area.bottom),
        });
        window(w!("Progman"), None, all);
        let behind = window(w!("WorkerW"), None, all);
        let icons = window(w!("WorkerW"), None, all);
        window(w!("SHELLDLL_DefView"), Some(icons), all);
        done.send(()).unwrap();
        let mut covers = Vec::new();
        loop {
            let mut message = MSG::default();
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            match ask.recv_timeout(Duration::from_millis(100)) {
                Ok(Ask::Cover(area)) => covers.push(window(w!("kwall cover"), None, area)),
                Ok(Ask::Bury) => {
                    let other = window(w!("kwall cover"), Some(behind), all);
                    unsafe { SetWindowPos(other, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE).unwrap() };
                    covers.push(other);
                }
                Ok(Ask::Uncover) => covers.drain(..).for_each(|cover| _ = unsafe { DestroyWindow(cover) }),
                // Closing it needs an answer from the wallpaper's windows, so nobody may wait for this.
                Ok(Ask::EndDesktop) => {
                    let _ = unsafe { DestroyWindow(behind) };
                    continue;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return,
            }
            done.send(()).unwrap();
        }
    }

    fn cycles() -> f64 {
        let mut count = 0;
        unsafe { windows::Win32::System::WindowsProgramming::QueryProcessCycleTime(GetCurrentProcess(), &mut count).unwrap() };
        count as f64
    }

    fn own_cycles() -> f64 {
        let mut count = 0;
        unsafe { windows::Win32::System::WindowsProgramming::QueryThreadCycleTime(GetCurrentThread(), &mut count).unwrap() };
        count as f64
    }

    /// Runs `check` with a stage on a desktop of its own. It gets a way to ask the desktop
    /// for things, and the time the wallpaper has played.
    fn on_hidden_desktop(package: Vec<u8>, name: &str, check: impl FnOnce(&dyn Fn(Ask), &mut dyn FnMut(f32) -> (f64, bool)) + Send + 'static) {
        let path = std::env::temp_dir().join(format!("kwall stage {name} {}", std::process::id()));
        std::fs::write(path.with_extension("pkg"), package).unwrap();
        let name = HSTRING::from(format!("kwall {name}"));
        std::thread::spawn(move || {
            let desktop = unsafe {
                let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                CreateDesktopW(&name, None, None, Default::default(), 0x1000_0000, None).unwrap()
            };
            let raw = desktop.0 as isize;
            let (ask, asked) = channel();
            let (done, finished) = channel();
            let actor = std::thread::spawn(move || {
                unsafe { SetThreadDesktop(HDESK(raw as _)).unwrap() };
                act(asked, done);
            });
            unsafe { SetThreadDesktop(desktop).unwrap() };
            finished.recv().unwrap();
            news::listen().unwrap();
            let (width, height) = crate::store::largest(&desktop::screens());
            crate::ready::prepare(&path.with_extension("pkg"), &path, width, height).unwrap();
            let mut stage = Stage::set(Ready::open(&path).unwrap(), 0.0).unwrap();
            let mut clock = 0.0;
            let request = |what: Ask| {
                let answers = !matches!(what, Ask::EndDesktop);
                ask.send(what).unwrap();
                if answers {
                    finished.recv().unwrap();
                }
            };
            // Plays for some seconds. Gives the time that passed in the picture, and whether the stage would go on.
            let mut play = |seconds: f32| {
                let from = clock;
                let me = unsafe { GetCurrentThreadId() };
                let bell = std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs_f32(seconds));
                    news::ring(me);
                });
                let whole = Instant::now();
                stage.play(&mut clock).unwrap();
                let went_on = whole.elapsed().as_secs_f32() >= seconds - 0.05;
                bell.join().unwrap();
                news::read();
                (clock - from, went_on)
            };
            check(&request, &mut play);
            drop(stage);
            drop(ask);
            actor.join().unwrap();
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(path.with_extension("pkg"));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn it_moves_only_while_it_can_be_seen() {
        on_hidden_desktop(crate::scene::tests::package(256, 144, 127), "seen", |ask, play| {
            let all = desktop::screens().iter().fold(RECT::default(), |a, s| RECT { right: a.right.max(s.area.right), bottom: a.bottom.max(s.area.bottom), ..a });
            let about = |(moved, went_on): (f64, bool), wanted: f64| assert!(went_on && (moved - wanted).abs() < 0.4, "moved {moved:.2} s, expected {wanted}");
            about(play(1.5), 1.5);
            ask(Ask::Cover(all));
            play(0.7);
            about(play(1.0), 0.0);
            ask(Ask::Uncover);
            play(0.7);
            about(play(1.0), 1.0);
            desktop::tests::BUSY.store(true, Relaxed);
            play(0.7);
            about(play(1.0), 0.0);
            desktop::tests::BUSY.store(false, Relaxed);
            ask(Ask::Bury);
            play(0.7);
            about(play(1.0), 0.0);
            ask(Ask::Uncover);
            ask(Ask::EndDesktop);
            let (_, went_on) = play(2.0);
            assert!(!went_on, "it has to notice that the desktop program closed");
        });
    }

    /// `cargo test --release -p kwall share -- --ignored --nocapture`, with KWALL set to a package.
    /// Handing over pictures costs something else here than behind the real desktop, so measure that there.
    #[test]
    #[ignore = "measures"]
    fn running_share() {
        let package = std::fs::read(std::env::var("KWALL").expect("KWALL has to name a package")).unwrap();
        on_hidden_desktop(package, "share", |ask, play| {
            let start = (Instant::now(), cycles());
            std::thread::spawn(|| {
                let until = Instant::now();
                while until.elapsed().as_millis() < 200 {
                    std::hint::spin_loop();
                }
            })
            .join()
            .unwrap();
            let rate = (cycles() - start.1) / start.0.elapsed().as_secs_f64();
            let mut share = |what: &str| {
                play(1.0);
                let before = (cycles(), own_cycles());
                let (moved, _) = play(8.0);
                let part = |cycles: f64| cycles / 8.0 / rate * 100.0;
                println!("{what}: {:.2} % of a core, {:.2} % in its own thread, moved {moved:.1} s in 8", part(cycles() - before.0), part(own_cycles() - before.1));
            };
            share("in sight");
            ask(Ask::Cover(RECT { left: -9999, top: -9999, right: 9999, bottom: 9999 }));
            share("covered");
        });
    }
}
