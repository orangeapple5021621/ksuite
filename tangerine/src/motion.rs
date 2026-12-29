//! Lets the browser's windows come and go like those on a Mac. The engine draws them, so what moves is a
//! picture of the window while the window itself is hidden.

use kit::act::{self, Act, Kind};
use kit::ghost::{cloak, MARGIN};
use kit::pace::Pace;
use kit::{Canvas, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::BOOL;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

const MARK: usize = 0x7A1A;
const WAITS: usize = 0x7A1B;
/// A new window is shown once its first page is there, but never later than this.
const PATIENCE: Duration = Duration::from_millis(900);
/// How long a picture may be used for closing.
const FRESH: Duration = Duration::from_secs(3);

/// What is known about a window.
#[derive(Default)]
struct Known {
    /// Waits for its first page since then.
    waits: Option<Instant>,
    has_page: bool,
    was_shown: bool,
    away: bool,
    returning: bool,
    /// Its last picture, from when it left or was about to close.
    picture: Option<(Canvas, Instant)>,
}

thread_local! {
    static KNOWN: RefCell<HashMap<isize, Known>> = RefCell::default();
}

/// Something for the thread that moves the pictures.
enum Job {
    Play { window: isize, kind: Kind, home: Rect, picture: Canvas, ready: Sender<()> },
    /// The window is wanted back while it still leaves, or the other way round.
    Turn { window: isize, leave: bool, turned: Sender<bool> },
    /// A stretched picture now knows where to go, or that it is not needed.
    Aim { window: isize, to: Option<Rect> },
    Finish(Sender<()>),
}

// A canvas is memory with a handle on it; it only ever belongs to one thread at a time.
unsafe impl Send for Job {}

fn stage() -> &'static Sender<Job> {
    static STAGE: OnceLock<Sender<Job>> = OnceLock::new();
    STAGE.get_or_init(|| {
        let (send, receive) = channel();
        let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || run(receive));
        send
    })
}

fn is_wanted() -> bool {
    let mut wanted = BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut wanted as *mut _ as *mut _), Default::default()) };
    wanted.as_bool()
}

/// Takes care of every window that this thread opens from now on.
pub fn begin() {
    if is_wanted() {
        // The engine shows a window before it tells anybody about it, so it has to be met at its birth.
        let _ = unsafe { SetWindowsHookExW(WH_CBT, Some(on_birth), None, GetCurrentThreadId()) };
    }
}

unsafe extern "system" fn on_birth(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HCBT_CREATEWND as i32 {
        let window = HWND(w.0 as *mut _);
        let about = &*(*(l.0 as *const CBT_CREATEWNDW)).lpcs;
        if WINDOW_STYLE(about.style as u32).contains(WS_OVERLAPPEDWINDOW) && about.hwndParent.is_invalid() {
            follow(window);
        }
    }
    CallNextHookEx(None, code, w, l)
}

fn follow(window: HWND) {
    let mut class = [0; 20];
    let length = unsafe { GetClassNameW(window, &mut class) } as usize;
    if !String::from_utf16_lossy(&class[..length]).starts_with("Chrome_WidgetWin") {
        return;
    }
    KNOWN.with_borrow_mut(|all| all.insert(window.0 as isize, Known::default()));
    let _ = unsafe { SetWindowSubclass(window, Some(on_message), MARK, 0) };
}

/// The first page of a new window has begun.
pub fn has_page() {
    KNOWN.with_borrow_mut(|all| all.values_mut().filter(|known| known.waits.is_some()).for_each(|known| known.has_page = true));
}

/// Lets what still moves come to its end before the program closes.
pub fn finish() {
    let (send, receive) = channel();
    if stage().send(Job::Finish(send)).is_ok() {
        let _ = receive.recv_timeout(Duration::from_millis(400));
    }
}

fn with<T>(window: HWND, job: impl FnOnce(&mut Known) -> T) -> Option<T> {
    KNOWN.with_borrow_mut(|all| all.get_mut(&(window.0 as isize)).map(job))
}

/// Where a window seems to be; Windows gives it an edge that nobody sees.
fn place(window: HWND) -> Rect {
    let mut area = RECT::default();
    let _ = unsafe { DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut area as *mut _ as *mut _, size_of::<RECT>() as u32) };
    Rect::new(area.left as f32, area.top as f32, (area.right - area.left) as f32, (area.bottom - area.top) as f32)
}

/// Takes a picture of a window as it is right now.
fn picture(window: HWND) -> Option<Canvas> {
    const WHOLE: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
    let mut outer = RECT::default();
    unsafe { GetWindowRect(window, &mut outer) }.ok()?;
    let seen = place(window);
    let (w, h) = (outer.right - outer.left, outer.bottom - outer.top);
    if seen.w < 60.0 || seen.h < 60.0 || w <= 0 || h <= 0 {
        return None;
    }
    let mut all = Canvas::exact(w, h);
    if !unsafe { PrintWindow(window, all.dc, WHOLE) }.as_bool() {
        return None;
    }
    let (left, top) = ((seen.x as i32 - outer.left).max(0), (seen.y as i32 - outer.top).max(0));
    let (wide, high) = ((seen.w as i32).min(w - left), (seen.h as i32).min(h - top));
    let mut picture = Canvas::with_margin(wide, high, MARGIN, kit::scale::of_window(window));
    for y in 0..high {
        let from = &all.line(y + top)[left as usize..][..wide as usize];
        picture.line(y).iter_mut().zip(from).for_each(|(to, from)| *to = from | 0xFF00_0000);
    }
    Some(picture)
}

/// Puts a moving picture in the window's place, and returns once it is there.
fn play(window: HWND, kind: Kind, home: Rect, picture: Canvas) -> bool {
    let (send, receive) = channel();
    let job = Job::Play { window: window.0 as isize, kind, home, picture, ready: send };
    stage().send(job).is_ok() && receive.recv_timeout(Duration::from_millis(250)).is_ok()
}

fn turn(window: HWND, leave: bool) -> bool {
    let (send, receive) = channel();
    let job = Job::Turn { window: window.0 as isize, leave, turned: send };
    stage().send(job).is_ok() && receive.recv_timeout(Duration::from_millis(250)) == Ok(true)
}

/// Sucks a window into the bar.
fn leave(window: HWND) {
    if with(window, |known| std::mem::replace(&mut known.away, true)) == Some(true) || turn(window, true) {
        return;
    }
    let Some(mut picture) = picture(window) else { return };
    let copy = copy(&mut picture);
    with(window, |known| known.picture = Some((copy, Instant::now())));
    let kind = Kind::Genie { dock: act::dock(window, act::BROWSER), leaving: true };
    play(window, kind, place(window), picture);
}

fn copy(from: &mut Canvas) -> Canvas {
    let (w, h) = from.real_size();
    let mut to = Canvas::with_margin(w, h, MARGIN, from.scale);
    (0..h).for_each(|y| to.line(y).copy_from_slice(from.line(y)));
    to
}

fn come_back(window: HWND) {
    let picture = with(window, |known| known.picture.take()).flatten();
    let home = place(window);
    // At another place or size than before its picture does not fit any more.
    let fits = picture.filter(|(picture, _)| {
        let (w, h) = picture.real_size();
        (w - home.w as i32).abs() < 3 && (h - home.h as i32).abs() < 3
    });
    let kind = Kind::Genie { dock: act::dock(window, act::BROWSER), leaving: false };
    if !fits.is_some_and(|(picture, _)| play(window, kind, home, picture)) {
        cloak(window, false);
    }
}

/// Whether nothing has been drawn into a picture yet.
fn is_blank(picture: &mut Canvas) -> bool {
    let (_, h) = picture.real_size();
    let first = picture.line(h / 2)[0];
    (0..h).step_by(7).all(|y| picture.line(y).iter().step_by(5).all(|p| *p == first))
}

/// Shows a new window as soon as there is something to be seen in it.
fn appear(window: HWND, timer: usize) {
    let Some((waited, has_page)) = with(window, |known| Some((known.waits?.elapsed(), known.has_page))).flatten() else { return };
    let is_late = waited > PATIENCE;
    if !has_page && !is_late {
        return;
    }
    let mut picture = picture(window);
    if !is_late && picture.as_mut().is_some_and(is_blank) {
        picture = None;
    }
    if picture.is_none() && !is_late {
        return;
    }
    with(window, |known| known.waits = None);
    let _ = unsafe { KillTimer(Some(window), timer) };
    if !picture.is_some_and(|picture| play(window, Kind::Open, place(window), picture)) {
        cloak(window, false);
    }
}

/// Grows or shrinks a window smoothly while `change` does it at once.
fn zoom(window: HWND, change: impl FnOnce() -> LRESULT) -> LRESULT {
    let from = place(window);
    if !picture(window).is_some_and(|picture| play(window, Kind::Stretch, from, picture)) {
        return change();
    }
    // Where it goes is only known afterwards. Until then its picture holds the place.
    let result = change();
    let to = place(window);
    let aim = Job::Aim { window: window.0 as isize, to: (to != from).then_some(to) };
    let _ = stage().send(aim);
    result
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    let pass = || DefSubclassProc(window, message, w, l);
    match message {
        WM_SYSCOMMAND => {
            let is_away = IsIconic(window).as_bool();
            match (w.0 & 0xFFF0) as u32 {
                SC_MINIMIZE if !is_away => leave(window),
                SC_MAXIMIZE | SC_RESTORE if !is_away && IsWindowVisible(window).as_bool() => return zoom(window, pass),
                _ => {}
            }
        }
        WM_WINDOWPOSCHANGING => {
            let to = &*(l.0 as *const WINDOWPOS);
            let is_away = IsIconic(window).as_bool();
            if to.flags.contains(SWP_SHOWWINDOW) && with(window, |known| !std::mem::replace(&mut known.was_shown, true)) == Some(true) && !is_away {
                let off = BOOL(1);
                let _ = DwmSetWindowAttribute(window, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const _ as *const _, 4);
                // A tab that is being pulled out sticks to the mouse from the start.
                if GetKeyState(VK_LBUTTON.0 as i32) >= 0 {
                    cloak(window, true);
                    with(window, |known| known.waits = Some(Instant::now()));
                    SetTimer(Some(window), WAITS, 10, None);
                }
            }
            if to.flags.contains(SWP_HIDEWINDOW) && IsWindowVisible(window).as_bool() && !is_away {
                let last = with(window, |known| known.picture.take()).flatten().filter(|(_, since)| since.elapsed() < FRESH).map(|(picture, _)| picture);
                if let Some(picture) = last.or_else(|| picture(window)) {
                    play(window, Kind::Close, place(window), picture);
                }
            }
            let was_away = with(window, |known| std::mem::replace(&mut known.away, is_away)).unwrap_or(is_away);
            if was_away && !is_away {
                cloak(window, true);
                with(window, |known| known.returning = !turn(window, false));
            }
        }
        WM_WINDOWPOSCHANGED if !IsIconic(window).as_bool() => {
            let result = pass();
            if with(window, |known| std::mem::take(&mut known.returning)) == Some(true) {
                come_back(window);
            }
            return result;
        }
        WM_TIMER if w.0 == WAITS => {
            appear(window, w.0);
            return LRESULT(0);
        }
        WM_CLOSE if IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() => {
            let last = picture(window).map(|picture| (picture, Instant::now()));
            with(window, |known| known.picture = last);
        }
        WM_NCDESTROY => {
            KNOWN.with_borrow_mut(|all| all.remove(&(window.0 as isize)));
            let _ = RemoveWindowSubclass(window, Some(on_message), MARK);
        }
        _ => {}
    }
    pass()
}

struct Playing {
    window: HWND,
    act: Act,
    /// Holds still until it knows where to go, but not for ever.
    waits: Option<Instant>,
    /// Gives the window's last picture back to the memory only when nothing shows it any more.
    _picture: Canvas,
}

/// The thread that moves the pictures. Between two acts it sleeps.
fn run(jobs: Receiver<Job>) {
    let (mut playing, mut pace): (Vec<Playing>, _) = (Vec::new(), Pace::default());
    let mut waiting: Vec<Sender<()>> = Vec::new();
    let mut last = Instant::now();
    loop {
        let next = if playing.is_empty() { jobs.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { jobs.recv_timeout(Duration::ZERO) };
        match next {
            Ok(Job::Play { window, kind, home, picture, ready }) => {
                let window = HWND(window as *mut _);
                playing.retain(|other| other.window != window);
                match start(window, kind, home, picture) {
                    Some(act) => playing.push(act),
                    None => cloak(window, false),
                }
                let _ = ready.send(());
                last = Instant::now();
                continue;
            }
            Ok(Job::Turn { window, leave, turned }) => {
                let act = playing.iter_mut().find(|act| act.window.0 as isize == window);
                let _ = turned.send(act.is_some_and(|act| act.act.turn(leave)));
                continue;
            }
            Ok(Job::Aim { window, to }) => {
                let Some(at) = playing.iter().position(|act| act.window.0 as isize == window) else { continue };
                match to {
                    Some(to) => {
                        playing[at].act.aim(to, false);
                        playing[at].waits = None;
                    }
                    None => {
                        cloak(playing[at].window, false);
                        kit::ghost::until_shown();
                        playing.remove(at);
                    }
                }
                last = Instant::now();
                continue;
            }
            Ok(Job::Finish(over)) => {
                waiting.push(over);
                if !playing.is_empty() {
                    continue;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
        let dt = pace.steady(last.elapsed().as_secs_f32().min(0.05));
        last = Instant::now();
        playing.retain_mut(|playing| {
            if playing.waits.is_some_and(|since| since.elapsed() < FRESH) {
                return true;
            }
            let more = playing.act.step(dt);
            if (!more || playing.act.is_fading()) && !playing.act.is_leaving() {
                cloak(playing.window, false);
            }
            if !more && !playing.act.is_leaving() {
                kit::ghost::until_shown();
            }
            more
        });
        match playing.first() {
            Some(playing) => _ = pace.wait(playing.act.window()),
            None => waiting.drain(..).for_each(|over| _ = over.send(())),
        }
    }
}

fn start(window: HWND, kind: Kind, home: Rect, mut picture: Canvas) -> Option<Playing> {
    let mut act = Act::new(window, kind, home).ok()?;
    act.print(&mut picture);
    act.raise().ok()?;
    if !act.is_leaving() {
        cloak(window, true);
    }
    Some(Playing { window, act, waits: (kind == Kind::Stretch).then(Instant::now), _picture: picture })
}
