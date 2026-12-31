//! A window dragged to an edge of the screen gets that half, to a corner that quarter, and to the top all of it.
//! Explorer does this as long as it is there.

use super::*;
use crate::overview::pane::Pane;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};

const EVERY: u32 = 12;
/// How close to an edge the mouse has to be, in pixels.
const REACH: i32 = 3;
/// Between two screens there is nothing that would stop the mouse, so it has to rest there for a moment.
const REST: Duration = Duration::from_millis(140);
const BETWEEN: i32 = 12;
/// This part of an edge, at both of its ends, belongs to the corner.
const CORNER: f32 = 0.14;

struct Drag {
    window: HWND,
    timer: usize,
    /// Where the window was, and the mouse.
    began: RECT,
    from: POINT,
    was_zoomed: bool,
    was_tile: bool,
    /// It gets another size and is not moved at all.
    is_sizing: bool,
    /// The last place it could go to, and since when.
    near: Option<(Place, Instant)>,
    target: Option<Place>,
    pane: Option<Pane>,
}

thread_local! {
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
}

pub fn watch() {
    unsafe { SetWinEventHook(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT) };
}

/// Whether the user wants this at all.
fn is_wanted() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETWINARRANGING, 0, Some((&raw mut on).cast()), Default::default()) };
    on.as_bool()
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    if event == EVENT_SYSTEM_MOVESIZESTART {
        begin(window);
    } else if let Some(drag) = DRAG.take() {
        let _ = KillTimer(None, drag.timer);
        drag.end();
    }
}

fn mouse() -> POINT {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

unsafe fn begin(window: HWND) {
    if !is_flexible(window) || !is_wanted() {
        return;
    }
    let was_tile = !GetPropW(window, BEFORE).is_invalid() && !IsZoomed(window).as_bool();
    let timer = SetTimer(None, 0, EVERY, Some(on_time));
    let began = frame(window);
    DRAG.set(Some(Drag { window, timer, began, from: mouse(), was_zoomed: IsZoomed(window).as_bool(), was_tile, is_sizing: false, near: None, target: None, pane: None }));
}

unsafe extern "system" fn on_time(_: HWND, _: u32, _: usize, _: u32) {
    DRAG.with(|drag| if let Some(drag) = drag.try_borrow_mut().ok().as_mut().and_then(|drag| drag.as_mut()) {
        drag.look();
    });
}

fn size(area: RECT) -> (i32, i32) {
    (area.right - area.left, area.bottom - area.top)
}

impl Drag {
    fn look(&mut self) {
        let now = unsafe { frame(self.window) };
        if self.was_zoomed && !unsafe { IsZoomed(self.window) }.as_bool() {
            // Windows gave it back the size that it had before.
            (self.was_zoomed, self.began) = (false, now);
        }
        self.is_sizing |= size(now) != size(self.began);
        if self.is_sizing {
            return self.aim(None);
        }
        let at = mouse();
        let has_moved = (at.x - self.from.x).abs().max((at.y - self.from.y).abs()) > 12;
        let (screen, free) = screen_at(at);
        let place = has_moved.then(|| place_at(at, screen, free, &kit::window::screens())).flatten();
        // With Ctrl it can be put anywhere.
        let place = place.filter(|_| unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } >= 0);
        match (place, self.near) {
            (Some((place, _)), Some((before, since))) if place == before => {
                if since.elapsed() >= REST {
                    self.aim(Some(place));
                }
            }
            (Some((place, is_between)), _) => {
                self.near = Some((place, Instant::now()));
                self.aim(Some(place).filter(|_| !is_between));
            }
            (None, _) => {
                self.near = None;
                self.aim(None);
            }
        }
    }

    /// Shows where the window would go.
    fn aim(&mut self, place: Option<Place>) {
        if place == self.target {
            return;
        }
        self.target = place;
        match place {
            Some(place) => {
                let (_, free) = screen_at(mouse());
                let from = unsafe { seen(self.window) };
                if self.pane.as_ref().is_none_or(|pane| !pane.is_on(free)) {
                    self.pane = Pane::new(free, self.window);
                }
                if let Some(pane) = &mut self.pane {
                    pane.show(from, target(place, free));
                }
            }
            None => self.pane.iter_mut().for_each(Pane::hide),
        }
    }

    fn end(self) {
        let now = unsafe { frame(self.window) };
        // Esc puts it back.
        if self.is_sizing || now == self.began {
            return;
        }
        match self.target {
            Some(place) => unsafe {
                let (_, free) = screen_at(mouse());
                if GetPropW(self.window, BEFORE).is_invalid() {
                    let _ = SetPropW(self.window, BEFORE, Some(packed(self.began)));
                }
                if place == Place::All {
                    return grow(self.window, self.began);
                }
                settle(self.window, place, free);
                offer_the_rest(self.window, place, free);
            },
            None if self.was_tile => unsafe { shrink(self.window, now, mouse()) },
            None => {}
        }
    }
}

fn target(place: Place, free: RECT) -> RECT {
    if place == Place::All { free } else { area(place, free) }
}

/// Fills the screen, and remembers the place from before the drag for later.
unsafe fn grow(window: HWND, before: RECT) {
    let before = RemovePropW(window, BEFORE).map_or(before, unpacked);
    let (_, free) = screen_at(mouse());
    let mut whole = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    if GetWindowPlacement(window, &mut whole).is_ok() {
        // Windows measures this from the corner of the free part of the main screen.
        let mut main = RECT::default();
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut main).cast()), Default::default());
        let (wide, tall) = size(before);
        let (x, y) = (before.left.clamp(free.left, (free.right - wide).max(free.left)), before.top.clamp(free.top, (free.bottom - tall).max(free.top)));
        whole.rcNormalPosition = RECT { left: x - main.left, top: y - main.top, right: x - main.left + wide, bottom: y - main.top + tall };
        whole.showCmd = SW_SHOWMAXIMIZED.0 as u32;
        whole.flags = WPF_ASYNCWINDOWPLACEMENT;
        let _ = SetWindowPlacement(window, &whole);
    }
}

/// A tile that was dragged away has its own size again, with the mouse still on its title.
unsafe fn shrink(window: HWND, now: RECT, at: POINT) {
    let _ = RemovePropW(window, TILE);
    let Ok(before) = RemovePropW(window, BEFORE) else { return };
    let ((wide, tall), (now_wide, _)) = (size(unpacked(before)), size(now));
    let part = ((at.x - now.left) as f32 / now_wide.max(1) as f32).clamp(0.05, 0.95);
    let x = at.x - (wide as f32 * part) as i32;
    let _ = SetWindowPos(window, None, x, now.top, wide, tall, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
}

/// Next to a half there is room for one more.
fn offer_the_rest(window: HWND, place: Place, free: RECT) {
    let rest = match place {
        Place::Left => Place::Right,
        Place::Right => Place::Left,
        _ => return,
    };
    let advanced = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    if kit::registry::number(kit::registry::USER, advanced, "SnapAssist") == Some(0) {
        return;
    }
    let others: Vec<crate::running::Task> = crate::running::list().into_iter().filter(|task| task.window != window && is_flexible(task.window)).collect();
    let is_taken = others.iter().any(|task| unsafe { !IsIconic(task.window).as_bool() && place_of(task.window, free) == rest });
    if !is_taken {
        crate::overview::offer(others, area(rest, free), move |window| unsafe {
            let _ = ShowWindow(window, SW_RESTORE);
            settle(window, rest, free);
        });
    }
}

/// The screen under a point, and what of it is free for windows.
fn screen_at(at: POINT) -> (RECT, RECT) {
    let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut screen) };
    (screen.rcMonitor, screen.rcWork)
}

/// Where a window would go if it were let go of here, and whether that edge lies between two screens.
fn place_at(at: POINT, screen: RECT, free: RECT, screens: &[RECT]) -> Option<(Place, bool)> {
    let is_on = |x: i32, y: i32| screens.iter().any(|other| x >= other.left && x < other.right && y >= other.top && y < other.bottom);
    let tall = screen.bottom - screen.top;
    let corner = (tall as f32 * CORNER) as i32;
    // With a bar at the top, half of it is close enough.
    let above = REACH.max((free.top - screen.top) / 2);
    let (is_high, is_low) = (at.y < screen.top + corner, at.y >= screen.bottom - corner);
    let near = |far: i32, is_between: bool| far < if is_between { BETWEEN } else { REACH };
    let sides = [
        (at.x - screen.left, is_on(screen.left - 1, at.y), [Place::TopLeft, Place::Left, Place::BottomLeft]),
        (screen.right - 1 - at.x, is_on(screen.right, at.y), [Place::TopRight, Place::Right, Place::BottomRight]),
    ];
    let side = sides.into_iter().find(|(far, is_between, _)| near(*far, *is_between));
    let is_between = is_on(at.x, screen.top - 1);
    match side {
        Some((_, is_between, [high, middle, low])) => Some((if is_high { high } else if is_low { low } else { middle }, is_between)),
        None if at.y - screen.top < above => Some((Place::All, is_between)),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: RECT = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
    const RIGHT: RECT = RECT { left: 2560, top: 0, right: 4480, bottom: 1080 };
    const FREE: RECT = RECT { top: 36, ..LEFT };

    fn at(x: i32, y: i32) -> Option<(Place, bool)> {
        place_at(POINT { x, y }, LEFT, FREE, &[LEFT, RIGHT])
    }

    #[test]
    fn edges_and_corners_have_their_places() {
        assert_eq!(at(0, 700), Some((Place::Left, false)));
        assert_eq!(at(0, 10), Some((Place::TopLeft, false)));
        assert_eq!(at(1, 1439), Some((Place::BottomLeft, false)));
        assert_eq!(at(1200, 0), Some((Place::All, false)));
        assert_eq!(at(1200, 17), Some((Place::All, false)), "half of the bar is enough");
        assert_eq!(at(1200, 30), None);
        assert_eq!(at(1200, 1439), None, "nothing happens at the bottom");
        assert_eq!(at(40, 700), None);
    }

    #[test]
    fn between_two_screens_it_has_to_be_meant() {
        assert_eq!(at(2550, 700), Some((Place::Right, true)));
        assert_eq!(at(2555, 1300), None, "no other screen there, so it needs the very edge");
        assert_eq!(at(2559, 1300), Some((Place::BottomRight, false)));
    }
}
