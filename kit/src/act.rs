//! How a window comes and goes: it swells open, is sucked into the bar, and grows smoothly to full size.

use crate::canvas::{Canvas, Rect};
use crate::ghost::{until_shown, Line, Paper, Stage, MARGIN};
use crate::motion::Spring;
use crate::window::{key_down, monitor_area};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Buttons of the bar that windows are minimised into. The bar writes down where they are.
pub const HOME: PCWSTR = w!("ksuite home");
pub const CPU: PCWSTR = w!("ksuite cpu");
pub const BROWSER: PCWSTR = w!("ksuite browser");

const CLOSING: f32 = 0.15;
const LEAVING: f32 = 0.44;
const RETURNING: f32 = 0.40;
const FADING: f32 = 0.10;
/// A stretched picture this near to its place gives way to the window.
const NEARLY: f32 = 24.0;
/// Strips the genie is made of; more are not visible.
const STRIPS: usize = 48;
const ROUND: f32 = 8.0;
const SHADOW: f32 = 0.30;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Open,
    Close,
    /// Into the bar while `leaving`, otherwise out of it.
    Genie { dock: Rect, leaving: bool },
    /// To another size. The window is drawn anew at every size in between.
    Zoom,
    /// To the size given with `aim`, for windows that somebody else draws: their last picture is
    /// stretched, and fades once it is there.
    Stretch,
}

pub struct Act {
    pub kind: Kind,
    stage: Option<Stage>,
    paper: Paper,
    /// Where the window is when nothing moves.
    home: Rect,
    screen: Rect,
    /// How far along it is: 0 to 1 for the genie, seconds for closing.
    at: f32,
    grow: Spring,
    edges: [Spring; 4],
    round: Spring,
}

impl Act {
    pub fn new(window: HWND, kind: Kind, home: Rect) -> Result<Self> {
        let at = if matches!(kind, Kind::Genie { leaving: false, .. }) { 1.0 } else { 0.0 };
        let edges = [home.x, home.y, home.right(), home.bottom()].map(Spring::at);
        let screen = monitor_area(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }, false);
        let round = Spring::at(!unsafe { IsZoomed(window) }.as_bool() as u8 as f32);
        Ok(Self { kind, stage: None, paper: Paper::new(window)?, home, screen, at, grow: Spring { x: 0.0, v: 0.0, to: 1.0 }, edges, round })
    }

    /// The size to draw the window at while it isn't its own.
    pub fn size(&self) -> Option<(i32, i32)> {
        let r = match self.kind {
            Kind::Zoom => self.now(),
            Kind::Genie { leaving: true, .. } => self.home,
            _ => return None,
        };
        Some((r.w as i32, r.h as i32))
    }

    fn now(&self) -> Rect {
        let [x, y, right, bottom] = self.edges.map(|edge| edge.x.round());
        Rect::new(x, y, (right - x).max(1.0), (bottom - y).max(1.0))
    }

    pub fn is_leaving(&self) -> bool {
        matches!(self.kind, Kind::Close | Kind::Genie { leaving: true, .. })
    }

    /// Takes a freshly drawn picture of the window.
    pub fn print(&self, canvas: &mut Canvas) {
        canvas.wrap(ROUND * self.round.x, SHADOW * self.round.x);
        let at = if self.kind == Kind::Zoom { self.now() } else { self.home };
        self.paper.print(canvas, at.x as i32, at.y as i32);
    }

    /// Takes the window's place on the screen. Its picture must have been printed.
    pub fn raise(&mut self) -> Result<()> {
        if self.kind == Kind::Zoom {
            crate::ghost::cloak(self.paper.hwnd, false);
            until_shown();
            return Ok(());
        }
        let outer = self.outer();
        let (strips, area) = match self.kind {
            Kind::Genie { dock, .. } => (STRIPS, around(outer, dock)),
            Kind::Stretch => (1, around(outer, self.screen.inset(-MARGIN as f32))),
            _ => (1, outer),
        };
        self.stage = Some(Stage::new(&self.paper, (outer.w, outer.h), strips, area, self.kind == Kind::Open)?);
        self.pose();
        self.stage.iter().for_each(Stage::raise);
        Ok(())
    }

    /// The window whose screen sets the pace.
    pub fn window(&self) -> HWND {
        self.stage.as_ref().map_or(self.paper.hwnd, |stage| stage.host)
    }

    fn outer(&self) -> Rect {
        self.home.inset(-MARGIN as f32)
    }

    /// The window goes on to another place and size.
    pub fn aim(&mut self, to: Rect, maximised: bool) {
        for (edge, to) in self.edges.iter_mut().zip([to.x, to.y, to.right(), to.bottom()]) {
            edge.to = to;
        }
        self.round.to = !maximised as u8 as f32;
    }

    /// Whether the window may show again, although its picture is still in front of it.
    pub fn is_fading(&self) -> bool {
        self.kind == Kind::Stretch && self.at > 0.0
    }

    /// Turns a genie around halfway. False if this is another act.
    pub fn turn(&mut self, leave: bool) -> bool {
        match &mut self.kind {
            Kind::Genie { leaving, .. } => {
                *leaving = leave;
                true
            }
            _ => false,
        }
    }

    /// Moves on by `dt` seconds. Returns false once it is over.
    pub fn step(&mut self, dt: f32) -> bool {
        let more = match self.kind {
            Kind::Stretch => {
                self.edges.iter_mut().for_each(|edge| _ = edge.step(dt, 0.30, 1.0));
                if self.at > 0.0 || self.edges.iter().all(|edge| (edge.to - edge.x).abs() < NEARLY) {
                    self.at += dt;
                }
                self.at < FADING
            }
            Kind::Open => {
                self.at += dt;
                self.grow.step(dt, 0.30, 0.80);
                (1.0 - self.grow.x).abs() > 0.004 || self.grow.v.abs() > 0.05
            }
            Kind::Close => {
                self.at += dt;
                self.at < CLOSING
            }
            Kind::Genie { leaving, .. } => {
                // As on a Mac, Shift shows it in slow motion.
                let dt = if key_down(VK_SHIFT) { dt / 6.0 } else { dt };
                self.at += if leaving { dt / LEAVING } else { -dt / RETURNING };
                if leaving { self.at < 1.0 } else { self.at > 0.0 }
            }
            Kind::Zoom => {
                self.round.step(dt, 0.34, 1.0);
                self.edges.iter_mut().for_each(|edge| _ = edge.step(dt, 0.34, 1.0));
                return self.edges.iter().any(|edge| (edge.to - edge.x).abs() > 0.4 || edge.v.abs() > 20.0);
            }
        };
        self.pose();
        more
    }

    fn pose(&self) {
        let Some(stage) = &self.stage else { return };
        let outer = self.outer();
        match self.kind {
            Kind::Open => stage.pose(self.at / 0.10, scaled(outer, 0.88 + 0.12 * self.grow.x)),
            Kind::Close => {
                let gone = (self.at / CLOSING).clamp(0.0, 1.0);
                stage.pose(1.0 - gone * gone, scaled(outer, 1.0 - 0.07 * gone));
            }
            Kind::Genie { dock, .. } => {
                let at = self.at.clamp(0.0, 1.0);
                stage.pose((1.0 - at) / 0.10, genie(outer, dock, at));
            }
            Kind::Stretch => {
                let [x, y, right, bottom] = self.edges.map(|edge| edge.x);
                let (across, down) = ((right - x) / self.home.w, (bottom - y) / self.home.h);
                let (left, right) = (x - MARGIN as f32 * across, right + MARGIN as f32 * across);
                let (top, tall) = (y - MARGIN as f32 * down, outer.h * down);
                stage.pose(1.0 - self.at / FADING, |v| Line { y: top + v * tall, left, right });
            }
            Kind::Zoom => {}
        }
    }
}

fn scaled(r: Rect, by: f32) -> impl Fn(f32) -> Line {
    let (cx, cy) = r.centre();
    move |v| Line { y: cy + (v - 0.5) * r.h * by, left: cx - r.w * by / 2.0, right: cx + r.w * by / 2.0 }
}

/// The sheet `r` on its way into `dock`: the near edge hurries ahead, the far one follows,
/// and everything in between runs along a funnel.
fn genie(r: Rect, dock: Rect, at: f32) -> impl Fn(f32) -> Line {
    let end = dock.centre().1;
    let up = end < r.centre().1;
    let (near, far) = if up { (r.y, r.bottom()) } else { (r.bottom(), r.y) };
    let (head, tail) = (mix(near, end, ease(at / 0.58)), mix(far, end, ease((at - 0.26) / 0.74)));
    let pinch = ease(at / 0.46);
    move |v| {
        let y = mix(head, tail, if up { v } else { 1.0 - v });
        let open = ease((y - end) / (far - end));
        let side = |from: f32, to: f32| mix(from, mix(to, from, open), pinch);
        Line { y, left: side(r.x, dock.x), right: side(r.right(), dock.right()) }
    }
}

fn mix(from: f32, to: f32, by: f32) -> f32 {
    from + (to - from) * by
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x).floor(), a.y.min(b.y).floor());
    Rect::new(x, y, a.right().max(b.right()).ceil() - x, a.bottom().max(b.bottom()).ceil() - y)
}

/// Where `window` is minimised to: its button in the bar of the same screen, or the middle of the lower edge.
pub fn dock(window: HWND, button: PCWSTR) -> Rect {
    unsafe {
        let screen = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let mut bar = HWND::default();
        while let Ok(next) = FindWindowExW(None, Some(bar), w!("ksuite"), w!("kshell bar")) {
            bar = next;
            let x = GetPropW(bar, button).0 as isize;
            let mut area = RECT::default();
            if x != 0 && MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST) == screen && GetWindowRect(bar, &mut area).is_ok() {
                return Rect::around((area.left as isize + x) as f32, (area.top + area.bottom) as f32 / 2.0, 22.0, 4.0);
            }
        }
        let area = monitor_area(screen, false);
        Rect::around(area.centre().0, area.bottom() - 4.0, 60.0, 4.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect::new(400.0, 300.0, 1000.0, 600.0);

    #[test]
    fn the_genie_starts_as_the_window_and_ends_in_its_button() {
        for dock in [Rect::around(60.0, 16.0, 22.0, 4.0), Rect::around(1280.0, 1436.0, 60.0, 4.0)] {
            for v in [0.0, 0.3, 1.0] {
                let (start, end) = (genie(WINDOW, dock, 0.0)(v), genie(WINDOW, dock, 1.0)(v));
                assert_eq!(start, Line { y: 300.0 + 600.0 * v, left: 400.0, right: 1400.0 });
                assert!((end.y - dock.centre().1).abs() < 0.01 && (end.left - dock.x).abs() < 0.01 && (end.right - dock.right()).abs() < 0.01);
            }
        }
    }

    #[test]
    fn the_genie_never_folds_or_leaves_its_stage() {
        for (window, dock) in [(WINDOW, Rect::around(60.0, 16.0, 22.0, 4.0)), (WINDOW, Rect::around(1280.0, 1436.0, 60.0, 4.0)), (Rect::new(-52.0, -20.0, 2664.0, 1512.0), Rect::around(900.0, 16.0, 22.0, 4.0))] {
            let area = around(window, dock);
            for at in (0..=100).map(|i| i as f32 / 100.0) {
                let line = genie(window, dock, at);
                let lines: Vec<Line> = (0..=STRIPS).map(|i| line(i as f32 / STRIPS as f32)).collect();
                assert!(lines.windows(2).all(|two| two[1].y >= two[0].y - 0.01), "folds at {at}");
                assert!(lines.iter().all(|l| l.right > l.left && l.left >= area.x - 0.01 && l.right <= area.right() + 0.01), "leaves at {at}");
            }
        }
    }
}
