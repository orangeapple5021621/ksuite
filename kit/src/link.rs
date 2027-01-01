//! Shortcuts to programs. COM has to be ready on the thread that asks.

use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows::core::{Interface, Result, HSTRING};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, MAXIMUM_REPARSE_DATA_BUFFER_SIZE};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
use windows::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
use windows::Win32::System::SystemServices::IO_REPARSE_TAG_APPEXECLINK;
use windows::Win32::System::IO::DeviceIoControl;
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

/// The program behind one of the empty files that Windows makes for apps from packages, so that they have a path.
pub fn ahead(at: &Path) -> Option<String> {
    let flags = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS;
    let file = std::fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES.0).custom_flags(flags.0).open(at).ok()?;
    let (mut data, mut length) = (vec![0u8; MAXIMUM_REPARSE_DATA_BUFFER_SIZE as usize], 0);
    unsafe { DeviceIoControl(HANDLE(file.as_raw_handle()), FSCTL_GET_REPARSE_POINT, None, 0, Some(data.as_mut_ptr().cast()), data.len() as u32, Some(&mut length), None) }.ok()?;
    behind(data.get(..length as usize)?)
}

/// Kind, length and version come first, and then the package, the app and its program.
fn behind(data: &[u8]) -> Option<String> {
    let kind = u32::from_le_bytes(*data.first_chunk()?);
    let words: Vec<u16> = data.get(12..)?.as_chunks().0.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
    let program = words.split(|unit| *unit == 0).nth(2).filter(|_| kind == IO_REPARSE_TAG_APPEXECLINK as u32)?;
    Some(String::from_utf16_lossy(program)).filter(|program| !program.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_have_a_program_behind_their_empty_file() {
        let words: Vec<u8> = "Pack_1\0Pack_1!App\0C:\\Apps\\a.exe\0000\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let data = |kind: u32| [&kind.to_le_bytes()[..], &[0; 4], &3u32.to_le_bytes(), &words].concat();
        assert_eq!(behind(&data(IO_REPARSE_TAG_APPEXECLINK as u32)).as_deref(), Some(r"C:\Apps\a.exe"));
        assert_eq!((behind(&data(0xA000_000C)), behind(&[1, 2])), (None, None));
    }
}
