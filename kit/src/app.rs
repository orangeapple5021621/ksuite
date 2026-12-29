//! What Windows knows about an app by its id, which stands for it in notifications and on the taskbar.
//! COM has to be ready on the thread that asks.

use crate::registry::{text, MACHINE, USER};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName, SHLoadIndirectString, SIGDN_NORMALDISPLAY};

const ABOUT: GUID = GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3);
const HOME: PROPERTYKEY = PROPERTYKEY { fmtid: ABOUT, pid: 15 };
const ACTIVATOR: PROPERTYKEY = PROPERTYKEY { fmtid: ABOUT, pid: 26 };
const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xB9B4B3FC_2B51_4A42_B5D8_324146AFCF25), pid: 2 };

#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    pub name: String,
    /// For `Shelf` and `icon`: a picture, or the app itself.
    pub icon: String,
}

/// An app that is installed and says who it is.
pub fn known(id: &str) -> Option<App> {
    let item = item(id);
    let icon = registered(id, "IconUri").map(PathBuf::from).filter(|path| path.is_file());
    Some(App {
        name: registered(id, "DisplayName").and_then(|name| plain(&name)).or_else(|| item.as_ref().and_then(name_of))?,
        icon: match icon {
            Some(path) => path.to_string_lossy().into_owned(),
            None if item.is_some() => format!(r"shell:AppsFolder\{id}"),
            None => String::new(),
        },
    })
}

/// The same for any id, with a guess at the name if need be.
pub fn find(id: &str) -> App {
    known(id).unwrap_or_else(|| App { name: guess(id), icon: String::new() })
}

/// The class that wants to hear when a notification of the app is clicked.
pub fn activator(id: &str) -> Option<GUID> {
    let named = registered(id, "CustomActivator").and_then(|class| GUID::try_from(class.trim_matches(['{', '}'])).ok());
    named.or_else(|| unsafe { item(id)?.GetCLSID(&ACTIVATOR) }.ok())
}

/// What to open for an app of Windows itself that has no program of its own.
pub fn address(id: &str) -> Option<String> {
    registered(id, "LaunchUri")
}

/// Where a packaged app is installed.
pub fn home(id: &str) -> Option<PathBuf> {
    property(id, &HOME).map(PathBuf::from)
}

/// What the app's shortcut in the Start menu starts.
pub fn program(id: &str) -> Option<String> {
    property(id, &TARGET)
}

fn property(id: &str, key: &PROPERTYKEY) -> Option<String> {
    unsafe {
        let value = item(id)?.GetString(key).ok()?;
        let text = value.to_string();
        CoTaskMemFree(Some(value.0.cast()));
        text.ok()
    }
}

/// True if the app has an entry of its own in the Start menu, so it can be started by its id.
pub fn can_start(id: &str) -> bool {
    item(id).is_some()
}

fn registered(id: &str, name: &str) -> Option<String> {
    let key = format!(r"Software\Classes\AppUserModelId\{id}");
    let value = text(USER, &key, name).or_else(|| text(MACHINE, &key, name)).filter(|value| !value.is_empty())?;
    let (mut units, value) = ([0u16; 1024], HSTRING::from(value));
    let length = unsafe { ExpandEnvironmentStringsW(&value, Some(&mut units)) } as usize;
    (1..=units.len()).contains(&length).then(|| String::from_utf16_lossy(&units[..length - 1]))
}

fn item(id: &str) -> Option<IShellItem2> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(format!(r"shell:AppsFolder\{id}")), None) }.ok()
}

fn name_of(item: &IShellItem2) -> Option<String> {
    unsafe {
        let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let text = name.to_string();
        CoTaskMemFree(Some(name.0.cast()));
        text.ok()
    }
}

/// Follows names that only say in which file of Windows they are written.
fn plain(name: &str) -> Option<String> {
    if !name.starts_with('@') {
        return Some(name.into());
    }
    let mut units = [0u16; 512];
    unsafe { SHLoadIndirectString(&HSTRING::from(name), &mut units, None) }.ok()?;
    Some(String::from_utf16_lossy(units.split(|unit| *unit == 0).next()?))
}

/// The best that can be made of an id alone: the file name of a program or its last part.
fn guess(id: &str) -> String {
    let last = Path::new(id).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    match id.contains(['\\', '/']) {
        true => last,
        false if ["Windows.", "Microsoft.Windows", "Microsoft.Explorer", "NotifyIcon"].iter().any(|own| id.starts_with(own)) => "Windows".into(),
        false => id.split(['!', '_']).next().and_then(|name| name.rsplit('.').next()).unwrap_or(id).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    #[test]
    fn ids_become_names() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        for (id, name) in [(r"C:\Tools\Great App.exe", "Great App"), ("com.squirrel.Thing.Thing", "Thing"), ("Maker.Tool_abc123!App", "Tool"), ("Windows.SystemToast.Nothing", "Windows"), ("NotifyIconGeneratedAumid_12", "Windows")] {
            assert_eq!(guess(id), name);
        }
        let shell = find(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe");
        assert!(shell.name.contains("PowerShell") && shell.icon.starts_with("shell:AppsFolder"), "{shell:?}");
        assert_eq!(find("Windows.System.Continuum").name.chars().next().map(|c| c == '@'), Some(false));
        assert!(activator("Windows.System.Continuum").is_some() && home("nobody") == None && !can_start("nobody") && known("nobody").is_none());
    }
}
