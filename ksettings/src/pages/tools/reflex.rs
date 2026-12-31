//! Measures how often the mouse reports, and how long the processor leaves a program waiting.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const MOVING: Duration = Duration::from_secs(4);
const WAITING: Duration = Duration::from_secs(5);
/// How often mice can report, a second.
const RATES: [u32; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];
/// The time in which reports are counted.
const WINDOW: Duration = Duration::from_millis(50);
/// Shorter pauses are the processor's own work.
const PAUSE: Duration = Duration::from_micros(100);

#[derive(Clone, Copy, Default)]
pub struct State {
    /// What is being measured right now.
    pub busy: Option<&'static str>,
    /// Reports a second. Zero if the mouse did not move.
    pub mouse: Option<u32>,
    pub pauses: Option<Pauses>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pauses {
    /// In millionths of a second.
    pub longest: u32,
    /// How many took longer than half a thousandth.
    pub many: u32,
}

static STATE: Mutex<State> = Mutex::new(State { busy: None, mouse: None, pauses: None });

pub fn state() -> State {
    *STATE.lock().unwrap()
}

fn start(what: &'static str, measure: impl FnOnce(&mut State) + Send + 'static) {
    let mut state = STATE.lock().unwrap();
    if state.busy.replace(what).is_none() {
        std::thread::spawn(move || {
            let mut found = self::state();
            measure(&mut found);
            found.busy = None;
            *STATE.lock().unwrap() = found;
        });
    }
}

pub fn measure_mouse() {
    start("Move the mouse in quick circles", |state| state.mouse = Some(reports().map_or(0, |times| rate(&times))));
}

pub fn measure_pauses() {
    start("Watching the processor", |state| state.pauses = Some(pauses(WAITING)));
}

/// When each report of a mouse came.
fn reports() -> windows::core::Result<Vec<Instant>> {
    let mut times = Vec::new();
    unsafe {
        let window = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)?;
        let listen = |how, window| {
            let mouse = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: how, hwndTarget: window };
            RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32)
        };
        // Programs in the background hear only every eighth report or so, but this one is in front.
        let heard = listen(RIDEV_INPUTSINK, window);
        let end = Instant::now() + MOVING;
        while heard.is_ok() && Instant::now() < end {
            MsgWaitForMultipleObjectsEx(None, 50, QS_RAWINPUT, MWMO_INPUTAVAILABLE);
            let mut message = MSG::default();
            while PeekMessageW(&mut message, Some(window), WM_INPUT, WM_INPUT, PM_REMOVE).as_bool() {
                times.push(Instant::now());
                DefWindowProcW(window, message.message, message.wParam, message.lParam);
            }
        }
        let _ = listen(RIDEV_REMOVE, HWND::default());
        DestroyWindow(window)?;
        heard?;
    }
    Ok(times)
}

/// A slow hand makes a mouse report less, and a PC that was busy hands out what has waited all at once. So neither the
/// average counts nor the busiest moment, but what a fifth of the moving time reached.
fn rate(times: &[Instant]) -> u32 {
    let Some(first) = times.first() else { return 0 };
    let mut moments: Vec<u32> = Vec::new();
    for time in times {
        let at = ((*time - *first).as_millis() / WINDOW.as_millis()) as usize;
        moments.resize(moments.len().max(at + 1), 0);
        moments[at] += 1;
    }
    moments.retain(|count| *count > 0);
    moments.sort_unstable();
    let most = moments[moments.len() * 4 / 5];
    if times.len() < 20 || most < 3 {
        return 0;
    }
    let found = (most as f64 / WINDOW.as_secs_f64()) as u32;
    RATES.into_iter().min_by_key(|rate| ((*rate as f64).log2() - (found as f64).log2()).abs().to_bits()).unwrap_or(found)
}

/// Looks at the clock without a break. Whenever it jumps, something else had the processor: a driver, most of the time.
fn pauses(time: Duration) -> Pauses {
    unsafe {
        let own = GetCurrentThread();
        // Drivers do most of their work on the first core.
        SetThreadAffinityMask(own, 1);
        let _ = SetThreadPriority(own, THREAD_PRIORITY_TIME_CRITICAL);
    }
    let begin = Instant::now();
    let (mut last, mut found) = (begin, Pauses { longest: 0, many: 0 });
    while last - begin < time {
        let now = Instant::now();
        let gap = now - last;
        if gap > PAUSE {
            found.longest = found.longest.max(gap.as_micros() as u32);
            found.many += (gap > Duration::from_micros(500)) as u32;
        }
        last = now;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mouse_is_told_by_its_better_moments() {
        let start = Instant::now();
        let every = |micros: u64, count: u64| (0..count).map(|i| start + Duration::from_micros(i * micros)).collect::<Vec<_>>();
        assert_eq!([(8000, 100), (2000, 400), (1000, 900), (125, 4000)].map(|(micros, count)| rate(&every(micros, count))), [125, 500, 1000, 8000]);
        // Slow for most of the time, and a few reports lost.
        let mut hand = every(1080, 950);
        hand.extend((0..90).map(|i| start + Duration::from_millis(1100 + i * 30)));
        assert_eq!(rate(&hand), 1000);
        // Every half second the PC stops for a while, and then everything comes at once.
        let late = |i: u64| if i * 4 % 500 < 60 { i * 4 / 500 * 500 + 60 } else { i * 4 };
        assert_eq!(rate(&(0..1000).map(|i| start + Duration::from_millis(late(i))).collect::<Vec<_>>()), 250);
        assert_eq!((rate(&[]), rate(&every(60_000, 3))), (0, 0));
    }

    #[test]
    fn a_short_look_ends_in_time() {
        let start = Instant::now();
        let found = pauses(Duration::from_millis(100));
        assert!(start.elapsed() < Duration::from_secs(3) && found.many <= 200, "{found:?}");
    }
}
