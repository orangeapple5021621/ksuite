//! Bars claim strips along the edges of the screens, and maximised windows get what is left.

use windows::Win32::Foundation::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, WM_USER};

/// Where the parts of a request are. The rectangle and the answer are the same in the memory that goes back.
const WINDOW: usize = 4;
const MESSAGE: usize = 8;
const EDGE: usize = 12;
pub const AREA: usize = 16;
const WHAT: usize = 40;
pub const MEMORY: usize = 48;
pub const PROCESS: usize = 56;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Bar {
    window: isize,
    message: u32,
    edge: u32,
    /// Empty until it has said where it stands.
    area: RECT,
}

#[derive(Default)]
pub struct Edges {
    bars: Vec<Bar>,
    pub screens: Vec<RECT>,
}

/// What a request comes down to.
#[derive(PartialEq, Debug, Default)]
pub struct Answer {
    pub yes: isize,
    /// Goes back to the program.
    pub area: Option<RECT>,
    /// The strips are others now.
    pub is_moved: bool,
}

pub fn number(bytes: &[u8], at: usize) -> u32 {
    bytes.get(at..at + 4).map_or(0, |part| u32::from_le_bytes(part.try_into().unwrap()))
}

fn area_of(bytes: &[u8]) -> RECT {
    let [left, top, right, bottom] = [0, 4, 8, 12].map(|by| number(bytes, AREA + by) as i32);
    RECT { left, top, right, bottom }
}

fn is_empty(area: RECT) -> bool {
    area.right <= area.left || area.bottom <= area.top
}

fn meet(a: RECT, b: RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Takes a strip that lies along an edge off an area.
fn without(mut area: RECT, edge: u32, strip: RECT) -> RECT {
    match edge {
        ABE_LEFT => area.left = area.left.max(strip.right),
        ABE_TOP => area.top = area.top.max(strip.bottom),
        ABE_RIGHT => area.right = area.right.min(strip.left),
        _ => area.bottom = area.bottom.min(strip.top),
    }
    area
}

impl Edges {
    pub fn asked(&mut self, bytes: &[u8]) -> Answer {
        let (window, edge) = (number(bytes, WINDOW) as i32 as isize, number(bytes, EDGE));
        let known = self.bars.iter().position(|bar| bar.window == window);
        let yes = |yes: bool| Answer { yes: yes as isize, ..Default::default() };
        if window == 0 || bytes.len() < PROCESS + 4 {
            return yes(false);
        }
        match number(bytes, WHAT) {
            ABM_NEW if known.is_none() => {
                self.bars.push(Bar { window, message: number(bytes, MESSAGE), edge: ABE_BOTTOM, area: RECT::default() });
                yes(true)
            }
            ABM_REMOVE => {
                let bar = known.map(|i| self.bars.remove(i));
                Answer { yes: 1, area: None, is_moved: bar.is_some_and(|bar| !is_empty(bar.area)) }
            }
            what @ (ABM_QUERYPOS | ABM_SETPOS) => {
                let Some(i) = known else { return yes(false) };
                let area = self.fit(i, edge, area_of(bytes));
                let is_moved = what == ABM_SETPOS && (self.bars[i].edge, self.bars[i].area) != (edge, area);
                if is_moved {
                    (self.bars[i].edge, self.bars[i].area) = (edge, area);
                }
                Answer { yes: 1, area: Some(area), is_moved }
            }
            ABM_GETTASKBARPOS => {
                let first = self.bars.iter().find(|bar| !is_empty(bar.area));
                Answer { yes: first.is_some() as isize, area: first.map(|bar| bar.area), is_moved: false }
            }
            ABM_ACTIVATE | ABM_WINDOWPOSCHANGED | ABM_SETAUTOHIDEBAR | ABM_SETAUTOHIDEBAREX => yes(true),
            _ => yes(false),
        }
    }

    /// Moves a strip clear of those that were there first.
    fn fit(&self, own: usize, edge: u32, wanted: RECT) -> RECT {
        let taken = self.bars[..own].iter().filter(|bar| bar.edge == edge && meet(bar.area, wanted)).map(|bar| bar.area);
        taken.fold(wanted, |mut area, strip| {
            let (wide, high) = (area.right - area.left, area.bottom - area.top);
            match edge {
                ABE_LEFT => (area.left, area.right) = (strip.right, strip.right + wide),
                ABE_TOP => (area.top, area.bottom) = (strip.bottom, strip.bottom + high),
                ABE_RIGHT => (area.left, area.right) = (strip.left - wide, strip.left),
                _ => (area.top, area.bottom) = (strip.top - high, strip.top),
            }
            area
        })
    }

    /// What every screen has left for windows.
    pub fn free(&self) -> Vec<RECT> {
        let left = |screen: &RECT| {
            let own = self.bars.iter().filter(|bar| !is_empty(bar.area) && meet(bar.area, *screen));
            own.fold(*screen, |area, bar| without(area, bar.edge, bar.area))
        };
        self.screens.iter().map(left).collect()
    }

    /// The windows of the bars and what they want to be told with, except the one that moved.
    pub fn others(&self, except: isize) -> Vec<(HWND, u32)> {
        let wants = |bar: &&Bar| bar.window != except && bar.message >= WM_USER;
        self.bars.iter().filter(wants).map(|bar| (HWND(bar.window as *mut _), bar.message)).collect()
    }

    /// The bars on a screen.
    pub fn on(&self, screen: RECT) -> Vec<(HWND, u32)> {
        let there: Vec<isize> = self.bars.iter().filter(|bar| meet(bar.area, screen)).map(|bar| bar.window).collect();
        self.others(0).into_iter().filter(|(window, _)| there.contains(&(window.0 as isize))).collect()
    }

    /// Forgets bars whose program ended. Returns whether that made room.
    pub fn tidy(&mut self) -> bool {
        let before = self.free();
        self.bars.retain(|bar| unsafe { IsWindow(Some(HWND(bar.window as *mut _))) }.as_bool());
        before != self.free()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
    const SECOND: RECT = RECT { left: 1920, top: 0, right: 3200, bottom: 1024 };

    fn ask(edges: &mut Edges, window: u32, what: u32, edge: u32, area: [i32; 4]) -> Answer {
        let mut bytes = vec![0u8; 64];
        let numbers = [(WINDOW, window), (MESSAGE, WM_USER + window), (EDGE, edge), (WHAT, what)];
        let area = area.iter().enumerate().map(|(i, side)| (AREA + i * 4, *side as u32));
        numbers.into_iter().chain(area).for_each(|(at, number)| bytes[at..at + 4].copy_from_slice(&number.to_le_bytes()));
        edges.asked(&bytes)
    }

    fn rect([left, top, right, bottom]: [i32; 4]) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn bars_stand_one_below_the_other() {
        let mut edges = Edges { screens: vec![SCREEN, SECOND], ..Default::default() };
        assert_eq!(ask(&mut edges, 1, ABM_NEW, 0, [0; 4]).yes, 1);
        assert_eq!(ask(&mut edges, 1, ABM_NEW, 0, [0; 4]).yes, 0, "nobody is there twice");
        assert!(ask(&mut edges, 1, ABM_SETPOS, ABE_TOP, [0, 0, 1920, 36]).is_moved);
        assert!(!ask(&mut edges, 1, ABM_SETPOS, ABE_TOP, [0, 0, 1920, 36]).is_moved);
        ask(&mut edges, 2, ABM_NEW, 0, [0; 4]);
        assert_eq!(ask(&mut edges, 2, ABM_QUERYPOS, ABE_TOP, [0, 0, 1920, 20]).area, Some(rect([0, 36, 1920, 56])));
        assert_eq!(edges.free(), [rect([0, 36, 1920, 1080]), SECOND], "asking claims nothing yet");
        ask(&mut edges, 2, ABM_SETPOS, ABE_TOP, [0, 0, 1920, 20]);
        ask(&mut edges, 3, ABM_NEW, 0, [0; 4]);
        ask(&mut edges, 3, ABM_SETPOS, ABE_RIGHT, [3100, 0, 3200, 1024]);
        assert_eq!(edges.free(), [rect([0, 56, 1920, 1080]), rect([1920, 0, 3100, 1024])]);
        assert_eq!((edges.others(2).len(), edges.on(SECOND).len()), (2, 1));
        assert!(ask(&mut edges, 1, ABM_REMOVE, 0, [0; 4]).is_moved);
        assert_eq!(edges.free()[0], rect([0, 56, 1920, 1080]), "the second one stays until it asks again");
    }

    #[test]
    fn whoever_never_came_gets_a_no() {
        let mut edges = Edges::default();
        assert_eq!(ask(&mut edges, 1, ABM_SETPOS, ABE_TOP, [0, 0, 9, 9]), Answer::default());
        assert_eq!(edges.asked(&[]), Answer::default());
        assert_eq!(ask(&mut edges, 1, ABM_GETTASKBARPOS, 0, [0; 4]).yes, 0);
    }
}
