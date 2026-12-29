//! Asks for a file.

use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;

pub const PROGRAMS: (PCWSTR, PCWSTR) = (w!("Programs"), w!("*.exe"));
pub const PICTURES: (PCWSTR, PCWSTR) = (w!("Pictures"), w!("*.jpg;*.jpeg;*.png;*.bmp;*.webp;*.gif"));
pub const DRIVERS: (PCWSTR, PCWSTR) = (w!("Drivers"), w!("*.inf"));
pub const FONTS: (PCWSTR, PCWSTR) = (w!("Fonts"), w!("*.ttf;*.otf;*.ttc"));

/// The window of the dialog needs a thread of its own kind, so it gets one.
pub fn ask((name, pattern): (PCWSTR, PCWSTR)) -> Option<String> {
    let kind = [name.0 as usize, pattern.0 as usize];
    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let answer = show(COMDLG_FILTERSPEC { pszName: PCWSTR(kind[0] as *const u16), pszSpec: PCWSTR(kind[1] as *const u16) });
        CoUninitialize();
        answer.ok()
    }).join().ok()?
}

unsafe fn show(kind: COMDLG_FILTERSPEC) -> Result<String> {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
    dialog.SetFileTypes(&[kind])?;
    dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST)?;
    dialog.Show(Some(crate::worker::window()))?;
    let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    let text = path.to_string();
    CoTaskMemFree(Some(path.0.cast()));
    Ok(text?)
}
