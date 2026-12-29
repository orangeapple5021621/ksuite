//! The web page inside the window, run by the WebView2 engine that comes with Windows.

use crate::look::Look;
use kit::settings::Settings;
use kit::Win;
use std::cell::RefCell;
use std::path::Path;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, Result, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, E_POINTER, RECT};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_F4, VK_F5};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNORMAL, WM_APP, WM_CLOSE};

/// Posted to the window: the page can be taken, was loaded, could not be loaded, or was pressed.
pub const READY: u32 = WM_APP + 20;
pub const LOADED: u32 = WM_APP + 21;
pub const LOST: u32 = WM_APP + 22;
pub const MINIMISE: u32 = WM_APP + 23;
pub const MAXIMISE: u32 = WM_APP + 24;

/// Turns off parts of the browser that a single page never needs, and keeps networking
/// and sound in the main process instead of a process each.
const FLAGS: &str = "--enable-features=NetworkServiceInProcess2 \
    --disable-features=AudioServiceOutOfProcess,Translate,MediaRouter,OptimizationHints,\
    AutofillServerCommunication,SpareRendererForSitePerProcess,msEdgeShopping,EdgeCollections \
    --process-per-site --renderer-process-limit=1 --disable-breakpad --disable-domain-reliability \
    --force-prefers-reduced-motion";

/// Signing in with one of these opens a small window that has to stay connected to the page.
const SIGN_IN: [&str; 4] = ["accounts.spotify.com", "accounts.google.com", "www.facebook.com", "appleid.apple.com"];

thread_local! {
    static MADE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

pub struct Page {
    controller: ICoreWebView2Controller,
    view: ICoreWebView2,
}

/// Starts the engine and posts `READY` or `LOST`.
pub fn open(win: Win, folder: &Path, look: &Look) {
    if start(win, folder, look).is_err() {
        win.post(LOST, 0, 0);
    }
}

pub fn take() -> Option<Page> {
    MADE.take()
}

fn start(win: Win, folder: &Path, look: &Look) -> Result<()> {
    let settings = Settings::load();
    let still = if settings.text("spotify graphics card") == "no" { " --disable-gpu" } else { "" };
    let (script, back) = (HSTRING::from(script(look)), look.back.rgb);
    let options: ICoreWebView2EnvironmentOptions = CoreWebView2EnvironmentOptions::default().into();
    let prepare = move |controller: Option<ICoreWebView2Controller>| {
        let page = Page::new(win, controller.ok_or(E_POINTER)?, &script, back)?;
        MADE.set(Some(page));
        win.post(READY, 0, 0);
        Ok(())
    };
    let or_lost = move |result: Result<()>| {
        if result.is_err() {
            win.post(LOST, 0, 0);
        }
        Ok(())
    };
    unsafe {
        options.SetAdditionalBrowserArguments(&HSTRING::from(format!("{FLAGS}{still}")))?;
        let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |code, environment| {
            let made = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |code, controller| {
                or_lost(code.and_then(|_| prepare(controller)))
            }));
            let environment = code.and_then(|_| environment.ok_or(E_POINTER.into()));
            or_lost(environment.and_then(|e| e.CreateCoreWebView2Controller(win.hwnd, &made)))
        }));
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(folder.as_os_str()), &options, &made)
    }
}

fn script(look: &Look) -> String {
    let (name, css, window) = (look.name, quoted(&look.css), quoted(include_str!("window.css")));
    format!("(() => {{ const LOOK = \"{name}\", PAGE_CSS = {css}, WINDOW_CSS = {window};\n{}\n}})();", include_str!("page.js"))
}

/// A text as JavaScript writes it, whatever stands in it.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for letter in text.chars() {
        match letter {
            '"' | '\\' => out.extend(['\\', letter]),
            '\n' => out.push_str("\\n"),
            '\r' | '\u{2028}' | '\u{2029}' => {}
            _ => out.push(letter),
        }
    }
    out + "\""
}

/// Reads one of the engine's texts and frees it.
fn read(fill: impl FnOnce(*mut PWSTR) -> Result<()>) -> Result<String> {
    let mut text = PWSTR::null();
    fill(&mut text)?;
    Ok(take_pwstr(text))
}

fn host_of(address: &str) -> &str {
    let rest = address.split_once("://").map_or("", |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit('@').next().unwrap_or_default()
}

impl Page {
    fn new(win: Win, controller: ICoreWebView2Controller, script: &HSTRING, back: u32) -> Result<Self> {
        unsafe {
            let view = controller.CoreWebView2()?;
            let [_, r, g, b] = back.to_be_bytes();
            controller.cast::<ICoreWebView2Controller2>()?.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: r, G: g, B: b })?;
            let settings: ICoreWebView2Settings9 = view.Settings()?.cast()?;
            settings.SetIsNonClientRegionSupportEnabled(true)?;
            settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetIsSwipeNavigationEnabled(false)?;
            settings.SetIsPasswordAutosaveEnabled(false)?;
            let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(())));
            view.AddScriptToExecuteOnDocumentCreated(script, &done)?;
            let page = Self { controller, view };
            page.listen(win)?;
            Ok(page)
        }
    }

    unsafe fn listen(&self, win: Win) -> Result<()> {
        let mut token = 0;
        let pressed = WebMessageReceivedEventHandler::create(Box::new(move |_, message| {
            let Some(message) = message else { return Ok(()) };
            match read(|text| message.TryGetWebMessageAsString(text))?.as_str() {
                "minimise" => win.post(MINIMISE, 0, 0),
                "maximise" => win.post(MAXIMISE, 0, 0),
                "close" => win.post(WM_CLOSE, 0, 0),
                _ => {}
            }
            Ok(())
        }));
        self.view.add_WebMessageReceived(&pressed, &mut token)?;

        let arrived = NavigationCompletedEventHandler::create(Box::new(move |_, about| {
            let Some(about) = about else { return Ok(()) };
            let (mut fine, mut why) = (BOOL::default(), COREWEBVIEW2_WEB_ERROR_STATUS::default());
            about.IsSuccess(&mut fine)?;
            about.WebErrorStatus(&mut why)?;
            if fine.as_bool() {
                win.post(LOADED, 0, 0);
            } else if why != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                win.post(LOST, 0, 0);
            }
            Ok(())
        }));
        self.view.add_NavigationCompleted(&arrived, &mut token)?;

        // Links to other sites open in the user's own browser.
        let asked = NewWindowRequestedEventHandler::create(Box::new(move |view, request| {
            let Some(request) = request else { return Ok(()) };
            let address = read(|text| request.Uri(text))?;
            let host = host_of(&address);
            if SIGN_IN.contains(&host) {
                return Ok(());
            }
            request.SetHandled(true)?;
            let target = HSTRING::from(&address);
            if host == "open.spotify.com" {
                return view.map_or(Ok(()), |view| view.Navigate(&target));
            }
            if address.starts_with("https://") || address.starts_with("http://") {
                ShellExecuteW(None, None, &target, None, None, SW_SHOWNORMAL);
            }
            Ok(())
        }));
        self.view.add_NewWindowRequested(&asked, &mut token)?;

        // The page sometimes offers to hand over to the installed app.
        let handing_over = LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, request| {
            request.map_or(Ok(()), |request| request.SetCancel(true))
        }));
        self.view.cast::<ICoreWebView2_18>()?.add_LaunchingExternalUriScheme(&handing_over, &mut token)?;

        let failed = ProcessFailedEventHandler::create(Box::new(move |view, about| {
            let (Some(view), Some(about)) = (view, about) else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            about.ProcessFailedKind(&mut kind)?;
            match kind {
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => win.post(LOST, 0, 0),
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => view.Reload()?,
                _ => {}
            }
            Ok(())
        }));
        self.view.add_ProcessFailed(&failed, &mut token)?;

        let view = self.view.clone();
        let keys = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, press| {
            let Some(press) = press else { return Ok(()) };
            let (mut kind, mut key) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
            press.KeyEventKind(&mut kind)?;
            press.VirtualKey(&mut key)?;
            if kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN && key == VK_F4.0 as u32 {
                press.SetHandled(true)?;
                win.post(WM_CLOSE, 0, 0);
            } else if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && key == VK_F5.0 as u32 {
                press.SetHandled(true)?;
                view.Reload()?;
            }
            Ok(())
        }));
        self.controller.add_AcceleratorKeyPressed(&keys, &mut token)
    }

    pub fn go(&self, address: &str) {
        let _ = unsafe { self.view.Navigate(&HSTRING::from(address)) };
    }

    pub fn place(&self, area: RECT) {
        let _ = unsafe { self.controller.SetBounds(area) };
    }

    pub fn moved(&self) {
        let _ = unsafe { self.controller.NotifyParentWindowPositionChanged() };
    }

    pub fn show(&self, on: bool) {
        let _ = unsafe { self.controller.SetIsVisible(on) };
    }

    pub fn focus(&self) {
        let _ = unsafe { self.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
    }

    /// Gives memory back while nobody is using the page. Music plays on.
    pub fn rest(&self, on: bool) {
        let level = if on { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
        let _ = self.view.cast::<ICoreWebView2_19>().and_then(|view| unsafe { view.SetMemoryUsageTargetLevel(level) });
    }

    /// Takes what is not in use right now out of memory, in every process of the engine. What is
    /// still needed comes straight back.
    pub fn trim(&self) {
        let _ = self.processes().map(|ids| ids.into_iter().for_each(trim));
    }

    fn processes(&self) -> Result<Vec<u32>> {
        unsafe {
            let list = self.view.cast::<ICoreWebView2_2>()?.Environment()?.cast::<ICoreWebView2Environment8>()?.GetProcessInfos()?;
            let (mut count, mut ids) = (0, Vec::new());
            list.Count(&mut count)?;
            for i in 0..count {
                let mut id = 0;
                list.GetValueAtIndex(i)?.ProcessId(&mut id)?;
                ids.push(id as u32);
            }
            Ok(ids)
        }
    }

    pub fn close(self) {
        let _ = unsafe { self.controller.Close() };
    }

    /// Saves what the page looks like, then runs `done`.
    pub fn picture(&self, path: String, done: impl FnOnce() + 'static) {
        let taken = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, answer| {
            let data = answer.split('"').nth(3).map(decode).unwrap_or_default();
            let _ = std::fs::write(path, data);
            done();
            Ok(())
        }));
        let (method, options) = (HSTRING::from("Page.captureScreenshot"), HSTRING::from(r#"{"format":"png"}"#));
        let _ = unsafe { self.view.CallDevToolsProtocolMethod(&method, &options, &taken) };
    }
}

fn trim(id: u32) {
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, id) {
            let _ = SetProcessWorkingSetSize(process, usize::MAX, usize::MAX);
            let _ = CloseHandle(process);
        }
    }
}

/// Base64.
fn decode(text: &str) -> Vec<u8> {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let places: Vec<u32> = text.bytes().filter_map(|b| LETTERS.iter().position(|l| *l == b)).map(|p| p as u32).collect();
    let groups = places.chunks(4).flat_map(|group| {
        let all = group.iter().fold(0, |all, place| all << 6 | place) << (6 * (4 - group.len()));
        (0..group.len() - 1).map(move |i| (all >> (16 - 8 * i)) as u8)
    });
    groups.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_give_their_real_host() {
        assert_eq!(host_of("https://accounts.google.com/o/oauth2?x=1"), "accounts.google.com");
        assert_eq!(host_of("https://accounts.google.com@evil.example/login"), "evil.example");
        assert_eq!(host_of("https://evil.example?https://accounts.google.com/"), "evil.example");
        assert_eq!(host_of("spotify:track:1"), "");
    }

    #[test]
    fn base64_comes_back_whole() {
        assert_eq!(decode("SGVsbG8="), b"Hello");
        assert_eq!(decode("SGVsbG8h"), b"Hello!");
        assert_eq!(decode("SA=="), b"H");
        assert!(decode("").is_empty());
    }

    #[test]
    fn styles_arrive_in_the_script_as_they_are() {
        assert_eq!(quoted("a \"b\" \\21C4\r\n`${c}`"), r#""a \"b\" \\21C4\n`${c}`""#);
        for css in [include_str!("page.css"), include_str!("custom.css"), include_str!("window.css")] {
            assert_eq!(css.matches('{').count(), css.matches('}').count());
        }
    }
}
