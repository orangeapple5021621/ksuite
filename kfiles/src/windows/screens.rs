//! Names screens and windows to those who ask Explorer for them. Discord, recorders and the like may only capture
//! something after Windows has asked there what it is, and Windows 11's service for that falls over without an answer.

use std::ffi::c_void;
use std::sync::mpsc::{channel, Sender};
use std::thread::JoinHandle;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::EnumerableObjectCollection;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Explorer's "ImmersiveShell", and the one of its services that knows the screens. The others go by their interface.
const SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
const SCREENS: GUID = GUID::from_u128(0x47094E3A_0CF2_430F_806F_CF9E4F0F12DD);
/// The usual size of text and apps, in dots per inch.
const DPI: u32 = 96;

type Word = *mut c_void;

/// An interface with its questions in Windows' order. All of them have room for two words, and those without an
/// answer were never seen asked. Whoever wants to hear of changes is told that this is fine, but nothing after that:
/// Windows sees by itself when something captured is gone.
macro_rules! questions {
    ($id:literal $name:ident $trait:ident for $object:ident { $($question:ident $(: $answer:expr)?;)* }) => {
        #[interface($id)]
        unsafe trait $name: IUnknown {
            $(fn $question(&self, first: Word, second: Word) -> HRESULT;)*
        }

        impl $trait for $object {
            $(unsafe fn $question(&self, _first: Word, _second: Word) -> HRESULT {
                questions!(@ self _first _second $($answer)?)
            })*
        }
    };
    (@ $me:ident $first:ident $second:ident) => { E_NOTIMPL };
    (@ $me:ident $first:ident $second:ident $answer:expr) => {{
        let answer: fn(&Self, Word, Word) -> HRESULT = $answer;
        answer($me, $first, $second)
    }};
}

questions! {
    "4D4C1E64-E410-4FAA-BAFA-59CA069BFEC2" IScreens IScreens_Impl for Screens_Impl {
        count: |_, out, _| give(out, handles().len() as u32);
        connected: |_, out, _| give(out, handles().len() as u32);
        at: |_, index, out| give_screen(out, handles().get(index as u32 as usize).copied());
        of: |_, handle, out| give_screen(out, Some(HMONITOR(handle)));
        numbered: |_, number, out| give_screen(out, (number as u32 as usize).checked_sub(1).and_then(|index| handles().get(index).copied()));
        proxy; service; service_of_number; service_of_window; service_of_point; next;
        all: |_, out, _| give_list(out, handles().into_iter().map(|handle| IScreen::from(Screen(handle)).into()));
        filter; free1; free2; free3; free4; free5; free6; free7; free8;
    }
}

questions! {
    "7C7A3E75-4362-4D12-860D-68EE72909F83" IScreensNews IScreensNews_Impl for Screens_Impl {
        listen: |_, _, ticket| give(ticket, 1u32);
        forget: |_, _, _| S_OK;
        free1; free2; free3; free4; free5; free6; free7; free8;
    }
}

questions! {
    "880B26F8-9197-43D0-8045-8702D0D72000" IScreen IScreen_Impl for Screen_Impl {
        number: |me, out, _| give(out, handles().iter().position(|handle| *handle == me.0).map_or(0, |index| index as u32 + 1));
        connect;
        handle: |me, out, _| give(out, me.0);
        is_connected: |me, out, _| give(out, BOOL::from(about(me.0).is_some()));
        is_main: |me, out, _| give(out, BOOL::from(about(me.0).is_some_and(|about| about.dwFlags & MONITORINFOF_PRIMARY != 0)));
        trust: |_, out, _| give(out, 0u32);
        area: |me, out, _| about(me.0).map_or(E_FAIL, |about| give(out, about.rcMonitor));
        turn: |_, out, _| give(out, 0u32);
        free_area: |me, out, _| about(me.0).map_or(E_FAIL, |about| give(out, about.rcWork));
        is_same;
        trust_again: |_, out, _| give(out, 0u32);
        dpi: |me, across, down| {
            let dpi = (kit::scale::of_monitor(me.0) * DPI as f32).round() as u32;
            let _ = give(across, dpi);
            give(down, dpi)
        };
        filter; free1; free2; free3; free4; free5; free6; free7; free8;
    }
}

questions! {
    "1841C6D7-4F9D-42C0-AF41-8747538F10E5" IWindows IWindows_Impl for Windows_Impl {
        all: |_, out, _| give_list(out, windows().into_iter().map(|window| IView::from(View(window)).into()));
        by_order: |_, out, _| give_list(out, windows().into_iter().map(|window| IView::from(View(window)).into()));
        of_app;
        of: |_, window, out| {
            if unsafe { IsWindow(Some(HWND(window))) }.as_bool() {
                return give(out, IView::from(View(HWND(window))).into_raw());
            }
            nothing(out, TYPE_E_ELEMENTNOTFOUND)
        };
        of_program; of_id; in_focus; behind_focus; refresh;
        listen: |_, _, ticket| give(ticket, 1u32);
        forget: |_, _, _| S_OK;
        free1; free2; free3; free4; free5; free6; free7; free8;
    }
}

questions! {
    "372E1D3B-38D3-42E4-A15B-8AB2B178F513" IView IView_Impl for View_Impl {
        kinds; class; trust;
        focus; switch; back;
        window: |me, out, _| give(out, me.0);
        screen: |me, out, _| give_screen(out, Some(unsafe { MonitorFromWindow(me.0, MONITOR_DEFAULTTONEAREST) }));
        visibility; cloak; position; set_position; insert_after; frame; app; set_app; is_app; state; set_state; neediness;
        used; set_used; desktop; set_desktop;
        in_switchers: |_, out, _| give(out, 1u32);
        set_in_switchers; scale; takes_input; policy; set_policy; limits; limits_for_dpi; set_limits; limits_changed; act;
        in_tray; in_high_band; splash; flash; root; owners; company; mirrored;
        free1; free2; free3; free4; free5; free6; free7; free8; free9; free10; free11; free12; free13; free14; free15; free16;
        free17; free18; free19; free20; free21; free22; free23; free24; free25; free26; free27; free28; free29; free30; free31;
    }
}

questions! {
    "F3527610-C76D-4316-AC8E-28651ACF3DF3" IViewWindow IViewWindow_Impl for View_Impl {
        window: |me, out, _| give(out, me.0);
        free1; free2; free3; free4; free5; free6; free7; free8;
    }
}

questions! {
    "4FDA780A-ACD2-41F7-B4F2-EBE674C9BF2A" IDesktops IDesktops_Impl for Desktops_Impl {
        current: |_, out, _| give(out, 0u32);
        first; second; third; fourth; fifth;
        listen: |_, _, ticket| give(ticket, 1u32);
        forget: |_, _, _| S_OK;
        free1; free2; free3; free4; free5; free6; free7; free8; free9; free10; free11; free12; free13; free14; free15; free16;
    }
}

fn give<T>(out: Word, value: T) -> HRESULT {
    unsafe { out.cast::<T>().write(value) };
    S_OK
}

fn nothing(out: Word, why: HRESULT) -> HRESULT {
    let _ = give(out, std::ptr::null_mut::<c_void>());
    why
}

fn give_screen(out: Word, handle: Option<HMONITOR>) -> HRESULT {
    match handle.filter(|handle| about(*handle).is_some()) {
        Some(handle) => give(out, IScreen::from(Screen(handle)).into_raw()),
        None => nothing(out, E_INVALIDARG),
    }
}

fn give_list(out: Word, things: impl Iterator<Item = IUnknown>) -> HRESULT {
    let list = || -> Result<IObjectArray> {
        let list: IObjectCollection = unsafe { CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER) }?;
        things.map(|thing| unsafe { list.AddObject(&thing) }).collect::<Result<()>>()?;
        list.cast()
    };
    list().map_or_else(|problem| nothing(out, problem.code()), |list| give(out, list.into_raw()))
}

#[implement(IScreens, IScreensNews)]
struct Screens;

#[implement(IScreen)]
struct Screen(HMONITOR);

#[implement(IWindows)]
struct Windows;

#[implement(IView, IViewWindow)]
struct View(HWND);

#[implement(IDesktops)]
struct Desktops;

/// Windows finds the desktop by this for as long as it is there. Nobody who asks has to wait for the desktop itself.
pub struct Sign {
    done: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Sign {
    pub fn new() -> Self {
        let (done, wait) = channel();
        let thread = std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let maker: IClassFactory = Maker.into();
            // Not possible while Explorer has it, and not needed then.
            if let Ok(cookie) = CoRegisterClassObject(&SHELL, &maker, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) {
                let _ = wait.recv();
                let _ = CoRevokeClassObject(cookie);
            }
            CoUninitialize();
        });
        Self { done: Some(done), thread: Some(thread) }
    }
}

impl Drop for Sign {
    fn drop(&mut self) {
        drop(self.done.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[implement(IClassFactory)]
struct Maker;

impl IClassFactory_Impl for Maker_Impl {
    fn CreateInstance(&self, _: Ref<IUnknown>, kind: *const GUID, out: *mut Word) -> Result<()> {
        unsafe { IServiceProvider::from(Shell).query(kind, out).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

#[implement(IServiceProvider)]
struct Shell;

impl IServiceProvider_Impl for Shell_Impl {
    fn QueryService(&self, service: *const GUID, kind: *const GUID, out: *mut Word) -> Result<()> {
        let answer: IUnknown = match unsafe { *service } {
            SCREENS => IScreens::from(Screens).into(),
            IWindows::IID => IWindows::from(Windows).into(),
            IDesktops::IID => IDesktops::from(Desktops).into(),
            _ => return nothing(out.cast(), E_NOINTERFACE).ok(),
        };
        unsafe { answer.query(kind, out).ok() }
    }
}

fn about(screen: HMONITOR) -> Option<MONITORINFO> {
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(screen, &mut about) }.as_bool().then_some(about)
}

/// All screens, the main one first.
fn handles() -> Vec<HMONITOR> {
    unsafe extern "system" fn add(screen: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
        (*(all.0 as *mut Vec<HMONITOR>)).push(screen);
        true.into()
    }
    let mut all: Vec<HMONITOR> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut all as isize)) };
    all.sort_by_key(|screen| about(*screen).is_none_or(|about| about.dwFlags & MONITORINFOF_PRIMARY == 0));
    all
}

/// The windows that have a place on the taskbar, the topmost first.
fn windows() -> Vec<HWND> {
    unsafe extern "system" fn add(window: HWND, all: LPARAM) -> BOOL {
        let style = WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32);
        let aside = style.contains(WS_EX_TOOLWINDOW) || style.contains(WS_EX_NOACTIVATE) || GetWindow(window, GW_OWNER).is_ok_and(|owner| IsWindowVisible(owner).as_bool());
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
        if IsWindowVisible(window).as_bool() && cloaked == 0 && (!aside || style.contains(WS_EX_APPWINDOW)) {
            (*(all.0 as *mut Vec<HWND>)).push(window);
        }
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut all as isize)) };
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;

    #[test]
    fn a_screen_knows_itself() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (screens, main) = (IScreens::from(Screens), handles()[0]);
        let (mut count, mut one, mut handle, mut area, mut is) = (0u32, null_mut::<c_void>(), HMONITOR::default(), RECT::default(), BOOL(0));
        unsafe {
            assert!(screens.count((&raw mut count).cast(), null_mut()) == S_OK && count as usize == handles().len());
            assert_eq!(screens.of(main.0, (&raw mut one).cast()), S_OK);
            let screen = IScreen::from_raw(one);
            assert!(screen.handle((&raw mut handle).cast(), null_mut()) == S_OK && handle == main);
            assert!(screen.area((&raw mut area).cast(), null_mut()) == S_OK && area.right > area.left);
            assert!(screen.is_main((&raw mut is).cast(), null_mut()) == S_OK && is.as_bool());
            assert!(screens.of(4 as Word, (&raw mut one).cast()) == E_INVALIDARG && one.is_null());
            assert_eq!(screens.all((&raw mut one).cast(), null_mut()), S_OK);
            assert_eq!(IObjectArray::from_raw(one).GetCount().unwrap(), count);
        }
    }

    /// Stands in for Explorer for a moment, so only where that does not run.
    #[test]
    #[ignore]
    fn windows_finds_the_screens() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
        let _sign = Sign::new();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let shell: IServiceProvider = unsafe { CoCreateInstance(&SHELL, None, CLSCTX_LOCAL_SERVER).unwrap() };
        let screens: IScreens = unsafe { shell.QueryService(&SCREENS) }.unwrap();
        let mut count = 0u32;
        assert!(unsafe { screens.count((&raw mut count).cast(), null_mut()) } == S_OK && count >= 1);
        std::thread::sleep(std::time::Duration::from_secs(std::env::var("STAY").ok().and_then(|stay| stay.parse().ok()).unwrap_or(0)));
    }
}
