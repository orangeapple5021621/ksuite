//! Whatever program wants a folder window, Windows asks one class for it. For this user it takes the class
//! below instead, so it starts Files and Explorer's own window is never made.

use crate::native::shell::Entry;
use kpick::place::Place;
use std::cell::RefCell;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Also in `kshell/src/claims.rs`, which tells Windows about it.
const OURS: GUID = GUID::from_u128(0x9f471958_d157_400f_a918_a6459f31605d);
/// A class of Explorer that does the same as the one Windows asks. It still shows the Control Panel.
const EXPLORER: GUID = GUID::from_u128(0xceff45ee_c862_41de_aee2_a022c81eda92);

#[interface("ff9ce68e-060d-4120-81f9-f3061c703225")]
unsafe trait IExplorerHost: IUnknown {
    unsafe fn show(&self, place: *const ITEMIDLIST, flags: u32, at: POINT, show: i32, owner: HWND, site: *mut c_void, handshake: *mut c_void) -> HRESULT;
    unsafe fn show_at(&self, place: *const ITEMIDLIST, flags: u32, area: *const RECT, show: i32) -> HRESULT;
}

#[interface("7080b61c-7b9a-4910-9281-8f4b980ce39f")]
unsafe trait IExplorerHost2: IUnknown {
    unsafe fn show_with_tabs(&self, place: *const ITEMIDLIST, items: *mut c_void, area: *const RECT, show: i32, more: i32) -> HRESULT;
}

/// Set in the flags when the place is to be pointed out in its folder.
const POINT_OUT: u32 = 4;

/// What Windows wants to be shown.
pub struct Wanted {
    pub place: Place,
    /// Whether it is to be pointed out in its folder.
    pub is_pointed_out: bool,
    /// The address of the folder, as the program that waits for the window has written it.
    pub folder: Entry,
}

thread_local! {
    static WANTED: RefCell<Option<Wanted>> = const { RefCell::new(None) };
}

#[implement(IExplorerHost, IExplorerHost2, Agile = false)]
struct Host;

/// Returns false if only Explorer can show this place.
unsafe fn take(address: *const ITEMIDLIST, flags: u32) -> bool {
    let place = SHCreateItemFromIDList::<IShellItem>(address).map_or(Place::Start, |item| Place::of(&item));
    let ours = !matches!(place, Place::Panel(_) | Place::Other);
    let (is_pointed_out, folder) = (flags & POINT_OUT != 0, Entry(ILClone(address)));
    if is_pointed_out {
        let _ = ILRemoveLastID(Some(folder.0));
    }
    WANTED.set(Some(Wanted { place, is_pointed_out, folder }));
    ours
}

unsafe fn explorer<T: Interface>() -> Result<T> {
    let host: IUnknown = CoCreateInstance(&EXPLORER, None, CLSCTX_LOCAL_SERVER)?;
    let _ = CoAllowSetForegroundWindow(&host, None);
    host.cast()
}

impl IExplorerHost_Impl for Host_Impl {
    unsafe fn show(&self, place: *const ITEMIDLIST, flags: u32, at: POINT, show: i32, owner: HWND, site: *mut c_void, handshake: *mut c_void) -> HRESULT {
        if take(place, flags) {
            return S_OK;
        }
        explorer::<IExplorerHost>().map_or_else(|error| error.code(), |host| host.show(place, flags, at, show, owner, site, handshake))
    }

    unsafe fn show_at(&self, place: *const ITEMIDLIST, flags: u32, area: *const RECT, show: i32) -> HRESULT {
        if take(place, flags) {
            return S_OK;
        }
        explorer::<IExplorerHost>().map_or_else(|error| error.code(), |host| host.show_at(place, flags, area, show))
    }
}

impl IExplorerHost2_Impl for Host_Impl {
    unsafe fn show_with_tabs(&self, place: *const ITEMIDLIST, items: *mut c_void, area: *const RECT, show: i32, more: i32) -> HRESULT {
        if take(place, 0) {
            return S_OK;
        }
        explorer::<IExplorerHost2>().map_or_else(|error| error.code(), |host| host.show_with_tabs(place, items, area, show, more))
    }
}

#[implement(IClassFactory, Agile = false)]
struct Maker;

impl IClassFactory_Impl for Maker_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, wanted: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let host: IUnknown = Host.into();
        unsafe { host.query(wanted, out).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// Waits for what Windows wants to be shown, which comes right after it has started this program.
pub fn wait() -> Option<Wanted> {
    const PATIENCE: Duration = Duration::from_secs(20);
    let maker: IClassFactory = Maker.into();
    let start = Instant::now();
    unsafe {
        let ticket = CoRegisterClassObject(&OURS, &maker, CLSCTX_LOCAL_SERVER, REGCLS_SINGLEUSE).ok()?;
        let wanted = loop {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            match WANTED.take() {
                None if start.elapsed() < PATIENCE => _ = MsgWaitForMultipleObjects(None, false, 500, QS_ALLINPUT),
                wanted => break wanted,
            }
        };
        let _ = CoRevokeClassObject(ticket);
        wanted
    }
}
