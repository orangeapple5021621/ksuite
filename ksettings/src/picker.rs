//! Asks for a file or a folder.

use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;

pub const ALL: (PCWSTR, PCWSTR) = (w!("Files"), w!("*.*"));
pub const RULES: (PCWSTR, PCWSTR) = (w!("Rules"), w!("*.yar;*.yara"));
pub const PROGRAMS: (PCWSTR, PCWSTR) = (w!("Programs"), w!("*.exe"));
pub const PICTURES: (PCWSTR, PCWSTR) = (w!("Pictures"), w!("*.jpg;*.jpeg;*.png;*.bmp;*.webp;*.gif"));
pub const POINTERS: (PCWSTR, PCWSTR) = (w!("Pointers"), w!("*.cur;*.ani"));
pub const DRIVERS: (PCWSTR, PCWSTR) = (w!("Drivers"), w!("*.inf"));
pub const SOUNDS: (PCWSTR, PCWSTR) = (w!("Sounds"), w!("*.wav"));
pub const PROFILES: (PCWSTR, PCWSTR) = (w!("Colour profiles"), w!("*.icc;*.icm"));
pub const REGISTRY: (PCWSTR, PCWSTR) = (w!("Files for the registry"), w!("*.reg"));
pub const FONTS: (PCWSTR, PCWSTR) = (w!("Fonts"), w!("*.ttf;*.otf;*.ttc"));
pub const THEMES: (PCWSTR, PCWSTR) = (w!("Themes"), w!("*.theme;*.themepack;*.deskthemepack"));
pub const ICONS: (PCWSTR, PCWSTR) = (w!("Icons and programs"), w!("*.ico;*.exe;*.dll"));

/// The window of the dialog needs a thread of its own kind, so it gets one.
pub fn ask((name, pattern): (PCWSTR, PCWSTR)) -> Option<String> {
    begin(Some([name.0 as usize, pattern.0 as usize]), None)
}

/// Any file, beginning in this folder.
pub fn file_in(folder: &str) -> Option<String> {
    let (name, pattern) = (w!("Files"), w!("*.*"));
    begin(Some([name.0 as usize, pattern.0 as usize]), Some(HSTRING::from(folder)))
}

pub fn folder() -> Option<String> {
    begin(None, None)
}

fn begin(kind: Option<[usize; 2]>, start: Option<HSTRING>) -> Option<String> {
    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let answer = show(kind.map(|[name, pattern]| COMDLG_FILTERSPEC { pszName: PCWSTR(name as *const u16), pszSpec: PCWSTR(pattern as *const u16) }), start);
        CoUninitialize();
        answer.ok()
    }).join().ok()?
}

unsafe fn show(kind: Option<COMDLG_FILTERSPEC>, start: Option<HSTRING>) -> Result<String> {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
    if let Some(start) = start {
        dialog.SetFolder(&SHCreateItemFromParsingName::<_, _, IShellItem>(&start, None)?)?;
    }
    let wanted = match kind {
        Some(kind) => {
            dialog.SetFileTypes(&[kind])?;
            FOS_FILEMUSTEXIST
        }
        None => FOS_PICKFOLDERS,
    };
    dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | wanted)?;
    dialog.Show(Some(crate::worker::window().hwnd))?;
    let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    let text = path.to_string();
    CoTaskMemFree(Some(path.0.cast()));
    Ok(text?)
}
