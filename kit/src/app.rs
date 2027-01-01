//! What Windows knows about an app by its id, which stands for it in notifications and on the taskbar.
//! COM has to be ready on the thread that asks.

use crate::registry::{self, text, CLASSES, MACHINE, USER};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{CloseHandle, HANDLE, PROPERTYKEY};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::*;

/// The folder in which Windows keeps all apps by their ids.
const APPS: &str = r"shell:AppsFolder\";
const ABOUT: GUID = GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3);
const HOME: PROPERTYKEY = PROPERTYKEY { fmtid: ABOUT, pid: 15 };
/// Who draws the app's frame: 1 stands for Explorer.
const FRAME: PROPERTYKEY = PROPERTYKEY { fmtid: ABOUT, pid: 14 };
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
            None if item.is_some() => format!("{APPS}{id}"),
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

/// The app that a path in Windows' folder of apps stands for, if that is one from a package.
pub fn packaged(path: &str) -> Option<&str> {
    path.strip_prefix(APPS).filter(|id| id.contains('!') && !id.contains('\\'))
}

/// The packaged app that opens files with this ending, such as `.txt`.
pub fn opener(kind: &str) -> Option<String> {
    let (mut units, mut length) = ([0u16; 520], 520);
    let found = unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_APPID, &HSTRING::from(kind), None, Some(PWSTR(units.as_mut_ptr())), &mut length) };
    let id = String::from_utf16_lossy(units[..].split(|unit| *unit == 0).next()?);
    (found.is_ok() && id.contains('!')).then_some(id)
}

/// Whether somebody has chosen what opens files of this kind, and that is still there. Windows lets no program change it.
pub fn is_chosen(kind: &str) -> bool {
    let choice = registry::text(USER, &format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{kind}\UserChoice"), "ProgId");
    choice.is_some_and(|class| registry::has(CLASSES, &class))
}

/// Starts a packaged app without Explorer, through which Windows goes otherwise.
pub fn start(id: &str, words: &str) -> Result<u32> {
    unsafe {
        let starter: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_INPROC_SERVER)?;
        starter.ActivateApplication(&HSTRING::from(id), &HSTRING::from(words), AO_NONE)
    }
}

/// What Microsoft's own commands start a program inside a package with.
#[interface("f158268a-d5a5-45ce-99cf-00d6c3f3fc0a")]
unsafe trait IStarter: IUnknown {
    fn activate(&self, app: PCWSTR, program: PCWSTR, words: PCWSTR, process: *mut HANDLE) -> HRESULT;
}
const STARTER: GUID = GUID::from_u128(0x168EB462_775F_42AE_9111_D714B2306C2E);

/// Starts one of the programs in the package of an app, which need not be the one that shows its window.
pub fn start_program(id: &str, program: &str, words: &str) -> Result<()> {
    let (mut process, texts) = (HANDLE::default(), [id, program, words].map(HSTRING::from));
    let [id, program, words] = texts.each_ref().map(|text| PCWSTR(text.as_ptr()));
    unsafe {
        let starter: IStarter = CoCreateInstance(&STARTER, None, CLSCTX_INPROC_SERVER)?;
        starter.activate(id, program, words, &mut process).ok()?;
        CloseHandle(process)
    }
}

/// Hands a file to a packaged app the way every program gets it. Windows' own way for files needs Explorer.
pub fn open_with(id: &str, file: &Path) {
    open(id, &format!("\"{}\"", file.display()));
}

/// Starts a packaged app, or says why it does not come.
pub fn open(id: &str, words: &str) {
    // Windows would take half a minute to find out.
    if needs_explorer(id) || start(id, words).is_err() {
        regret(id);
    }
}

/// Whether the app is of the Store's older kind, whose frames only Explorer draws. Windows lets nobody else do it.
pub fn needs_explorer(id: &str) -> bool {
    item(id).and_then(|item| unsafe { item.GetUInt32(&FRAME) }.ok()) == Some(1)
}

fn regret(id: &str) {
    crate::Dialog::say(format!("{} needs Explorer", find(id).name), "Apps of this kind only open while Explorer runs. To bring it back, switch off \u{201C}Leave out Explorer\u{201D} in Settings, under Look.");
}

fn registered(id: &str, name: &str) -> Option<String> {
    let key = format!(r"Software\Classes\AppUserModelId\{id}");
    let value = text(USER, &key, name).or_else(|| text(MACHINE, &key, name)).filter(|value| !value.is_empty())?;
    let (mut units, value) = ([0u16; 1024], HSTRING::from(value));
    let length = unsafe { ExpandEnvironmentStringsW(&value, Some(&mut units)) } as usize;
    (1..=units.len()).contains(&length).then(|| String::from_utf16_lossy(&units[..length - 1]))
}

fn item(id: &str) -> Option<IShellItem2> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(format!("{APPS}{id}")), None) }.ok()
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
pub fn plain(name: &str) -> Option<String> {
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
    #[test]
    fn packaged_apps_have_an_exclamation_mark() {
        assert_eq!(super::packaged(r"shell:AppsFolder\Contoso.Sums_x!App"), Some("Contoso.Sums_x!App"));
        assert_eq!((super::packaged(r"shell:AppsFolder\Valve.Steam.Client"), super::packaged(r"C:\Wow!\a.exe")), (None, None));
        assert_eq!(super::packaged(r"shell:AppsFolder\{6D809377-6AF0-444B-8957-A3773F02200E}\Wow!\a.exe"), None);
    }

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
