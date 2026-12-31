//! Windows' own controls inside a window of ours.

use windows::core::{s, w, Error, IUnknown, Result, HRESULT, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, HWND, REGDB_E_CLASSNOTREG};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_CHILD, WS_CLIPSIBLINGS};
use windows::core::BOOL;

/// Makes the control `class`, "{…}", in a hidden window inside `parent`. OLE has to be there already.
pub fn seat(parent: HWND, class: PCWSTR) -> Result<(HWND, IUnknown)> {
    unsafe {
        let atl = LoadLibraryExW(w!("atl.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let prepare: unsafe extern "system" fn() -> BOOL = std::mem::transmute(GetProcAddress(atl, s!("AtlAxWinInit")).ok_or(Error::from(E_FAIL))?);
        let inside: unsafe extern "system" fn(HWND, *mut Option<IUnknown>) -> HRESULT = std::mem::transmute(GetProcAddress(atl, s!("AtlAxGetControl")).ok_or(Error::from(E_FAIL))?);
        prepare().ok()?;
        let host = CreateWindowExW(Default::default(), w!("AtlAxWin"), class, WS_CHILD | WS_CLIPSIBLINGS, 0, 0, 10, 10, Some(parent), None, Some(GetModuleHandleW(None)?.into()), None)?;
        let mut control = None;
        inside(host, &mut control).ok()?;
        Ok((host, control.ok_or(Error::from(REGDB_E_CLASSNOTREG))?))
    }
}
