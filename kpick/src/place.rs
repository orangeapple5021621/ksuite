//! What a folder window of Windows would show.

use std::path::PathBuf;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;

/// The Control Panel by kinds, and as a plain list.
const PANELS: [&str; 2] = ["::{26EE0668", "::{21EC2020"];
const BIN: &str = "::{645FF040";
/// This PC, Home and Quick access: places that have no folder of their own on the disk.
const STARTS: [&str; 3] = ["::{20D04FE0", "::{F874310E", "::{679F85CB"];

#[derive(Clone, PartialEq, Debug)]
pub enum Place {
    Folder(PathBuf),
    /// A file, which may have others in it.
    File(PathBuf),
    Start,
    Bin,
    /// The Control Panel, or the item of it with this class. Ours has the same.
    Panel(Option<String>),
    /// Something that only Explorer can show.
    Other,
}

impl Place {
    pub fn of(item: &IShellItem) -> Self {
        if let Some(path) = path_of(item) {
            return if path.is_dir() { Self::Folder(path) } else { Self::File(path) };
        }
        let inner = unsafe { name(item, SIGDN_DESKTOPABSOLUTEPARSING) }.unwrap_or_default().to_uppercase();
        match inner {
            place if place.starts_with(BIN) => Self::Bin,
            place if STARTS.iter().any(|start| place.starts_with(start)) => Self::Start,
            place if PANELS.iter().any(|panel| place.starts_with(panel)) => Self::Panel(item_of(&place)),
            _ => Self::Other,
        }
    }
}

/// `::{26EE0668-...}\0\::{025A5937-...}` is the item `{025A5937-...}`.
fn item_of(panel: &str) -> Option<String> {
    let (_, inner) = panel.split_once('\\')?;
    let class = &inner[inner.find('{')?..];
    Some(class[..=class.find('}')?].into())
}

pub fn path_of(item: &IShellItem) -> Option<PathBuf> {
    unsafe { name(item, SIGDN_FILESYSPATH) }.map(PathBuf::from)
}

unsafe fn name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    let text = item.GetDisplayName(kind).ok()?;
    let name = text.to_string().ok();
    CoTaskMemFree(Some(text.0 as *const _));
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    #[test]
    fn places_are_told_apart() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let place = |name: &str| Place::of(&unsafe { SHCreateItemFromParsingName(&HSTRING::from(name), None) }.unwrap());
        assert_eq!(place(r"C:\Windows"), Place::Folder(r"C:\Windows".into()));
        assert_eq!(place(r"C:\Windows\explorer.exe"), Place::File(r"C:\Windows\explorer.exe".into()));
        assert_eq!(place("shell:MyComputerFolder"), Place::Start);
        assert_eq!(place("shell:RecycleBinFolder"), Place::Bin);
        assert_eq!(place("shell:ControlPanelFolder"), Place::Panel(None));
        assert_eq!(place("shell:::{26EE0668-A00A-44D7-9371-BEB064C98683}\\0\\::{025A5937-A6BE-4686-A844-36FE4BEC8B6D}"), Place::Panel(Some("{025A5937-A6BE-4686-A844-36FE4BEC8B6D}".into())));
        assert_eq!(place("shell:NetworkPlacesFolder"), Place::Other);
    }
}
