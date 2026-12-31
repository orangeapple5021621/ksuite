//! The window with the other PC's desktop in it.

use crate::late::{listen, set_more, Late, News};
use crate::wish::Wish;
use kit::theme;
use std::cell::RefCell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::IDispatch;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("ksuite.remote");
/// `MsRdpClient9NotSafeForScripting`, which every Windows that the suite runs on has.
const CLIENT: PCWSTR = w!("{8B918B82-7985-4C24-89DF-C33AD2BBFBCD}");
const COVER: PCWSTR = w!("ksuite.remote.cover");
const NEWS: u32 = WM_APP + 1;
/// The other PC gets the new size once the window has kept its own for this long.
const SETTLED: usize = 1;
const PATIENCE: u32 = 400;
/// Its own, then everything it has: also `Alt+Tab` and the Windows key while it fills the screen.
const KEYS_WHEN_FULL: i32 = 2;

struct Session {
    window: HWND,
    host: HWND,
    /// Lies over it until there is something to see.
    cover: HWND,
    is_full: bool,
    client: Late,
    wish: Wish,
    is_signed_in: bool,
    /// What the other PC was last told.
    size: (i32, i32),
    done: Option<Box<dyn FnOnce(Option<String>)>>,
}

thread_local!(static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) });

/// Connects, and tells `done` when it is over, with a reason if it was not wanted.
pub fn start(wish: Wish, done: impl FnOnce(Option<String>) + 'static) {
    let mut done: Option<Box<dyn FnOnce(Option<String>)>> = Some(Box::new(done));
    if let Err(problem) = unsafe { open(wish, &mut done) } {
        if let Some(done) = done.or_else(|| SESSION.take().and_then(|session| session.done)) {
            if let Ok(window) = unsafe { FindWindowExW(None, None, CLASS, None) } {
                let _ = unsafe { DestroyWindow(window) };
            }
            let missing = [REGDB_E_CLASSNOTREG, HRESULT::from_win32(ERROR_MOD_NOT_FOUND.0)].contains(&problem.code());
            done(Some(if missing { "Windows' library for this, mstscax.dll, is not on this PC".into() } else { told(&problem) }));
        }
    }
}

fn told(problem: &Error) -> String {
    let words = problem.message();
    if words.is_empty() { format!("Windows' library for this could not start (0x{:08X})", problem.code().0) } else { words }
}

unsafe fn open(wish: Wish, done: &mut Option<Box<dyn FnOnce(Option<String>)>>) -> Result<()> {
    let _ = OleInitialize(None);
    let program = GetModuleHandleW(None)?;
    let atl = LoadLibraryExW(w!("atl.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
    let prepare: unsafe extern "system" fn() -> BOOL = std::mem::transmute(GetProcAddress(atl, s!("AtlAxWinInit")).ok_or(Error::from(E_FAIL))?);
    let inside: unsafe extern "system" fn(HWND, *mut Option<IUnknown>) -> HRESULT = std::mem::transmute(GetProcAddress(atl, s!("AtlAxGetControl")).ok_or(Error::from(E_FAIL))?);
    prepare().ok()?;
    let class = WNDCLASSW { lpfnWndProc: Some(answer), hInstance: program.into(), lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW)?, hIcon: LoadIconW(Some(program.into()), PCWSTR(1 as _)).unwrap_or_default(), hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), ..Default::default() };
    RegisterClassW(&class);
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wait), lpszClassName: COVER, hInstance: program.into(), ..Default::default() });
    let title = HSTRING::from(format!("{} \u{2013} Remote Desktop", wish.pc));
    let window = CreateWindowExW(Default::default(), CLASS, &title, WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, None, None, Some(program.into()), None)?;
    dress(window);
    let host = CreateWindowExW(Default::default(), w!("AtlAxWin"), CLIENT, WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, 0, 0, 10, 10, Some(window), None, Some(program.into()), None)?;
    let mut control = None;
    inside(host, &mut control).ok()?;
    let client = Late(control.ok_or(Error::from(REGDB_E_CLASSNOTREG))?.cast::<IDispatch>()?);
    let _ = ShowWindow(window, if wish.fills_screen { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
    fit(window, host);
    let cover = CreateWindowExW(Default::default(), COVER, None, WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, 0, 0, 10, 10, Some(window), None, Some(program.into()), None)?;
    let _ = SetWindowPos(cover, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    fit(window, cover);
    let size = wanted_size(window, wish.fills_screen);
    listen(&client.0, move |news| {
        let (kind, more) = match news {
            News::Connected => (0, 0),
            News::SignedIn => (1, 0),
            News::Over(why) => (2, why),
            News::Minimise => (3, 0),
            News::Full(is_full) => (4, is_full as i32),
        };
        // It is still in the middle of something, so this waits until it is not.
        let _ = PostMessageW(Some(window), NEWS, WPARAM(kind), LPARAM(more as isize));
    })?;
    let set = settle(&client, &wish, window, size);
    let session = Session { window, host, cover, is_full: wish.fills_screen, client, wish, is_signed_in: false, size, done: done.take() };
    SESSION.set(Some(session));
    set?;
    let _ = SetForegroundWindow(window);
    client_of(|client| client.call("Connect", &[])).unwrap_or(Ok(VARIANT::default()))?;
    Ok(())
}

/// The object calls back into the window, so the session may not be held while it works.
fn client_of<T>(ask: impl FnOnce(&Late) -> T) -> Option<T> {
    let client = SESSION.with_borrow(|session| session.as_ref().map(|session| Late(session.client.0.clone())))?;
    Some(ask(&client))
}

/// Tells the client everything that has to be known before it connects.
unsafe fn settle(client: &Late, wish: &Wish, window: HWND, (w, h): (i32, i32)) -> Result<()> {
    let (server, port) = wish.place();
    client.set("Server", server)?;
    client.set("DesktopWidth", w)?;
    client.set("DesktopHeight", h)?;
    client.set("ColorDepth", 32)?;
    client.set("FullScreenTitle", wish.pc.as_str())?;
    client.set("ConnectingText", "Connecting\u{2026}")?;
    if let Some((domain, name)) = wish.user.split_once('\\') {
        client.set("Domain", domain)?;
        client.set("UserName", name)?;
    } else if !wish.user.is_empty() {
        client.set("UserName", wish.user.as_str())?;
    }
    let more = client.part("AdvancedSettings9")?;
    more.set("RDPPort", port as i32)?;
    // Without proof of who it is, Windows asks before anything is sent.
    more.set("AuthenticationLevel", 2)?;
    more.set("EnableCredSspSupport", true)?;
    more.set("NegotiateSecurityLayer", true)?;
    more.set("SmartSizing", true)?;
    more.set("EnableAutoReconnect", true)?;
    more.set("GrabFocusOnConnect", true)?;
    more.set("DisplayConnectionBar", true)?;
    more.set("BandwidthDetection", true)?;
    more.set("AudioRedirectionMode", if wish.has_sound { 0 } else { 1 })?;
    more.set("AudioCaptureRedirectionMode", wish.has_microphone)?;
    more.set("RedirectClipboard", wish.shares_copies)?;
    more.set("RedirectDrives", wish.shares_drives)?;
    more.set("RedirectPrinters", wish.shares_printers)?;
    more.set("ConnectToAdministerServer", wish.is_admin)?;
    if !wish.ticket.is_empty() {
        more.set("LoadBalanceInfo", wish.ticket.as_str())?;
    }
    client.part("SecuredSettings3")?.set("KeyboardHookMode", KEYS_WHEN_FULL)?;
    if !wish.gateway.is_empty() {
        let way = client.part("TransportSettings2")?;
        way.set("GatewayHostname", wish.gateway.as_str())?;
        // Always over it, with the name and password that are asked for.
        for (name, value) in [("GatewayUsageMethod", 1), ("GatewayProfileUsageMethod", 1), ("GatewayCredsSource", 4)] {
            way.set(name, value)?;
        }
    }
    let _ = set_more(&client.0, "DesktopScaleFactor", percent(window));
    let _ = set_more(&client.0, "DeviceScaleFactor", 100);
    if wish.fills_screen {
        client.set("FullScreen", true)?;
    }
    Ok(())
}

/// How large things are on this screen.
fn percent(window: HWND) -> u32 {
    (unsafe { GetDpiForWindow(window) } * 100 / 96).clamp(100, 500)
}

/// The same colours as the windows of the suite.
unsafe fn dress(window: HWND) {
    let set = |what, value: u32| _ = DwmSetWindowAttribute(window, what, (&raw const value).cast(), 4);
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, theme::is_dark() as u32);
    set(DWMWA_CAPTION_COLOR, blue_first(theme::page().rgb));
}

/// Lays a child over the whole window.
unsafe fn fit(window: HWND, child: HWND) {
    let mut area = RECT::default();
    let _ = GetClientRect(window, &mut area);
    let _ = SetWindowPos(child, None, 0, 0, area.right, area.bottom, SWP_NOZORDER | SWP_NOACTIVATE);
}

/// How large the desktop over there should be.
unsafe fn wanted_size(window: HWND, is_full: bool) -> (i32, i32) {
    let mut area = RECT::default();
    let (w, h) = if is_full {
        let screen = kit::window::monitor_area(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), false);
        (screen.w as i32, screen.h as i32)
    } else {
        let _ = GetClientRect(window, &mut area);
        (area.right, area.bottom)
    };
    // The other side only takes even widths.
    (w.max(200) & !1, h.max(200))
}

/// What is there until the other PC shows something.
extern "system" fn wait(cover: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if message != WM_PAINT {
            return DefWindowProcW(cover, message, w, l);
        }
        let (mut paint, mut area) = (PAINTSTRUCT::default(), RECT::default());
        let to = BeginPaint(cover, &mut paint);
        let _ = GetClientRect(cover, &mut area);
        let color = |color: kit::Color| COLORREF(blue_first(color.rgb));
        let ground = CreateSolidBrush(color(theme::page()));
        FillRect(to, &area, ground);
        let _ = DeleteObject(ground.into());
        let font = CreateFontW(-(GetDpiForWindow(cover) as i32 * 16 / 96), 0, 0, 0, FW_SEMIBOLD.0 as i32, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        let before = SelectObject(to, font.into());
        SetTextColor(to, color(theme::ink()));
        SetBkMode(to, TRANSPARENT);
        let mut words: Vec<u16> = "Connecting\u{2026}".encode_utf16().collect();
        DrawTextW(to, &mut words, &mut area, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(to, before);
        let _ = DeleteObject(font.into());
        let _ = EndPaint(cover, &paint);
    }
    LRESULT(0)
}

fn blue_first(colour: u32) -> u32 {
    (colour & 0xFF) << 16 | colour & 0xFF00 | colour >> 16 & 0xFF
}

fn hear(kind: usize, more: i32) {
    match kind {
        0 => if let Some(cover) = SESSION.with_borrow(|session| session.as_ref().map(|session| session.cover)) {
            let _ = unsafe { ShowWindow(cover, SW_HIDE) };
        },
        4 => {
            SESSION.with_borrow_mut(|session| if let Some(session) = session { session.is_full = more != 0 });
            resize();
        }
        1 => SESSION.with_borrow_mut(|session| if let Some(session) = session {
            session.is_signed_in = true;
            kit::far::remember(&session.wish.pc, &session.wish.user);
            // The window may have changed meanwhile.
            unsafe { SetTimer(Some(session.window), SETTLED, PATIENCE, None) };
        }),
        2 => finish(more),
        3 => if let Some(window) = SESSION.with_borrow(|session| session.as_ref().map(|session| session.window)) {
            let _ = unsafe { ShowWindow(window, SW_MINIMIZE) };
        },
        _ => {}
    }
}

fn words_in(value: &VARIANT) -> Option<String> {
    let value = unsafe { &value.Anonymous.Anonymous };
    (value.vt == VT_BSTR).then(|| unsafe { value.Anonymous.bstrVal.to_string() })
}

/// In few words where the reason is a common one, and otherwise in those of Windows.
fn reason(why: i32, words: &str) -> String {
    let own = match why {
        260 | 520 => "No PC with this name was found",
        264 | 516 | 772 | 1028 => "The other PC does not answer. Maybe it is switched off, or does not allow this.",
        2308 => "The connection was lost",
        _ => "",
    };
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if !own.is_empty() { own.into() } else if words.is_empty() { format!("The connection ended ({why})") } else { words }
}

/// Somebody wanted it to end, on this side or the other: closed, signed out, or taken over from elsewhere.
const WANTED: [i32; 3] = [0, 1, 2];
/// Signed out, by hand.
const SIGNED_OUT: i32 = 12;

fn finish(why: i32) {
    let more = client_of(|client| client.get("ExtendedDisconnectReason").and_then(|value| i32::try_from(&value))).and_then(Result::ok).unwrap_or(0);
    let words = client_of(|client| client.call("GetErrorDescription", &[why.into(), more.into()])).and_then(Result::ok).and_then(|words| words_in(&words)).unwrap_or_default();
    let Some(session) = SESSION.take() else { return };
    let was_wanted = WANTED.contains(&why) || more == SIGNED_OUT;
    let _ = unsafe { DestroyWindow(session.window) };
    if let Some(done) = session.done {
        done((!was_wanted).then(|| reason(why, &words)));
    }
}

/// The desktop over there gets the size of the window here.
fn resize() {
    let Some((window, before, is_ready, is_full)) = SESSION.with_borrow(|session| session.as_ref().map(|session| (session.window, session.size, session.is_signed_in, session.is_full))) else { return };
    let size = unsafe { wanted_size(window, is_full) };
    if size == before || !is_ready {
        return;
    }
    let (w, h) = (size.0 as u32, size.1 as u32);
    let told = [w, h, w, h, 0, percent(window), 100].map(VARIANT::from);
    if client_of(|client| client.call("UpdateSessionDisplaySettings", &told)).is_some_and(|told| told.is_ok()) {
        SESSION.with_borrow_mut(|session| if let Some(session) = session { session.size = size });
    }
}

fn close(window: HWND) {
    // Before it is connected there is nobody to say goodbye to, and no news of an end.
    let is_open = client_of(|client| client.get("Connected").and_then(|value| i32::try_from(&value))).and_then(Result::ok).unwrap_or(0) != 0;
    let has_begun = is_open && client_of(|client| client.call("Disconnect", &[])).is_some_and(|told| told.is_ok());
    if !has_begun {
        let _ = unsafe { PostMessageW(Some(window), NEWS, WPARAM(2), LPARAM(1)) };
    }
}

extern "system" fn answer(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let parts = || SESSION.with_borrow(|session| session.as_ref().map(|session| [session.host, session.cover]));
    unsafe {
        match message {
            NEWS => hear(w.0, l.0 as i32),
            WM_CLOSE => close(window),
            WM_SETFOCUS => if let Some([host, _]) = parts() {
                let _ = SetFocus(GetWindow(host, GW_CHILD).ok().or(Some(host)));
            },
            WM_SIZE if w.0 as u32 != SIZE_MINIMIZED => {
                parts().into_iter().flatten().for_each(|part| fit(window, part));
                SetTimer(Some(window), SETTLED, PATIENCE, None);
            }
            WM_TIMER if w.0 == SETTLED => {
                let _ = KillTimer(Some(window), SETTLED);
                resize();
            }
            WM_DPICHANGED => {
                let area = *(l.0 as *const RECT);
                let _ = SetWindowPos(window, None, area.left, area.top, area.right - area.left, area.bottom - area.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_end_has_words() {
        assert!(reason(516, "Remote Desktop can't\r\nconnect").starts_with("The other PC"));
        assert_eq!(reason(7, " Too\r\n many "), "Too many");
        assert_eq!(reason(7, ""), "The connection ended (7)");
        assert_eq!(blue_first(0x112233), 0x332211);
    }
}
