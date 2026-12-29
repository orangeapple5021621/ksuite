//! Shows Files instead of Windows' own window when a program asks where to save something or
//! what to open. It runs inside those programs, so it keeps Windows' version at hand and
//! hands over to it whenever something is missing or unusual, and nothing here may panic.

#![allow(linker_messages)]

mod dialog;
pub mod files;
pub mod place;

use dialog::{Opener, Saver, State};
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Shell::*;

/// Makes the windows of one kind.
#[implement(IClassFactory)]
struct Maker {
    kind: GUID,
    windows: IClassFactory,
}

impl IClassFactory_Impl for Maker_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, wanted: *const GUID, out: *mut *mut c_void) -> Result<()> {
        unsafe {
            let theirs = || (self.windows.vtable().CreateInstance)(self.windows.as_raw(), outer.as_ref().map_or(std::ptr::null_mut(), |o| o.as_raw()), wanted, out).ok();
            if outer.is_some() {
                return theirs();
            }
            let Ok(original) = self.windows.CreateInstance::<_, IFileDialog>(None) else { return theirs() };
            let ours: IUnknown = if self.kind == FileSaveDialog { Saver(State::new(original, true)).into() } else { Opener(State::new(original, false)).into() };
            // Parts of Windows ask for private abilities that only its own version has.
            ours.query(wanted, out).ok().or_else(|_| theirs())
        }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// Windows' own maker of these windows, which the registration of this library hides.
unsafe fn original(kind: &GUID) -> Result<IClassFactory> {
    type Entrance = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
    let library = LoadLibraryExW(w!("comdlg32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
    let entrance = GetProcAddress(library, s!("DllGetClassObject")).ok_or(E_FAIL)?;
    let entrance: Entrance = std::mem::transmute(entrance);
    let mut maker = std::ptr::null_mut();
    entrance(kind, &IClassFactory::IID, &mut maker).ok()?;
    Ok(IClassFactory::from_raw(maker))
}

/// # Safety
/// Called by COM.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(kind: *const GUID, wanted: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if kind.is_null() || wanted.is_null() || out.is_null() {
        return E_POINTER;
    }
    *out = std::ptr::null_mut();
    if *kind != FileSaveDialog && *kind != FileOpenDialog {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    match original(&*kind) {
        Ok(windows) => {
            let maker: IClassFactory = Maker { kind: *kind, windows }.into();
            maker.query(wanted, out)
        }
        Err(problem) => problem.code(),
    }
}

/// Stays loaded; it is small, and a program that saved once often saves again.
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
