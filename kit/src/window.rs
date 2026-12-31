//! Windows, input and the frame loop. Nothing runs while nothing moves.

use crate::act::{self, Act, Kind};
use crate::canvas::{Canvas, Rect};
use crate::ghost::{self, cloak, until_shown};
use crate::pace::Pace;
use crate::scale;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

/// Places in the window are in the measures of a screen at 100 %, like everything a view draws.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    Move(f32, f32),
    Leave,
    Down(Button, f32, f32),
    Up(Button, f32, f32),
    Double(f32, f32),
    Wheel(f32),
    Key(u16),
    Char(char),
    Active(bool),
    Timer(usize),
    Resized,
    Shown(bool),
    Dropped(usize),
    User(u32, usize, isize),
    Close,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Hit {
    Client,
    Drag,
    Maximise,
}

/// What is seen where a window is not fully painted.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Glass {
    None,
    Clear,
    Frosted,
}

pub trait View {
    fn event(&mut self, win: Win, event: Event);
    /// Draws one frame and returns true while something is still moving.
    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool;
    fn hit(&self, _x: f32, _y: f32) -> Hit {
        Hit::Client
    }
    /// True while the pointer is over text that can be selected.
    fn over_text(&self) -> bool {
        false
    }
    /// What the mouse pointer looks like where it is.
    fn pointer(&self) -> Pointer {
        if self.over_text() { Pointer::Text } else { Pointer::Arrow }
    }
    /// The smallest a framed window may be made.
    fn least(&self) -> (i32, i32) {
        (620, 420)
    }
    /// How many rows to draw from the top, when another window covers the rest.
    fn rows(&self) -> i32 {
        i32::MAX
    }
    /// The only part that the last frame changed, if it was not everything. For `sheet` alone.
    fn touched(&self) -> Option<Rect> {
        None
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Make {
    Layered,
    Backdrop,
    Framed,
    Sheet,
}

struct Slot {
    win: Win,
    layered: bool,
    /// Lies over screens that may each have a scale of their own, and counts in real pixels.
    sheet: bool,
    /// Stays behind every other window, also when it is clicked.
    back: bool,
    scale: Cell<f32>,
    /// Being put somewhere: its new size is already right for the screen there.
    placing: Cell<bool>,
    view: RefCell<Box<dyn View>>,
    canvas: RefCell<Option<Canvas>>,
    waiting: RefCell<VecDeque<Event>>,
    /// What other copies of this program have given.
    handed: RefCell<VecDeque<String>>,
    dirty: Cell<bool>,
    last_frame: Cell<Option<Instant>>,
    tracking: Cell<bool>,
    /// The first half of a letter that Windows sends in two.
    half: Cell<u16>,
    hiding: Cell<bool>,
    /// The bar's button this window is minimised into, if it moves like one on a Mac.
    lively: Cell<Option<PCWSTR>>,
    act: RefCell<Option<Act>>,
    acted: Cell<Option<Instant>>,
    away: Cell<bool>,
    /// Where its picture was last, as Windows forgets that before it says that the window is minimised.
    seat: Cell<Rect>,
    /// Coming back from being minimised: hidden until its picture is ready.
    returning: Cell<bool>,
    dragged: Cell<bool>,
}

thread_local! {
    static SLOTS: RefCell<Vec<Rc<Slot>>> = const { RefCell::new(Vec::new()) };
}

fn slot(hwnd: HWND) -> Option<Rc<Slot>> {
    SLOTS.with_borrow(|slots| slots.iter().find(|s| s.win.hwnd == hwnd).cloned())
}

thread_local! {
    /// The highlight colour that the program's icon has in its windows.
    static WORN: Cell<Option<u32>> = const { Cell::new(None) };
}

#[derive(Clone, Copy, PartialEq)]
pub struct Win {
    pub hwnd: HWND,
}

const CLASS: PCWSTR = w!("ksuite");

pub fn init() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(on_message),
            hInstance: instance.into(),
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        });
    }
}

/// The message that tells every open window of the suite to read the settings again.
fn news() -> u32 {
    static NEWS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *NEWS.get_or_init(|| unsafe { RegisterWindowMessageW(w!("ksuite settings")) })
}

/// Lets every open program of the suite follow a change of the settings.
pub fn announce() {
    let mut last = None;
    while let Ok(window) = unsafe { FindWindowExW(None, last, CLASS, None) } {
        let _ = unsafe { PostMessageW(Some(window), news(), WPARAM(0), LPARAM(0)) };
        last = Some(window);
    }
}

/// Makes Windows' own menus dark in this program. There is no official way; Explorer and
/// Notepad use these two functions, which only have numbers.
pub(crate) fn darken_menus(on: bool) {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FLUSH_MENU_THEMES: usize = 136;
    const FORCE_DARK: i32 = 2;
    unsafe {
        let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        let find = |number: usize| GetProcAddress(uxtheme, PCSTR(number as *const u8));
        let (Some(set), Some(flush)) = (find(SET_PREFERRED_APP_MODE), find(FLUSH_MENU_THEMES)) else { return };
        let set: extern "system" fn(i32) -> i32 = std::mem::transmute(set);
        let flush: extern "system" fn() = std::mem::transmute(flush);
        set(if on { FORCE_DARK } else { 0 });
        flush();
    }
}

/// Gives a window one of the places that Windows keeps for Explorer's, with a function that only Explorer uses.
pub fn appoint(function: PCSTR, window: HWND) -> bool {
    unsafe {
        let Some(tell) = GetModuleHandleW(w!("user32.dll")).ok().and_then(|user| GetProcAddress(user, function)) else { return false };
        let tell: unsafe extern "system" fn(HWND) -> BOOL = std::mem::transmute(tell);
        tell(window).as_bool()
    }
}

/// Whether the user has left the animations of Windows on.
pub fn may_animate() -> bool {
    let mut wanted = BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut wanted as *mut _ as *mut _), Default::default()) };
    wanted.as_bool()
}

/// Hands unused memory back; called when a window goes away.
pub fn trim_memory() {
    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

impl Win {
    /// A borderless window with per-pixel transparency. Starts hidden.
    pub fn overlay(title: &str, extra: WINDOW_EX_STYLE, view: Box<dyn View>) -> Result<Self> {
        let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | extra;
        Self::create(title, style, WS_POPUP, (0, 0, 1, 1), Make::Layered, view)
    }

    /// The same, but behind every other window at all times.
    pub fn backdrop(title: &str, view: Box<dyn View>) -> Result<Self> {
        Self::create(title, WS_EX_LAYERED | WS_EX_TOOLWINDOW, WS_POPUP, (0, 0, 1, 1), Make::Backdrop, view)
    }

    /// A solid window without a frame over all of `area`, which may reach over several screens.
    /// It counts in real pixels. Starts hidden.
    pub fn sheet(title: &str, extra: WINDOW_EX_STYLE, area: RECT, view: Box<dyn View>) -> Result<Self> {
        let place = (area.left, area.top, area.right - area.left, area.bottom - area.top);
        let win = Self::create(title, WS_EX_TOOLWINDOW | extra, WS_POPUP, place, Make::Sheet, view)?;
        let (off, square) = (BOOL(1), DWMWCP_DONOTROUND);
        unsafe {
            let _ = DwmSetWindowAttribute(win.hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const _ as *const _, 4);
            let _ = DwmSetWindowAttribute(win.hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &square as *const _ as *const _, size_of_val(&square) as u32);
        }
        Ok(win)
    }

    /// A normal resizable window whose title bar the view draws itself.
    pub fn framed(title: &str, w: i32, h: i32, view: Box<dyn View>) -> Result<Self> {
        let (area, scale) = (monitor_at_cursor(), scale::at_pointer());
        let real = |long: i32| (long as f32 * scale) as i32;
        let (w, h) = (real(w).min(area.w as i32 - 40), real(h).min(area.h as i32 - 40));
        let x = area.x as i32 + (area.w as i32 - w) / 2;
        let y = area.y as i32 + (area.h as i32 - h) / 2;
        let win = Self::create(title, WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, (x, y, w, h), Make::Framed, view)?;
        win.dress();
        Ok(win)
    }

    /// A window of a fixed size for a question, in the middle of `owner`, which waits until it is gone.
    pub fn small(title: &str, w: i32, h: i32, owner: Option<Win>, view: Box<dyn View>) -> Result<Self> {
        let (area, scale) = match owner.filter(|owner| owner.visible() && !owner.minimised()) {
            Some(owner) => {
                let mut area = RECT::default();
                let _ = unsafe { GetWindowRect(owner.hwnd, &mut area) };
                (Rect::new(area.left as f32, area.top as f32, (area.right - area.left) as f32, (area.bottom - area.top) as f32), owner.scale())
            }
            None => (monitor_at_cursor(), scale::at_pointer()),
        };
        let (w, h) = ((w as f32 * scale).round(), (h as f32 * scale).round());
        let place = ((area.centre().0 - w / 2.0) as i32, (area.centre().1 - h / 2.0) as i32, w as i32, h as i32);
        let win = Self::create(title, WINDOW_EX_STYLE(0), WS_POPUP | WS_CAPTION | WS_SYSMENU, place, Make::Framed, view)?;
        if let Some(owner) = owner {
            unsafe { SetWindowLongPtrW(win.hwnd, GWLP_HWNDPARENT, owner.hwnd.0 as isize) };
        }
        win.dress();
        Ok(win)
    }

    /// Shows the program with the picture that it has in the bar, wherever Windows asks the window for one.
    fn wear(self) {
        let colour = crate::theme::accent().rgb;
        if WORN.replace(Some(colour)) == Some(colour) {
            return;
        }
        let own = std::env::current_exe().unwrap_or_default();
        for (place, size) in [(GCLP_HICON, SM_CXICON), (GCLP_HICONSM, SM_CXSMICON)] {
            let size = unsafe { GetSystemMetrics(size) };
            let Some(icon) = crate::dress::picture(&own.to_string_lossy(), size).and_then(|picture| crate::icon::handle(&picture)) else { return };
            let _ = unsafe { DestroyIcon(HICON(SetClassLongPtrW(self.hwnd, place, icon.0 as isize) as *mut _)) };
        }
    }

    fn dress(self) {
        self.wear();
        let round = DWMWCP_ROUND;
        unsafe {
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, size_of_val(&round) as u32);
            self.colour_frame();
            let edge = MARGINS { cyTopHeight: 1, ..Default::default() };
            let _ = DwmExtendFrameIntoClientArea(self.hwnd, &edge);
            let _ = SetWindowPos(self.hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
        }
    }

    fn create(
        title: &str,
        extra: WINDOW_EX_STYLE,
        style: WINDOW_STYLE,
        (x, y, w, h): (i32, i32, i32, i32),
        make: Make,
        view: Box<dyn View>,
    ) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let hwnd =
                CreateWindowExW(extra, CLASS, &HSTRING::from(title), style, x, y, w, h, None, None, Some(instance), None)?;
            let win = Self { hwnd };
            SLOTS.with_borrow_mut(|slots| {
                slots.push(Rc::new(Slot {
                    win,
                    layered: matches!(make, Make::Layered | Make::Backdrop),
                    back: make == Make::Backdrop,
                    sheet: make == Make::Sheet,
                    scale: Cell::new(if make == Make::Sheet { 1.0 } else { scale::of_window(hwnd) }),
                    placing: Cell::new(false),
                    view: RefCell::new(view),
                    canvas: RefCell::new(None),
                    waiting: RefCell::new(VecDeque::new()),
                    handed: RefCell::new(VecDeque::new()),
                    dirty: Cell::new(true),
                    last_frame: Cell::new(None),
                    tracking: Cell::new(false),
                    half: Cell::new(0),
                    hiding: Cell::new(false),
                    lively: Cell::new(None),
                    act: RefCell::new(None),
                    acted: Cell::new(None),
                    away: Cell::new(false),
                    seat: Cell::default(),
                    returning: Cell::new(false),
                    dragged: Cell::new(false),
                }))
            });
            Ok(win)
        }
    }

    /// Makes a framed window open, close, minimise and grow like one on a Mac. It is minimised
    /// into `button` of the bar. Everything it shows must be drawn by its view.
    pub fn lively(self, button: PCWSTR) {
        let Some(slot) = slot(self.hwnd).filter(|_| may_animate()) else { return };
        slot.lively.set(Some(button));
        let off = BOOL(1);
        let _ = unsafe { DwmSetWindowAttribute(self.hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const _ as *const _, 4) };
    }

    /// The thin line that Windows draws around a window.
    fn colour_frame(self) {
        let dark = BOOL(crate::theme::is_dark() as i32);
        let _ = unsafe { DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, 4) };
    }

    /// Lets what lies behind a framed window show wherever its picture is not solid.
    pub fn glass(self, glass: Glass) {
        unsafe {
            // A blur of an empty region: only the see-through part of it is left.
            let nothing = CreateRectRgn(0, 0, -1, -1);
            let blur = DWM_BLURBEHIND { dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION, fEnable: (glass != Glass::None).into(), hRgnBlur: nothing, ..Default::default() };
            let _ = DwmEnableBlurBehindWindow(self.hwnd, &blur);
            let _ = DeleteObject(nothing.into());
            let frosted = glass == Glass::Frosted;
            let edge = if frosted { MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 } } else { MARGINS { cyTopHeight: 1, ..Default::default() } };
            let _ = DwmExtendFrameIntoClientArea(self.hwnd, &edge);
            let back = if frosted { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_NONE };
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &back as *const _ as *const _, size_of_val(&back) as u32);
        }
        self.redraw();
    }

    pub fn redraw(self) {
        if let Some(slot) = slot(self.hwnd) {
            slot.dirty.set(true);
        }
    }

    /// Puts the window somewhere on the screen, in real pixels.
    pub fn place(self, x: i32, y: i32, w: i32, h: i32) {
        let slot = slot(self.hwnd);
        if let Some(slot) = slot.as_ref().filter(|slot| !slot.sheet) {
            let there = RECT { left: x, top: y, right: x + w, bottom: y + h };
            slot.scale.set(scale::of_monitor(unsafe { MonitorFromRect(&there, MONITOR_DEFAULTTONEAREST) }));
            slot.placing.set(true);
        }
        let _ = unsafe { SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
        slot.iter().for_each(|slot| slot.placing.set(false));
        self.redraw();
    }

    /// Puts the window on a screen of this scale, in the measures that `screen_at` gives for it.
    pub fn lay(self, at: Rect, scale: f32) {
        // Dividing and multiplying again can end a hair below a whole pixel.
        let real = |long: f32| (long * scale + 0.01).floor() as i32;
        self.place(real(at.x), real(at.y), real(at.w), real(at.h));
    }

    /// How large Windows shows things on the screen the window is on.
    pub fn scale(self) -> f32 {
        slot(self.hwnd).map_or_else(scale::now, |slot| slot.scale.get())
    }

    pub fn show(self, how: SHOW_WINDOW_CMD) {
        // Draw first, so the window never appears with old contents.
        let slot = slot(self.hwnd);
        let opens = slot.as_ref().filter(|slot| slot.lively.get().is_some() && !self.visible());
        if let Some(slot) = &slot {
            slot.last_frame.set(None);
            slot.hiding.set(false);
            slot.dirty.set(true);
            slot.render();
        }
        opens.iter().for_each(|_| cloak(self.hwnd, true));
        let _ = unsafe { ShowWindow(self.hwnd, how) };
        opens.iter().for_each(|slot| slot.begin(Kind::Open));
    }

    /// Hides the window and frees its bitmap.
    pub fn hide(self) {
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        if let Some(slot) = slot(self.hwnd) {
            match slot.canvas.try_borrow_mut() {
                Ok(mut canvas) => *canvas = None,
                Err(_) => slot.hiding.set(true),
            }
        }
    }

    /// Closes like a window on a Mac, but stays to be shown again. Its view must not be busy, so call this with `later`.
    pub fn vanish(self) {
        if let Some(slot) = slot(self.hwnd).filter(|slot| slot.lively.get().is_some() && self.visible() && !self.minimised()) {
            slot.begin(Kind::Close);
        }
        self.hide();
    }

    /// Brings the window to the front and gives it the keyboard.
    pub fn focus(self) {
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            if GetForegroundWindow() != self.hwnd {
                earn_focus();
                let _ = SetForegroundWindow(self.hwnd);
            }
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    pub fn size(self) -> (f32, f32) {
        let ((w, h), scale) = (self.real_size(), self.scale());
        ((w as f32 / scale).ceil(), (h as f32 / scale).ceil())
    }

    /// The size in real pixels.
    pub fn real_size(self) -> (i32, i32) {
        let mut area = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut area) };
        (area.right, area.bottom)
    }

    /// What `framed` has to be given for a window as large as this one is now.
    pub fn outer_size(self) -> (i32, i32) {
        let (mut area, scale) = (RECT::default(), self.scale());
        let _ = unsafe { GetWindowRect(self.hwnd, &mut area) };
        let counted = |long: i32| (long as f32 / scale).round() as i32;
        (counted(area.right - area.left), counted(area.bottom - area.top))
    }

    pub fn visible(self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) }.as_bool()
    }

    pub fn minimised(self) -> bool {
        unsafe { IsIconic(self.hwnd) }.as_bool()
    }

    pub fn maximised(self) -> bool {
        unsafe { IsZoomed(self.hwnd) }.as_bool()
    }

    pub fn command(self, command: u32) {
        let _ = unsafe { PostMessageW(Some(self.hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
    }

    pub fn post(self, message: u32, w: usize, l: isize) {
        let _ = unsafe { PostMessageW(Some(self.hwnd), message, WPARAM(w), LPARAM(l)) };
    }

    /// Windows may delay a tick by up to `slack` ms to wake the CPU less often.
    pub fn timer(self, id: usize, ms: u32, slack: u32) {
        unsafe { SetCoalescableTimer(Some(self.hwnd), id, ms, None, slack) };
    }

    pub fn stop_timer(self, id: usize) {
        let _ = unsafe { KillTimer(Some(self.hwnd), id) };
    }

    /// Lets other copies of this program find it, as `hand_over` does.
    pub fn sign(self, mark: PCWSTR) {
        let _ = unsafe { SetPropW(self.hwnd, mark, Some(HANDLE(1 as *mut _))) };
    }

    pub fn title(self, title: &str) {
        let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(title)) };
    }

    pub fn capture(self, on: bool) {
        unsafe {
            if on {
                SetCapture(self.hwnd);
            } else {
                let _ = ReleaseCapture();
            }
        }
    }

    /// Where a place in the window is on the screen, in real pixels.
    pub fn screen(self, x: f32, y: f32) -> POINT {
        let scale = self.scale();
        let mut point = POINT { x: (x * scale) as i32, y: (y * scale) as i32 };
        let _ = unsafe { ClientToScreen(self.hwnd, &mut point) };
        point
    }

    /// Where a place on the screen, in real pixels, is in the window.
    pub fn inside(self, mut point: POINT) -> (f32, f32) {
        let _ = unsafe { ScreenToClient(self.hwnd, &mut point) };
        let scale = self.scale();
        (point.x as f32 / scale, point.y as f32 / scale)
    }

    /// Hands the view an event straight away.
    /// Fills the whole screen with the window and returns how it was before.
    pub fn fill_screen(self) -> WINDOWPLACEMENT {
        let mut before = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe {
            let _ = GetWindowPlacement(self.hwnd, &mut before);
            let screen = monitor_area(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), false);
            self.give_frame(false);
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), screen.x as i32, screen.y as i32, screen.w as i32, screen.h as i32, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
        }
        before
    }

    pub fn leave_screen(self, before: &WINDOWPLACEMENT) {
        unsafe {
            self.give_frame(true);
            let _ = SetWindowPlacement(self.hwnd, before);
            let _ = SetWindowPos(self.hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
        }
    }

    unsafe fn give_frame(self, on: bool) {
        let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
        let framed = WS_OVERLAPPEDWINDOW.0 as isize;
        SetWindowLongPtrW(self.hwnd, GWL_STYLE, if on { style | framed } else { style & !framed });
        let corners = if on { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
        let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corners as *const _ as *const _, size_of_val(&corners) as u32);
    }

    pub fn tell(self, event: Event) {
        if let Some(slot) = slot(self.hwnd) {
            slot.send(event);
        }
    }

    /// The next text that another copy of this program has given.
    pub fn handed(self) -> Option<String> {
        slot(self.hwnd)?.handed.borrow_mut().pop_front()
    }

    /// Takes the window away without a word to its view.
    pub fn close(self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }

    /// Sends the view an `Event::Close`, as Alt+F4 does. What answers that has to end by itself, with `quit` or `close`.
    pub fn ask_to_close(self) {
        let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// Windows only lets the program that got the last input change which window is in front.
/// An empty input counts; it moves and clicks nothing.
unsafe fn earn_focus() {
    SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
}

/// Goes to a window of any program, bringing it back first if it is minimised.
pub fn switch_to(window: HWND) {
    unsafe {
        if GetForegroundWindow() == window && !IsIconic(window).as_bool() {
            return;
        }
        earn_focus();
        SwitchToThisWindow(window, true);
        if GetForegroundWindow() != window {
            let _ = SetForegroundWindow(window);
        }
    }
}

const HANDED: usize = 0x4B53;

/// Gives text to a window of another copy of this program, which gets `User(WM_COPYDATA, …)` and then finds it in `handed`. Returns false if
/// that one is about to end or does not answer.
pub fn hand(window: HWND, text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    let data = COPYDATASTRUCT { dwData: HANDED, cbData: units.len() as u32 * 2, lpData: units.as_ptr() as *mut _ };
    const PATIENCE: u32 = 5000;
    let mut taken = 0;
    unsafe { SendMessageTimeoutW(window, WM_COPYDATA, WPARAM(0), LPARAM(&data as *const _ as isize), SMTO_ABORTIFHUNG, PATIENCE, Some(&mut taken)) };
    taken != 0
}

fn text_in(l: LPARAM) -> Option<String> {
    let data = unsafe { (l.0 as *const COPYDATASTRUCT).as_ref() }.filter(|data| data.dwData == HANDED && !data.lpData.is_null())?;
    let units = unsafe { std::slice::from_raw_parts(data.lpData as *const u16, data.cbData as usize / 2) };
    Some(String::from_utf16_lossy(units))
}

/// Gives text to the window of this program that is open already, or is about to be. Returns false if there is none.
/// The window has to be marked with `sign`.
pub fn hand_over(mark: PCWSTR, text: &str) -> bool {
    const PATIENCE: u32 = 5000;
    const PAUSE: u32 = 25;
    let find = || {
        let mut last = None;
        while let Ok(window) = unsafe { FindWindowExW(None, last, CLASS, None) } {
            if !unsafe { GetPropW(window, mark) }.is_invalid() {
                return Some(window);
            }
            last = Some(window);
        }
        None
    };
    // Whoever holds it opens the window. Windows takes it back when that program ends.
    let first = unsafe { CreateMutexW(None, false, mark) }.unwrap_or_default();
    for _ in 0..PATIENCE / PAUSE {
        if find().is_some_and(|window| hand(window, text)) {
            return true;
        }
        if unsafe { WaitForSingleObject(first, PAUSE) } != WAIT_TIMEOUT {
            break;
        }
    }
    false
}

pub fn pointer() -> POINT {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

pub fn monitor_at(point: POINT) -> HMONITOR {
    unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) }
}

/// The working area (without taskbars) of the monitor under the cursor, in real pixels.
pub fn monitor_at_cursor() -> Rect {
    monitor_area(monitor_at(pointer()), true)
}

/// The area of the screen at `point`, which is real, in the measures of a screen at 100 %, and its scale.
pub fn screen_at(point: POINT, work: bool) -> (Rect, f32) {
    let monitor = monitor_at(point);
    let (area, scale) = (monitor_area(monitor, work), scale::of_monitor(monitor));
    (Rect::new(area.x / scale, area.y / scale, area.w / scale, area.h / scale), scale)
}

pub fn monitor_area(monitor: HMONITOR, work: bool) -> Rect {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    let r = if work { info.rcWork } else { info.rcMonitor };
    Rect::new(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}

/// The area of every screen, in real pixels.
pub fn screens() -> Vec<RECT> {
    unsafe extern "system" fn add(_: HMONITOR, _: HDC, area: *mut RECT, all: LPARAM) -> BOOL {
        (*(all.0 as *mut Vec<RECT>)).push(*area);
        true.into()
    }
    let mut all: Vec<RECT> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut all as isize)) };
    all
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pointer {
    Arrow,
    Text,
    Hand,
    Across,
    Down,
    /// Along both slanted ways: from the upper left, and from the lower left.
    Falling,
    Rising,
    Everywhere,
    Cross,
    Hidden,
}

/// Changes the pointer at once. Its next move asks the view again.
pub fn point_with(pointer: Pointer) {
    let name = match pointer {
        Pointer::Arrow => IDC_ARROW,
        Pointer::Text => IDC_IBEAM,
        Pointer::Hand => IDC_HAND,
        Pointer::Across => IDC_SIZEWE,
        Pointer::Down => IDC_SIZENS,
        Pointer::Falling => IDC_SIZENWSE,
        Pointer::Rising => IDC_SIZENESW,
        Pointer::Everywhere => IDC_SIZEALL,
        Pointer::Cross => IDC_CROSS,
        Pointer::Hidden => PCWSTR::null(),
    };
    unsafe { SetCursor(if pointer == Pointer::Hidden { None } else { LoadCursorW(None, name).ok() }) };
}

pub fn key_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

impl Slot {
    /// Delivers an event, or keeps it for later if the view is busy handling another.
    fn send(&self, event: Event) {
        let mut waiting = self.waiting.borrow_mut();
        match (waiting.back_mut(), event) {
            // Only where the mouse is by now matters.
            (Some(last @ Event::Move(..)), Event::Move(..)) => *last = event,
            _ => waiting.push_back(event),
        }
        drop(waiting);
        self.deliver();
    }

    fn deliver(&self) {
        let Ok(mut view) = self.view.try_borrow_mut() else { return };
        loop {
            // Taken in a statement of its own: the queue must be free while the view works,
            // because Windows can deliver the next message in the middle of it.
            let next = self.waiting.borrow_mut().pop_front();
            let Some(event) = next else { return };
            scale::at(self.scale.get(), || view.event(self.win, event));
        }
    }

    /// Asks the view something, unless it is busy.
    fn ask<T>(&self, question: impl FnOnce(&dyn View) -> T) -> Option<T> {
        let view = self.view.try_borrow().ok()?;
        Some(scale::at(self.scale.get(), || question(&**view)))
    }

    /// Returns true if another frame is needed straight away.
    fn render(&self) -> bool {
        let moving = self.draw();
        self.deliver();
        moving
    }

    fn draw(&self) -> bool {
        let (margin, size) = self.act.borrow().as_ref().map_or((0, None), |act| (ghost::MARGIN, act.size()));
        let (w, h) = size.unwrap_or_else(|| self.win.real_size());
        let (Ok(mut view), Ok(mut canvas)) = (self.view.try_borrow_mut(), self.canvas.try_borrow_mut()) else {
            return false;
        };
        if w <= 0 || h <= 0 {
            return false;
        }
        let scale = self.scale.get();
        let h = h.min((view.rows() as f32 * scale).ceil() as i32);
        if canvas.as_ref().is_none_or(|c| (c.real_size(), c.margin, c.scale) != ((w, h), margin, scale)) {
            *canvas = None;
            *canvas = Some(Canvas::with_margin(w, h, margin, scale));
        }
        let Some(target) = canvas.as_mut() else { return false };
        let now = Instant::now();
        let passed = self.last_frame.get().map_or(1.0 / 240.0, |t| (now - t).as_secs_f32().min(0.05));
        let dt = PACE.with_borrow(|pace| pace.steady(passed));
        self.dirty.set(false);
        let moving = scale::at(scale, || view.frame(self.win, target, dt));
        if self.hiding.take() {
            *canvas = None;
            self.last_frame.set(None);
            return false;
        }
        self.last_frame.set(moving.then_some(now));
        self.present(target, view.touched().filter(|_| self.sheet));
        moving || self.dirty.get()
    }

    fn present(&self, canvas: &mut Canvas, touched: Option<Rect>) {
        if let Some(act) = self.act.borrow().as_ref() {
            act.print(canvas);
            if act.size().is_some() {
                return;
            }
        }
        unsafe {
            if self.layered {
                let (w, h) = canvas.real_size();
                let (size, zero) = (SIZE { cx: w, cy: h }, POINT::default());
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                    ..Default::default()
                };
                let hwnd = self.win.hwnd;
                let _ = UpdateLayeredWindow(
                    hwnd, None, None, Some(&size), Some(canvas.dc), Some(&zero), COLORREF(0), Some(&blend), ULW_ALPHA,
                );
            } else {
                let dc = GetDC(Some(self.win.hwnd));
                let _ = match touched {
                    Some(area) => canvas.show_part(dc, area),
                    None => canvas.show(dc),
                };
                ReleaseDC(Some(self.win.hwnd), dc);
            }
        }
    }

    /// Where the window's picture is on the screen.
    fn place(&self) -> Rect {
        let ((w, h), at) = (self.win.real_size(), self.win.screen(0.0, 0.0));
        Rect::new(at.x as f32, at.y as f32, w as f32, h as f32)
    }

    /// The window has come to a screen of another scale, or that of its own was changed.
    fn rescale(&self, dpi: u32, wanted: &RECT) {
        if self.sheet {
            return;
        }
        self.scale.set(scale::of_dpi(dpi));
        self.dirty.set(true);
        if self.placing.get() {
            return;
        }
        if self.layered {
            // Only its view knows where it belongs and how large it is.
            return self.send(Event::User(WM_DISPLAYCHANGE, 0, 0));
        }
        let (w, h) = (wanted.right - wanted.left, wanted.bottom - wanted.top);
        let _ = unsafe { SetWindowPos(self.win.hwnd, None, wanted.left, wanted.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }

    /// Puts a moving picture in the window's place. Without one the window just changes.
    fn begin(&self, kind: Kind) {
        let home = if self.win.minimised() { self.seat.get() } else { self.place() };
        let act = Act::new(self.win.hwnd, kind, home);
        self.act.replace(None);
        if let Ok(act) = act {
            self.act.replace(Some(act));
            self.last_frame.set(None);
            self.dirty.set(true);
            self.render();
            // A busy view could not be drawn, and an empty picture is worse than none.
            let drawn = !self.dirty.get();
            // Kept out of the slot meanwhile: Windows can send the window messages in the middle of it.
            let act = self.act.take().filter(|_| drawn);
            self.act.replace(act.and_then(|mut act| act.raise().is_ok().then_some(act)));
        }
        self.acted.set(None);
        let acts = self.act.borrow().is_some();
        cloak(self.win.hwnd, acts && !matches!(kind, Kind::Genie { leaving: true, .. }));
    }

    /// Windows is about to give the window another place or size.
    fn changes(&self, to: &WINDOWPOS) {
        let Some(button) = self.lively.get().filter(|_| self.win.visible() && !self.returning.get()) else { return };
        let mut from = RECT::default();
        let _ = unsafe { GetWindowRect(self.win.hwnd, &mut from) };
        let resizes = !to.flags.contains(SWP_NOSIZE) && (to.cx, to.cy) != (from.right - from.left, from.bottom - from.top);
        let turn = |leave| self.act.borrow_mut().as_mut().is_some_and(|act| act.turn(leave));
        let away = self.win.minimised();
        match (self.away.replace(away), away) {
            (false, true) if !turn(true) => {
                self.begin(Kind::Genie { dock: act::dock(self.win.hwnd, button), leaving: true });
            }
            (false, true) => cloak(self.win.hwnd, false),
            (true, false) => {
                cloak(self.win.hwnd, true);
                self.returning.set(!turn(false));
            }
            (false, false) if resizes && !self.is_dragged() && !self.zooms() => self.begin(Kind::Zoom),
            _ => {}
        }
    }

    fn is_dragged(&self) -> bool {
        self.dragged.get() && unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0
    }

    fn zooms(&self) -> bool {
        self.act.borrow().as_ref().is_some_and(|act| act.kind == Kind::Zoom)
    }

    /// The window has its new size.
    fn changed(&self, minimised: bool) {
        self.send(if minimised { Event::Shown(false) } else { Event::Resized });
        if let Some(button) = self.lively.get().filter(|_| !minimised && self.returning.take()) {
            return self.begin(Kind::Genie { dock: act::dock(self.win.hwnd, button), leaving: false });
        }
        if let Some(act) = self.act.borrow_mut().as_mut().filter(|act| act.kind == Kind::Zoom) {
            return act.aim(self.place(), self.win.maximised());
        }
        self.render();
    }

    /// Moves the act on by one picture. Returns false once it is over.
    fn play(&self) -> bool {
        let now = Instant::now();
        let passed = self.acted.replace(Some(now)).map_or(1.0 / 240.0, |t| (now - t).as_secs_f32().min(0.05));
        let dt = PACE.with_borrow(|pace| pace.steady(passed));
        let mut act = self.act.borrow_mut();
        let more = act.as_mut().is_some_and(|act| act.step(dt));
        if more {
            self.dirty.set(self.dirty.get() || act.as_ref().is_some_and(|act| act.kind == Kind::Zoom));
            return true;
        }
        let over = act.take();
        drop(act);
        if over.as_ref().is_some_and(Act::is_leaving) {
            self.canvas.replace(None);
        } else {
            self.dirty.set(true);
            self.render();
            cloak(self.win.hwnd, false);
            until_shown();
        }
        false
    }
}

thread_local! {
    static LATER: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
    static MODAL: Cell<bool> = const { Cell::new(false) };
    static KEYS: Cell<Option<HWND>> = const { Cell::new(None) };
    static ENDS: Cell<bool> = const { Cell::new(false) };
    static PACE: RefCell<Pace> = RefCell::default();
}

/// Runs `job` from the message loop, when no view is in the middle of an event.
pub fn later(job: impl FnOnce() + 'static) {
    LATER.with_borrow_mut(|jobs| jobs.push(Box::new(job)));
}

/// For menus and drags, which run a message loop of their own: windows keep drawing.
pub fn modal<T>(job: impl FnOnce() -> T) -> T {
    let before = MODAL.replace(true);
    let result = job();
    MODAL.set(before);
    result
}

/// Runs until `quit`. Animates once per screen refresh and sleeps otherwise.
pub fn run() {
    while turn(&|| false) {}
    farewell()
}

/// Runs only until `done`, for a view that waits for an answer in the middle of an event.
pub fn run_until(done: impl Fn() -> bool) {
    while !done() {
        if !turn(&done) {
            return quit();
        }
    }
}

/// Sends what is typed to another window than the one in front, and returns where it went before.
pub(crate) fn redirect_keys(to: Option<HWND>) -> Option<HWND> {
    KEYS.replace(to)
}

/// Handles what has come in, draws, and waits for more. Returns false once the program should end.
fn turn(done: &dyn Fn() -> bool) -> bool {
    let mut message = MSG::default();
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                return false;
            }
            if let Some(to) = KEYS.get().filter(|_| (WM_KEYFIRST..=WM_KEYLAST).contains(&message.message)) {
                message.hwnd = to;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    LATER.take().into_iter().for_each(|job| job());
    let slots = SLOTS.with_borrow(|slots| slots.clone());
    let mut moving = Vec::new();
    for slot in slots.iter().filter(|s| s.act.borrow().is_some()) {
        if slot.play() {
            moving.push(slot.win.hwnd);
        }
    }
    for slot in slots.iter().filter(|s| s.dirty.get() || s.last_frame.get().is_some()) {
        if slot.win.visible() && !slot.win.minimised() {
            if slot.render() {
                moving.push(slot.win.hwnd);
            }
        } else {
            slot.last_frame.set(None);
        }
    }
    if done() {
        return true;
    }
    let leader = moving.iter().find(|window| is_on_main_screen(**window)).or(moving.first());
    if !leader.is_some_and(|window| PACE.with_borrow_mut(|pace| pace.wait(*window))) {
        let patience = if leader.is_some() { 4 } else { INFINITE };
        unsafe { MsgWaitForMultipleObjectsEx(None, patience, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    }
    true
}

/// Closes the windows that are still open. They are gone at once; only their pictures fade.
fn farewell() {
    let open = SLOTS.with_borrow(|slots| slots.clone());
    let open: Vec<_> = open.into_iter().filter(|s| s.lively.get().is_some() && s.win.visible() && !s.win.minimised()).collect();
    for slot in &open {
        slot.begin(Kind::Close);
        slot.win.close();
    }
    loop {
        let playing: Vec<_> = open.iter().filter(|slot| slot.play()).collect();
        let Some(window) = playing.first().and_then(|slot| slot.act.borrow().as_ref().map(Act::window)) else { return };
        PACE.with_borrow_mut(|pace| pace.wait(window));
    }
}

fn is_on_main_screen(window: HWND) -> bool {
    unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) == MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }
}

pub fn quit() {
    ENDS.set(true);
    unsafe { PostQuitMessage(0) };
}

fn point(l: LPARAM) -> (f32, f32) {
    (l.0 as i16 as f32, (l.0 >> 16) as i16 as f32)
}

fn side_button(w: WPARAM) -> Button {
    if (w.0 >> 16) as u16 == 1 { Button::Back } else { Button::Forward }
}

/// The letter that `unit` ends. Emoji and other rare ones come in two halves, the first of which is kept until then.
fn letter(half: &Cell<u16>, unit: u16) -> Option<char> {
    let before = Some(half.take()).filter(|unit| *unit != 0);
    let letter = char::decode_utf16(before.into_iter().chain([unit])).find_map(|letter| letter.ok());
    if letter.is_none() {
        half.set(unit);
    }
    letter
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(slot) = slot(hwnd) else { return DefWindowProcW(hwnd, message, w, l) };
    if message == news() {
        crate::settings::Settings::load();
        slot.win.colour_frame();
        if WORN.get().is_some() {
            slot.win.wear();
        }
        slot.dirty.set(true);
        return LRESULT(0);
    }
    let (px, py) = point(l);
    let (x, y) = (px / slot.scale.get(), py / slot.scale.get());
    let event = match message {
        WM_MOUSEMOVE => {
            if !slot.tracking.replace(true) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
            }
            Event::Move(x, y)
        }
        WM_MOUSELEAVE => {
            slot.tracking.set(false);
            Event::Leave
        }
        WM_LBUTTONDOWN => Event::Down(Button::Left, x, y),
        WM_LBUTTONUP => Event::Up(Button::Left, x, y),
        WM_LBUTTONDBLCLK => Event::Double(x, y),
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => Event::Down(Button::Right, x, y),
        WM_RBUTTONUP => Event::Up(Button::Right, x, y),
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => Event::Down(Button::Middle, x, y),
        WM_MBUTTONUP => Event::Up(Button::Middle, x, y),
        WM_XBUTTONDOWN | WM_XBUTTONDBLCLK => Event::Down(side_button(w), x, y),
        WM_XBUTTONUP => Event::Up(side_button(w), x, y),
        WM_MOUSEWHEEL => Event::Wheel((w.0 >> 16) as i16 as f32 / 120.0),
        WM_KEYDOWN => Event::Key(w.0 as u16),
        WM_SYSKEYDOWN if w.0 != VK_F4.0 as usize && w.0 != VK_SPACE.0 as usize => Event::Key(w.0 as u16),
        WM_CHAR => {
            let Some(letter) = letter(&slot.half, w.0 as u16) else { return LRESULT(0) };
            Event::Char(letter)
        }
        // Windows beeps at letters with Alt that no menu knows.
        WM_SYSCHAR if w.0 != VK_SPACE.0 as usize => return LRESULT(0),
        WM_ACTIVATE => Event::Active(w.0 & 0xFFFF != 0),
        WM_TIMER => Event::Timer(w.0),
        WM_DROPFILES => Event::Dropped(w.0),
        WM_CLOSE => Event::Close,
        // Windows is shutting down and ends the program as soon as this is answered.
        WM_ENDSESSION if w.0 != 0 => Event::User(message, w.0, l.0),
        WM_SHOWWINDOW => Event::Shown(w.0 != 0),
        WM_SIZE if !slot.layered => {
            slot.changed(w.0 == SIZE_MINIMIZED as usize);
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGING if slot.back => {
            let to = &mut *(l.0 as *mut WINDOWPOS);
            to.hwndInsertAfter = HWND_BOTTOM;
            to.flags &= !(SWP_NOZORDER | SWP_NOOWNERZORDER);
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGING if !slot.layered => {
            slot.changes(&*(l.0 as *const WINDOWPOS));
            return DefWindowProcW(hwnd, message, w, l);
        }
        WM_WINDOWPOSCHANGED if !slot.layered => {
            if !slot.win.minimised() {
                slot.seat.set(slot.place());
            }
            return DefWindowProcW(hwnd, message, w, l);
        }
        WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE => {
            slot.dragged.set(message == WM_ENTERSIZEMOVE);
            return DefWindowProcW(hwnd, message, w, l);
        }
        WM_PAINT if !slot.layered => {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            let painted = match slot.canvas.try_borrow().as_deref() {
                Ok(Some(c)) => c.show(dc).is_ok(),
                _ => false,
            };
            let _ = EndPaint(hwnd, &paint);
            if !painted {
                slot.dirty.set(true);
            }
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR if l.0 as u16 == HTCLIENT as u16 => {
            let pointer = slot.ask(|view| view.pointer()).unwrap_or(Pointer::Arrow);
            if pointer == Pointer::Arrow {
                return DefWindowProcW(hwnd, message, w, l);
            }
            point_with(pointer);
            return LRESULT(1);
        }
        WM_MOUSEACTIVATE if WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32).contains(WS_EX_NOACTIVATE) => {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        // On the whole screen a window has no frame.
        WM_NCCALCSIZE if w.0 != 0 && !slot.layered && !has_frame(hwnd) => return LRESULT(0),
        WM_NCCALCSIZE if w.0 != 0 && !slot.layered => {
            let area = &mut *(l.0 as *mut RECT);
            let (bx, by) = frame_size(hwnd);
            area.left += bx;
            area.right -= bx;
            area.bottom -= by;
            if IsZoomed(hwnd).as_bool() {
                area.top += by;
            }
            return LRESULT(0);
        }
        WM_NCHITTEST if !slot.layered => return LRESULT(hit_test(&slot, px as i32, py as i32) as isize),
        WM_NCLBUTTONDOWN if w.0 == HTMAXBUTTON as usize => return LRESULT(0),
        WM_NCLBUTTONUP if w.0 == HTMAXBUTTON as usize => {
            slot.win.command(if IsZoomed(hwnd).as_bool() { SC_RESTORE } else { SC_MAXIMIZE });
            return LRESULT(0);
        }
        WM_NCMOUSEMOVE if w.0 == HTMAXBUTTON as usize => {
            let mut at = POINT { x: px as i32, y: py as i32 };
            let _ = ScreenToClient(hwnd, &mut at);
            Event::Move(at.x as f32 / slot.scale.get(), at.y as f32 / slot.scale.get())
        }
        WM_NCMOUSELEAVE => Event::Leave,
        WM_GETMINMAXINFO if !slot.layered => {
            let (w, h) = slot.ask(|view| view.least()).unwrap_or((0, 0));
            let real = |long: i32| (long as f32 * slot.scale.get()) as i32;
            (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: real(w), y: real(h) };
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            slot.rescale(w.0 as u16 as u32, &*(l.0 as *const RECT));
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            SLOTS.with_borrow_mut(|slots| slots.retain(|s| s.win.hwnd != hwnd));
            return LRESULT(0);
        }
        WM_COPYDATA => {
            let Some(text) = text_in(l).filter(|_| !ENDS.get()) else { return LRESULT(0) };
            slot.handed.borrow_mut().push_back(text);
            Event::User(message, 0, 0)
        }
        WM_MOVE | WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DEVICECHANGE | WM_HOTKEY | WM_APP.. => Event::User(message, w.0, l.0),
        _ => return DefWindowProcW(hwnd, message, w, l),
    };
    slot.send(event);
    if MODAL.get() && slot.dirty.get() && slot.win.visible() {
        slot.render();
    }
    LRESULT((message == WM_COPYDATA) as isize)
}

fn frame_size(window: HWND) -> (i32, i32) {
    unsafe {
        let dpi = GetDpiForWindow(window);
        let long = |what| GetSystemMetricsForDpi(what, dpi);
        let pad = long(SM_CXPADDEDBORDER);
        (long(SM_CXSIZEFRAME) + pad, long(SM_CYSIZEFRAME) + pad)
    }
}

fn has_frame(window: HWND) -> bool {
    WINDOW_STYLE(unsafe { GetWindowLongW(window, GWL_STYLE) } as u32).contains(WS_THICKFRAME)
}

unsafe fn hit_test(slot: &Slot, x: i32, y: i32) -> u32 {
    const UPPER_EDGE: f32 = 5.0;
    let mut window = RECT::default();
    let _ = GetWindowRect(slot.win.hwnd, &mut window);
    let (bx, by) = frame_size(slot.win.hwnd);
    let scale = slot.scale.get();
    if !slot.win.maximised() && has_frame(slot.win.hwnd) {
        let left = x < window.left + bx;
        let right = x >= window.right - bx;
        let top = y < window.top + (UPPER_EDGE * scale) as i32;
        let bottom = y >= window.bottom - by;
        match (left, right, top, bottom) {
            (true, _, true, _) => return HTTOPLEFT,
            (_, true, true, _) => return HTTOPRIGHT,
            (true, _, _, true) => return HTBOTTOMLEFT,
            (_, true, _, true) => return HTBOTTOMRIGHT,
            (true, ..) => return HTLEFT,
            (_, true, ..) => return HTRIGHT,
            (_, _, true, _) => return HTTOP,
            (_, _, _, true) => return HTBOTTOM,
            _ => {}
        }
    }
    let mut at = POINT { x, y };
    let _ = ScreenToClient(slot.win.hwnd, &mut at);
    match slot.ask(|view| view.hit(at.x as f32 / scale, at.y as f32 / scale)) {
        Some(Hit::Drag) => HTCAPTION,
        Some(Hit::Maximise) => HTMAXBUTTON,
        _ => HTCLIENT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_that_come_in_halves_are_put_together() {
        let typed = |units: &[u16]| {
            let half = Cell::new(0);
            units.iter().filter_map(|unit| letter(&half, *unit)).collect::<String>()
        };
        let units: Vec<u16> = "a\u{1F973}b\u{4E2D}\u{1F600}\u{1F600}".encode_utf16().collect();
        assert_eq!(typed(&units), "a\u{1F973}b\u{4E2D}\u{1F600}\u{1F600}");
        assert_eq!(typed(&[0xD83E, 'a' as u16, 'b' as u16]), "ab", "a half without the other is left out");
        assert_eq!(typed(&[0xD83E, 0xD83D, 0xDE00]), "\u{1F600}");
    }

    struct Nested(Rc<RefCell<Vec<u32>>>);

    impl View for Nested {
        fn event(&mut self, win: Win, event: Event) {
            let Event::User(message, ..) = event else { return };
            if message == WM_APP + 1 {
                unsafe { SendMessageW(win.hwnd, WM_APP + 2, None, None) };
            }
            self.0.borrow_mut().push(message - WM_APP);
        }

        fn frame(&mut self, _: Win, _: &mut Canvas, _: f32) -> bool {
            false
        }
    }

    #[test]
    fn a_message_inside_another_waits_its_turn() {
        init();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let win = Win::overlay("kit test", WINDOW_EX_STYLE(0), Box::new(Nested(seen.clone()))).unwrap();
        unsafe { SendMessageW(win.hwnd, WM_APP + 1, None, None) };
        assert_eq!(*seen.borrow(), [1, 2]);
        win.close();
    }
}
