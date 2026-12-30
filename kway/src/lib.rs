//! A page of the Control Panel that opens the page of our Settings instead. Its name says which one.

pub mod ways;

use std::ffi::c_void;
use std::path::PathBuf;
use std::process::Command;
use windows::core::*;
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM};
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Shell::*;

/// Where only administrators can change something. A program with 32 bits is told another place at first.
pub fn folder() -> PathBuf {
    let programs = std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles"));
    PathBuf::from(programs.unwrap_or(r"C:\Program Files".into())).join("K Suite")
}

/// Where a file of Windows is kept once it had to go.
pub fn removed(file: &str) -> PathBuf {
    folder().join("Removed").join(file.split_once(r":\").map_or(file, |(_, path)| path))
}

fn own_name() -> String {
    let (mut own, mut name) = (HMODULE::default(), [0u16; 512]);
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let length = unsafe {
        let _ = GetModuleHandleExW(flags, PCWSTR(own_name as fn() -> String as *const u16), &mut own);
        GetModuleFileNameW(Some(own), &mut name)
    };
    String::from_utf16_lossy(&name[..length as usize])
}

/// How Windows talks to a page of the Control Panel.
/// # Safety
/// Only Windows calls this.
#[no_mangle]
pub unsafe extern "system" fn CPlApplet(_: HWND, message: u32, _: LPARAM, about: LPARAM) -> i32 {
    match message {
        CPL_INIT | CPL_GETCOUNT => 1,
        CPL_INQUIRE => {
            *(about.0 as *mut CPLINFO) = CPLINFO::default();
            0
        }
        CPL_NEWINQUIRE => {
            let mut page = NEWCPLINFOW { dwSize: size_of::<NEWCPLINFOW>() as u32, ..Default::default() };
            let name = own_name();
            let name = name.rsplit('\\').next().unwrap_or_default();
            let mut shown = [0u16; 32];
            shown.iter_mut().zip(name.encode_utf16().take(31)).for_each(|(unit, letter)| *unit = letter);
            page.szName = shown;
            (about.0 as *mut c_void).copy_from((&raw const page).cast(), size_of::<NEWCPLINFOW>());
            0
        }
        CPL_DBLCLK => Command::new(folder().join("kway.exe")).args(["--instead", &own_name()]).spawn().is_err() as i32,
        _ => 0,
    }
}
