//! Win with an arrow key: halves, quarters and the next screen. Explorer does this as long as it is there.

mod drag;

pub use drag::watch;
use std::sync::Mutex;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

impl Way {
    pub const ALL: [Way; 4] = [Way::Left, Way::Right, Way::Up, Way::Down];
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    /// Wherever the user put it.
    Own,
    All,
    Gone,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

const TILES: [Place; 6] = [Place::Left, Place::Right, Place::TopLeft, Place::TopRight, Place::BottomLeft, Place::BottomRight];

/// Where a window keeps the place it had before it became a tile.
const BEFORE: PCWSTR = w!("ksuite place before");

/// Which tile a window became last, counted from 1.
const TILE: PCWSTR = w!("ksuite tile");

/// Where a window goes from its place.
fn next(now: Place, way: Way) -> Place {
    use Place::*;
    match (now, way) {
        (Own, Way::Left) | (All, Way::Left) => Left,
        (Own, Way::Right) | (All, Way::Right) => Right,
        (Own, Way::Up) => All,
        (All, Way::Up) => All,
        (All, Way::Down) => Own,
        (Own | Gone, _) => Gone,
        (Left, Way::Up) => TopLeft,
        (Left, Way::Down) => BottomLeft,
        (Right, Way::Up) => TopRight,
        (Right, Way::Down) => BottomRight,
        (Left, Way::Right) | (Right, Way::Left) => Own,
        (TopLeft | TopRight, Way::Up) => All,
        (TopLeft, Way::Down) | (BottomLeft, Way::Up) => Left,
        (TopRight, Way::Down) | (BottomRight, Way::Up) => Right,
        (BottomLeft | BottomRight, Way::Down) => Gone,
        (TopLeft, Way::Right) => TopRight,
        (TopRight, Way::Left) => TopLeft,
        (BottomLeft, Way::Right) => BottomRight,
        (BottomRight, Way::Left) => BottomLeft,
        (place, _) => place,
    }
}

fn area(place: Place, free: RECT) -> RECT {
    let (middle, half) = ((free.left + free.right) / 2, (free.top + free.bottom) / 2);
    let mut area = free;
    if matches!(place, Place::Left | Place::TopLeft | Place::BottomLeft) {
        area.right = middle;
    }
    if matches!(place, Place::Right | Place::TopRight | Place::BottomRight) {
        area.left = middle;
    }
    if matches!(place, Place::TopLeft | Place::TopRight) {
        area.bottom = half;
    }
    if matches!(place, Place::BottomLeft | Place::BottomRight) {
        area.top = half;
    }
    area
}

/// Moves the window in front. With `far` it goes to the next screen instead.
pub fn go(way: Way, far: bool) {
    unsafe {
        let window = GetForegroundWindow();
        let style = WINDOW_STYLE(GetWindowLongW(window, GWL_STYLE) as u32);
        if !IsWindowVisible(window).as_bool() || !style.contains(WS_CAPTION) || kit::sight::is_desktop_part(window) {
            return;
        }
        if far {
            return change_screen(window, way);
        }
        let can_grow = style.contains(WS_MAXIMIZEBOX) && style.contains(WS_THICKFRAME);
        let free = free_area(window);
        match next(place_of(window, free), way) {
            Place::Gone => _ = ShowWindowAsync(window, SW_MINIMIZE),
            _ if !can_grow => {}
            Place::All => _ = ShowWindowAsync(window, SW_MAXIMIZE),
            Place::Own => put_back(window),
            tile => {
                let _ = ShowWindow(window, SW_RESTORE);
                settle(window, tile, free);
            }
        }
    }
}

/// Makes a window a tile.
unsafe fn settle(window: HWND, tile: Place, free: RECT) {
    lay(window, area(tile, free));
    let number = TILES.iter().position(|other| *other == tile).unwrap_or(0) + 1;
    let _ = SetPropW(window, TILE, Some(HANDLE(number as *mut _)));
}

unsafe fn free_area(window: HWND) -> RECT {
    let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut screen);
    screen.rcWork
}

/// Ways to share a screen, each with the left, top, width and height of its parts. Tall screens turn them on their side.
pub const LAYOUTS: [&[[f32; 4]]; 6] = [
    &[[0.0, 0.0, 0.5, 1.0], [0.5, 0.0, 0.5, 1.0]],
    &[[0.0, 0.0, TWO_THIRDS, 1.0], [TWO_THIRDS, 0.0, THIRD, 1.0]],
    &[[0.0, 0.0, THIRD, 1.0], [THIRD, 0.0, THIRD, 1.0], [TWO_THIRDS, 0.0, THIRD, 1.0]],
    &[[0.0, 0.0, 0.5, 1.0], [0.5, 0.0, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5]],
    &[[0.0, 0.0, 0.5, 0.5], [0.5, 0.0, 0.5, 0.5], [0.0, 0.5, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5]],
    &[[0.0, 0.0, 0.25, 1.0], [0.25, 0.0, 0.5, 1.0], [0.75, 0.0, 0.25, 1.0]],
];
const THIRD: f32 = 1.0 / 3.0;
const TWO_THIRDS: f32 = 2.0 / 3.0;

pub fn on_its_side([x, y, w, h]: [f32; 4]) -> [f32; 4] {
    [y, x, h, w]
}

/// Whether a window can be given any size.
pub fn is_flexible(window: HWND) -> bool {
    let style = WINDOW_STYLE(unsafe { GetWindowLongW(window, GWL_STYLE) } as u32);
    style.contains(WS_CAPTION) && style.contains(WS_THICKFRAME)
}

/// Whether the screen of a window is taller than wide.
pub fn is_tall(window: HWND) -> bool {
    let free = unsafe { free_area(window) };
    free.bottom - free.top > free.right - free.left
}

fn part(free: RECT, [x, y, w, h]: [f32; 4]) -> RECT {
    let (wide, tall) = ((free.right - free.left) as f32, (free.bottom - free.top) as f32);
    let (across, down) = (|x: f32| free.left + (wide * x).round() as i32, |y: f32| free.top + (tall * y).round() as i32);
    RECT { left: across(x), top: down(y), right: across(x + w), bottom: down(y + h) }
}

/// Gives a window a part of its screen, in front of the others.
pub fn lay_into(window: HWND, share: [f32; 4]) {
    unsafe {
        let _ = ShowWindow(window, SW_RESTORE);
        lay(window, part(free_area(window), share));
        let _ = RemovePropW(window, TILE);
        let _ = SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}

/// What can be seen of a window. Around it is a border that only the mouse finds.
unsafe fn seen(window: HWND) -> RECT {
    let mut area = RECT::default();
    let _ = DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut area).cast(), size_of::<RECT>() as u32);
    area
}

unsafe fn place_of(window: HWND, free: RECT) -> Place {
    if IsZoomed(window).as_bool() {
        return Place::All;
    }
    let now = seen(window);
    let is_near = |a: RECT, b: RECT| [(a.left, b.left), (a.top, b.top), (a.right, b.right), (a.bottom, b.bottom)].iter().all(|(a, b)| (a - b).abs() <= 2);
    // Some windows don't get small enough for their tile.
    let laid = TILES.get((GetPropW(window, TILE).0 as usize).wrapping_sub(1)).copied();
    let is_there = |tile: &Place| {
        let to = area(*tile, free);
        is_near(RECT { right: to.right, bottom: to.bottom, ..now }, to)
    };
    laid.filter(is_there).or_else(|| TILES.into_iter().find(|tile| is_near(area(*tile, free), now))).unwrap_or(Place::Own)
}

/// Lays the seen part over the area, and leaves alone where the window goes back to.
unsafe fn lay(window: HWND, to: RECT) {
    let (outer, inner) = (frame(window), seen(window));
    let (x, y) = (to.left - (inner.left - outer.left), to.top - (inner.top - outer.top));
    let (right, bottom) = (to.right + outer.right - inner.right, to.bottom + outer.bottom - inner.bottom);
    let before = GetPropW(window, BEFORE);
    if before.is_invalid() {
        let _ = SetPropW(window, BEFORE, Some(packed(outer)));
    }
    let _ = SetWindowPos(window, None, x, y, right - x, bottom - y, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
}

unsafe fn frame(window: HWND) -> RECT {
    let mut area = RECT::default();
    let _ = GetWindowRect(window, &mut area);
    area
}

/// A rectangle in one handle, as every window may keep one.
fn packed(area: RECT) -> HANDLE {
    let parts = [area.left, area.top, area.right - area.left, area.bottom - area.top];
    HANDLE(parts.iter().fold(0u64, |all, part| all << 16 | *part as i16 as u16 as u64) as usize as *mut _)
}

fn unpacked(all: HANDLE) -> RECT {
    let part = |shift: u32| (all.0 as usize as u64 >> shift) as i16 as i32;
    let (left, top) = (part(48), part(32));
    RECT { left, top, right: left + part(16), bottom: top + part(0) }
}

unsafe fn put_back(window: HWND) {
    let _ = ShowWindow(window, SW_RESTORE);
    let _ = RemovePropW(window, TILE);
    if let Ok(before) = RemovePropW(window, BEFORE) {
        let RECT { left, top, right, bottom } = unpacked(before);
        let _ = SetWindowPos(window, None, left, top, right - left, bottom - top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}

/// Win+D: all windows make way for the desktop, and come back the second time.
pub fn show_desktop() {
    static AWAY: Mutex<Vec<isize>> = Mutex::new(Vec::new());
    let Ok(mut away) = AWAY.lock() else { return };
    let open: Vec<HWND> = crate::running::list().iter().map(|task| task.window).filter(|window| !unsafe { IsIconic(*window) }.as_bool()).collect();
    if open.is_empty() {
        // Some may be on another desktop by now.
        let back = away.drain(..).rev().map(|window| HWND(window as *mut _)).filter(|window| kit::sight::desktop_of(*window).is_none());
        back.for_each(|window| _ = unsafe { ShowWindowAsync(window, SW_SHOWNOACTIVATE) });
        return;
    }
    *away = open.iter().map(|window| window.0 as isize).collect();
    open.iter().for_each(|window| _ = unsafe { ShowWindowAsync(*window, SW_SHOWMINNOACTIVE) });
    if let Ok(desktop) = unsafe { FindWindowW(w!("ksuite"), w!("Desktop")) } {
        let _ = unsafe { SetForegroundWindow(desktop) };
    }
}

/// Win+Home: all windows but the one in front make way, and come back the second time.
pub fn only_the_front() {
    let (front, others): (Vec<_>, Vec<_>) = crate::running::list().into_iter().partition(crate::running::is_in_front);
    if front.is_empty() {
        return;
    }
    let is_open = |window: HWND| !unsafe { IsIconic(window) }.as_bool();
    let all_away = !others.iter().any(|task| is_open(task.window));
    let how = if all_away { SW_SHOWNOACTIVATE } else { SW_SHOWMINNOACTIVE };
    others.iter().rev().filter(|task| is_open(task.window) != all_away).for_each(|task| _ = unsafe { ShowWindowAsync(task.window, how) });
}

/// The same place on the screen next to it.
unsafe fn change_screen(window: HWND, way: Way) {
    let mut screens = kit::window::screens();
    screens.sort_by_key(|screen| (screen.left, screen.top));
    let (here, is_all, now) = (free_area(window), IsZoomed(window).as_bool(), frame(window));
    let Some(i) = screens.iter().position(|screen| here.left >= screen.left && here.left < screen.right && here.top >= screen.top && here.top < screen.bottom) else { return };
    let to = match way {
        Way::Left => i + screens.len() - 1,
        Way::Right => i + 1,
        _ => return,
    } % screens.len();
    if to == i {
        return;
    }
    let (from, to) = (screens[i], screens[to]);
    let across = (to.right - to.left) as f32 / (from.right - from.left) as f32;
    let down = (to.bottom - to.top) as f32 / (from.bottom - from.top) as f32;
    let (x, y) = (to.left + ((now.left - from.left) as f32 * across) as i32, to.top + ((now.top - from.top) as f32 * down) as i32);
    let (wide, high) = (((now.right - now.left) as f32 * across) as i32, ((now.bottom - now.top) as f32 * down) as i32);
    let _ = ShowWindow(window, SW_RESTORE);
    let _ = SetWindowPos(window, None, x, y, wide, high, SWP_NOZORDER | SWP_NOACTIVATE);
    if is_all {
        let _ = ShowWindowAsync(window, SW_MAXIMIZE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: RECT = RECT { left: 0, top: 36, right: 1920, bottom: 1080 };

    #[test]
    fn the_parts_of_a_layout_fill_the_screen() {
        for free in [RECT { left: 0, top: 36, right: 2560, bottom: 1440 }, RECT { left: -1080, top: 0, right: 0, bottom: 1919 }] {
            for layout in LAYOUTS {
                for turned in [false, true] {
                    let parts: Vec<RECT> = layout.iter().map(|share| part(free, if turned { on_its_side(*share) } else { *share })).collect();
                    let room = |r: &RECT| (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
                    assert_eq!(parts.iter().map(room).sum::<i64>(), room(&free), "{parts:?}");
                    assert!(parts.iter().all(|p| p.left >= free.left && p.top >= free.top && p.right <= free.right && p.bottom <= free.bottom), "{parts:?}");
                }
            }
        }
    }

    #[test]
    fn arrows_lead_through_all_places() {
        let walk = |from, ways: &[Way]| ways.iter().fold(from, |place, way| next(place, *way));
        assert_eq!(walk(Place::Own, &[Way::Left, Way::Up, Way::Right, Way::Down, Way::Down, Way::Left]), Place::BottomLeft);
        assert_eq!(walk(Place::Own, &[Way::Right, Way::Left]), Place::Own);
        assert_eq!(walk(Place::Own, &[Way::Up, Way::Down, Way::Down]), Place::Gone);
        assert_eq!(walk(Place::Left, &[Way::Down, Way::Down]), Place::Gone);
        assert_eq!(walk(Place::Right, &[Way::Down, Way::Down]), Place::Gone);
        assert_eq!(walk(Place::Right, &[Way::Up, Way::Up]), Place::All);
        assert_eq!(walk(Place::All, &[Way::Up]), Place::All);
    }

    #[test]
    fn tiles_cover_what_the_bar_leaves() {
        assert_eq!(area(Place::Left, FREE), RECT { right: 960, ..FREE });
        assert_eq!(area(Place::BottomRight, FREE), RECT { left: 960, top: 558, ..FREE });
        let size = |r: RECT| (r.right - r.left) * (r.bottom - r.top);
        assert_eq!(TILES[2..].iter().map(|tile| size(area(*tile, FREE))).sum::<i32>(), size(FREE));
    }

    #[test]
    fn a_place_survives_in_one_handle() {
        let place = RECT { left: -1900, top: 40, right: -700, bottom: 900 };
        assert_eq!(unpacked(packed(place)), place);
    }
}
