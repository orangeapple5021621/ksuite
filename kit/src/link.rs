//! Shortcuts to programs. COM has to be ready on the thread that asks.

use std::path::{Path, PathBuf};
use windows::core::{Interface, Result, HSTRING};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH};

/// The user's own part of the Start menu.
pub fn start_menu() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs")
}

/// The program that a shortcut starts, unless it has an icon of its own.
pub fn program(at: &Path) -> Option<String> {
    let mut words = [0u16; 1024];
    let read = |words: &[u16]| Some(String::from_utf16_lossy(words.split(|unit| *unit == 0).next()?)).filter(|text| !text.is_empty());
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(at), STGM_READ).ok()?;
        link.GetPath(&mut words, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).ok()?;
        let program = read(&words)?;
        words.fill(0);
        let own = link.GetIconLocation(&mut words, &mut 0).ok().and_then(|_| read(&words));
        own.is_none_or(|own| own.eq_ignore_ascii_case(&program)).then_some(program)
    }
}

pub fn write(at: &Path, program: &Path) -> Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(program))?;
        link.SetWorkingDirectory(&HSTRING::from(program.parent().unwrap_or(program)))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)
    }
}
