//! Several desktops, each with windows of its own. Explorer has them while it is there; without it they are ours.
//!
//! What belongs to another desktop is hidden and carries that one's number, so every window can be found again even
//! if the bar has ended in between.

use crate::overview::slide;
use crate::{keys, running};
use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// More than this many would not fit into the overview of a small screen.
pub const MOST: usize = 10;
/// On the guardian's window, which outlives the bar: how many there are, and which one is shown.
const STATE: PCWSTR = w!("ksuite spaces");

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Left,
    Right,
    /// To the next one, together with the window in front.
    TakeLeft,
    TakeRight,
    New,
    Close,
}

impl Step {
    pub const ALL: [Step; 6] = [Step::Left, Step::Right, Step::TakeLeft, Step::TakeRight, Step::New, Step::Close];
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spaces {
    pub count: usize,
    pub now: usize,
}

impl Spaces {
    const ONE: Self = Self { count: 1, now: 0 };

    fn beside(self, right: bool) -> Option<usize> {
        if right { Some(self.now + 1).filter(|to| *to < self.count) } else { self.now.checked_sub(1) }
    }

    /// Which number a desktop has once another is gone. That one's own windows go to its left, or from the first to the next.
    fn renumbered(gone: usize, one: usize) -> usize {
        if one >= gone { one.saturating_sub(1) } else { one }
    }

    fn without(self, gone: usize) -> Self {
        Self { count: self.count - 1, now: Self::renumbered(gone, self.now) }
    }

    fn packed(self) -> usize {
        self.count << 8 | self.now
    }

    fn unpacked(state: usize) -> Self {
        let count = (state >> 8).clamp(1, MOST);
        Self { count, now: (state & 255).min(count - 1) }
    }
}

thread_local! {
    static SPACES: Cell<Spaces> = const { Cell::new(Spaces::ONE) };
}

pub fn all() -> Spaces {
    SPACES.get()
}

fn set(spaces: Spaces) {
    SPACES.set(spaces);
    if let Some(guardian) = crate::host::guardian() {
        let _ = unsafe { SetPropW(guardian, STATE, Some(HANDLE(spaces.packed() as *mut _))) };
    }
}

/// Goes on where the bar was before it started again.
pub fn start() {
    let Some(guardian) = crate::host::guardian() else { return free() };
    let kept = Spaces::unpacked(unsafe { GetPropW(guardian, STATE) }.0 as usize);
    let most = hidden().iter().map(|(_, home)| home + 1).max().unwrap_or(1);
    set(Spaces { count: kept.count.max(most).min(MOST), ..kept });
    bring(&of(kept.now));
}

/// Every window that is on another desktop, and on which.
pub fn hidden() -> Vec<(HWND, usize)> {
    kit::sight::windows().into_iter().filter_map(|window| Some((window, kit::sight::desktop_of(window)?))).collect()
}

fn of(space: usize) -> Vec<HWND> {
    hidden().into_iter().filter(|(_, home)| *home == space).map(|(window, _)| window).collect()
}

/// A window with its dialogs and whatever else hangs on it.
fn family(windows: &[HWND]) -> Vec<HWND> {
    let owners: Vec<HWND> = windows.iter().map(|window| running::owner(*window)).collect();
    let is_here = |window: HWND| unsafe { IsWindowVisible(window) }.as_bool() && kit::sight::desktop_of(window).is_none();
    let belongs = |window: &HWND| is_here(*window) && owners.contains(&running::owner(*window));
    kit::sight::windows().into_iter().filter(belongs).collect()
}

/// The windows on this desktop, the one in front first.
pub fn here() -> Vec<HWND> {
    let windows: Vec<HWND> = running::list().iter().filter(|task| task.is_open()).map(|task| task.window).collect();
    family(&windows)
}

/// Shows windows again as they were, minimised or not. One that hangs is not waited for.
fn bring(windows: &[HWND]) {
    const PATIENCE: Duration = Duration::from_millis(120);
    for window in windows {
        kit::sight::set_desktop(*window, None);
        let _ = unsafe { ShowWindowAsync(*window, SW_SHOWNA) };
    }
    let since = Instant::now();
    while since.elapsed() < PATIENCE && !windows.iter().all(|window| unsafe { IsWindowVisible(*window) }.as_bool()) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A window that runs as administrator can't be marked by us and then stays where everybody sees it.
pub fn put_away(windows: &[HWND], space: usize) {
    for window in windows {
        if kit::sight::set_desktop(*window, Some(space)) {
            let _ = unsafe { ShowWindowAsync(*window, SW_HIDE) };
        }
    }
}

/// Gives the keyboard to the window that had it last on this desktop.
fn wake(windows: &[HWND]) {
    let open: Vec<HWND> = windows.iter().copied().filter(|window| !unsafe { IsIconic(*window) }.as_bool()).collect();
    match running::last_used(&open) {
        Some(window) => kit::window::switch_to(window),
        None => _ = unsafe { FindWindowW(w!("ksuite"), w!("Desktop")).map(|desktop| SetForegroundWindow(desktop)) },
    }
}

pub fn step(step: Step) {
    if !keys::is_alone() {
        return;
    }
    crate::overview::leave();
    let spaces = all();
    match step {
        Step::Left | Step::Right => {
            if let Some(to) = spaces.beside(step == Step::Right) {
                go(to);
            }
        }
        Step::TakeLeft | Step::TakeRight => {
            let front = unsafe { GetForegroundWindow() };
            let to = if step == Step::TakeRight && spaces.now + 1 == spaces.count { add() } else { spaces.beside(step == Step::TakeRight) };
            if let Some(to) = to.filter(|_| running::list().iter().any(|task| running::owner(task.window) == running::owner(front))) {
                go_with(to, &family(&[front]));
            }
        }
        Step::New => {
            if let Some(to) = add() {
                go(to);
            }
        }
        Step::Close => close(spaces.now),
    }
}

/// One more at the end, unless there are too many already.
pub fn add() -> Option<usize> {
    let spaces = all();
    (spaces.count < MOST).then(|| {
        set(Spaces { count: spaces.count + 1, ..spaces });
        spaces.count
    })
}

pub fn go(to: usize) {
    go_with(to, &[]);
}

/// Shows another desktop. `along` are windows that stay in sight.
fn go_with(to: usize, along: &[HWND]) {
    slide::end();
    let spaces = all();
    if to == spaces.now || to >= spaces.count {
        return;
    }
    let leaving: Vec<HWND> = here().into_iter().filter(|window| !along.contains(window)).collect();
    let coming = of(to);
    let slide = slide::begin(&leaving, to > spaces.now, &name(to));
    set(Spaces { now: to, ..spaces });
    bring(&coming);
    match along.first() {
        Some(_) => wake(along),
        None => wake(&coming),
    }
    match slide {
        Some(slide) => slide.run(leaving, spaces.now, &coming),
        None => put_away(&leaving, spaces.now),
    }
}

/// Shows another desktop at once, for when there is something in front of it all that goes by itself.
pub fn change(to: usize) {
    slide::end();
    let spaces = all();
    if to < spaces.count && to != spaces.now {
        let leaving = here();
        let coming = of(to);
        set(Spaces { now: to, ..spaces });
        bring(&coming);
        wake(&coming);
        put_away(&leaving, spaces.now);
    }
}

/// Moves a window to another desktop, and stays on this one.
pub fn send(window: HWND, to: usize) {
    if to != all().now && to < all().count {
        let was_in_front = running::owner(unsafe { GetForegroundWindow() }) == running::owner(window);
        put_away(&family(&[window]), to);
        if was_in_front {
            wake(&here());
        }
    }
}

/// Its windows go to the desktop beside it.
pub fn close(gone: usize) {
    slide::end();
    let spaces = all();
    if spaces.count < 2 || gone >= spaces.count {
        return;
    }
    let hidden = hidden();
    let left = spaces.without(gone);
    set(left);
    let mut coming = Vec::new();
    for (window, home) in hidden {
        match Spaces::renumbered(gone, home) {
            home if home == left.now => coming.push(window),
            home => _ = kit::sight::set_desktop(window, Some(home)),
        }
    }
    let here = here();
    bring(&coming);
    if here.is_empty() {
        wake(&coming);
    }
    if gone == spaces.now {
        slide::say(&name(left.now));
    }
}

pub fn name(space: usize) -> String {
    format!("Desktop {}", space + 1)
}

/// A window on another desktop got the keyboard, as when a link opens in a browser there: go and see.
pub fn came_forward(window: HWND) {
    if let Some(home) = kit::sight::desktop_of(window).filter(|_| keys::is_alone()) {
        crate::overview::leave();
        go(home);
    }
}

/// A program showed a window by itself that is on another desktop. From then on it is on this one.
pub fn appeared(window: HWND) {
    if kit::sight::desktop_of(window).is_some() {
        let owner = running::owner(window);
        let family: Vec<HWND> = hidden().into_iter().map(|(window, _)| window).filter(|window| running::owner(*window) == owner).collect();
        bring(&family);
    }
}

/// Puts everything onto one desktop again, for when nobody is left who knows of others.
pub fn free() {
    let windows: Vec<HWND> = hidden().into_iter().map(|(window, _)| window).collect();
    bring(&windows);
    set(Spaces::ONE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_close_the_gap() {
        let four = Spaces { count: 4, now: 2 };
        assert_eq!((0..4).map(|one| Spaces::renumbered(1, one)).collect::<Vec<_>>(), [0, 0, 1, 2]);
        assert_eq!((0..4).map(|one| Spaces::renumbered(0, one)).collect::<Vec<_>>(), [0, 0, 1, 2]);
        assert_eq!((0..4).map(|one| Spaces::renumbered(3, one)).collect::<Vec<_>>(), [0, 1, 2, 2]);
        assert_eq!(four.without(0), Spaces { count: 3, now: 1 });
        assert_eq!(four.without(2), Spaces { count: 3, now: 1 });
        assert_eq!(four.without(3), Spaces { count: 3, now: 2 });
        assert_eq!(Spaces { count: 2, now: 0 }.without(0), Spaces::ONE);
    }

    #[test]
    fn there_is_an_end_on_both_sides() {
        let two = Spaces { count: 2, now: 1 };
        assert_eq!((two.beside(false), two.beside(true)), (Some(0), None));
        assert_eq!((Spaces::ONE.beside(false), Spaces::ONE.beside(true)), (None, None));
    }

    #[test]
    fn the_guardian_remembers_them() {
        for spaces in [Spaces::ONE, Spaces { count: 10, now: 9 }, Spaces { count: 3, now: 0 }] {
            assert_eq!(Spaces::unpacked(spaces.packed()), spaces);
        }
        assert_eq!(Spaces::unpacked(0), Spaces::ONE, "nothing was written yet");
        assert_eq!(Spaces::unpacked(0xFFFF), Spaces { count: MOST, now: MOST - 1 });
    }
}
