//! Programs that run as administrator, installers above all, ask the desktop to start something with the user's own
//! rights. Windows keeps a list of whom to ask for that, and without Explorer the suite's desktop is in it.

use kit::Win;
use std::thread::JoinHandle;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Controls::TBBUTTON;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Thousandths of a second between two looks at the list.
const LOOK: u32 = 20_000;

/// Has a thread of its own, because starting a program can take seconds.
pub struct Reception {
    thread: Option<(u32, JoinHandle<()>)>,
}

impl Reception {
    pub fn new(desktop: Win) -> Self {
        let window = desktop.hwnd.0 as isize;
        let (send, receive) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let _ = send.send(GetCurrentThreadId());
            let _ = serve(HWND(window as *mut _));
            CoUninitialize();
        });
        Self { thread: receive.recv().ok().map(|id| (id, thread)) }
    }
}

impl Drop for Reception {
    fn drop(&mut self) {
        if let Some((id, thread)) = self.thread.take() {
            if unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok() {
                let _ = thread.join();
            }
        }
    }
}

unsafe fn serve(window: HWND) -> Result<()> {
    let view: IShellView = SHGetDesktopFolder()?.CreateViewObject(window)?;
    let desk: IDispatch = Desk { window, view }.into();
    let mut entry = Entry::new(&desk, window)?;
    SetTimer(None, 0, LOOK, None);
    let mut message = MSG::default();
    while GetMessageW(&mut message, None, 0, 0).0 > 0 {
        if message.message == WM_TIMER && !entry.is_there() {
            if let Ok(again) = Entry::new(&desk, window) {
                entry = again;
            }
        }
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    entry.list.Revoke(entry.cookie)
}

/// The desktop's line in Windows' list. The list is a program like any other, and once that ends, it begins empty.
struct Entry {
    list: IShellWindows,
    cookie: i32,
}

impl Entry {
    unsafe fn new(desk: &IDispatch, window: HWND) -> Result<Self> {
        let list: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let place = VARIANT::from(CSIDL_DESKTOP as i32);
        let _ = list.RegisterPending(GetCurrentThreadId() as i32, &place, &VARIANT::default(), SWC_DESKTOP);
        let cookie = list.Register(desk, window.0 as i32, SWC_DESKTOP)?;
        let _ = list.OnNavigate(cookie, &place);
        Ok(Self { list, cookie })
    }

    unsafe fn is_there(&self) -> bool {
        self.list.Count().is_ok()
    }
}

/// What programs go through to get to the view, which is Windows' own and does the starting.
#[implement(IDispatch, IServiceProvider, IShellBrowser)]
struct Desk {
    window: HWND,
    view: IShellView,
}

/// Methods that belong to these interfaces but that nobody asks a desktop for.
macro_rules! unsupported {
    ($($name:ident($($kind:ty),*) $(-> $result:ty)?;)*) => {
        $(fn $name(&self $(, _: $kind)*) -> Result<unsupported!(@ $($result)?)> { Err(E_NOTIMPL.into()) })*
    };
    (@) => { () };
    (@ $result:ty) => { $result };
}

impl IServiceProvider_Impl for Desk_Impl {
    fn QueryService(&self, _: *const GUID, kind: *const GUID, out: *mut *mut std::ffi::c_void) -> Result<()> {
        let me: IShellBrowser = self.to_interface();
        unsafe { me.query(kind, out).ok() }
    }
}

impl IOleWindow_Impl for Desk_Impl {
    fn GetWindow(&self) -> Result<HWND> {
        Ok(self.window)
    }

    unsupported! { ContextSensitiveHelp(BOOL); }
}

impl IShellBrowser_Impl for Desk_Impl {
    fn QueryActiveShellView(&self) -> Result<IShellView> {
        Ok(self.view.clone())
    }

    unsupported! {
        InsertMenusSB(HMENU, *mut OLEMENUGROUPWIDTHS);
        SetMenuSB(HMENU, isize, HWND);
        RemoveMenusSB(HMENU);
        SetStatusTextSB(&PCWSTR);
        EnableModelessSB(BOOL);
        TranslateAcceleratorSB(*const MSG, u16);
        BrowseObject(*const Common::ITEMIDLIST, u32);
        GetViewStateStream(u32) -> IStream;
        GetControlWindow(u32) -> HWND;
        SendControlMsg(u32, u32, WPARAM, LPARAM, *mut LRESULT);
        OnViewWindowActive(Ref<IShellView>);
        SetToolbarItems(*const TBBUTTON, u32, u32);
    }
}

impl IDispatch_Impl for Desk_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }

    unsupported! {
        GetTypeInfo(u32, u32) -> ITypeInfo;
        GetIDsOfNames(*const GUID, *const PCWSTR, u32, u32, *mut i32);
        Invoke(i32, *const GUID, u32, DISPATCH_FLAGS, *const DISPPARAMS, *mut VARIANT, *mut EXCEPINFO, *mut u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;

    /// Signs up as the desktop, so not on a computer somebody is using.
    #[test]
    #[ignore]
    fn others_find_the_desktop() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
        let reception = Reception::new(Win { hwnd: unsafe { GetDesktopWindow() } });
        std::thread::sleep(std::time::Duration::from_secs(1));
        let windows: IShellWindows = unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).unwrap() };
        let (mut window, nothing) = (0, VARIANT::default());
        let desktop = unsafe { windows.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &nothing, SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH) };
        let browser: IShellBrowser = unsafe { desktop.expect("Windows knows the desktop").cast::<IServiceProvider>().unwrap().QueryService(&SID_STopLevelBrowser).unwrap() };
        let view: IShellFolderViewDual = unsafe { browser.QueryActiveShellView().unwrap().GetItemObject::<IDispatch>(SVGIO_BACKGROUND).unwrap().cast().unwrap() };
        assert!(unsafe { view.Application() }.unwrap().cast::<IShellDispatch2>().is_ok());
        drop(reception);
        let next = unsafe { windows.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &nothing, SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH) };
        assert!(next.is_err() || window != unsafe { GetDesktopWindow() }.0 as i32, "it is still in the list");
    }
}
