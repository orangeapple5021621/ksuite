//! What happens when a stick, a card or a disc is put in while the suite's own desktop runs. Otherwise Explorer sees to it.

use kit::notices::SUITE;
use kit::registry::{number, set_text, text, MACHINE, USER};
use windows::core::{Result, HRESULT, HSTRING, PCWSTR};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_CLASSNAME, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

/// The place where Windows and the page "When something is plugged in" keep the choices.
const CHOICES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers";
/// "This drive is locked by BitLocker Drive Encryption."
const LOCKED: HRESULT = HRESULT(0x8031_0000_u32 as i32);

const VOLUME: u32 = 2;
/// The drive lies in the network.
const FAR: u16 = 2;

#[derive(PartialEq, Debug)]
enum Choice {
    Ask,
    Open,
    Nothing,
    /// The part of the registry that says how another program is started for it.
    Program(String),
}

/// The letters of the drives that a message about a new device is about.
///
/// # Safety
/// `about` is what came with `DBT_DEVICEARRIVAL`.
pub unsafe fn letters(about: *const u32) -> Vec<char> {
    if about.is_null() || *about.add(1) != VOLUME || about.add(4).cast::<u16>().read() & FAR != 0 {
        return Vec::new();
    }
    let drives = *about.add(3);
    ('A'..='Z').enumerate().filter(|(at, _)| drives >> at & 1 == 1).map(|(_, letter)| letter).collect()
}

/// A drive has got this letter.
pub fn arrived(letter: char) {
    let choice = choice();
    if choice == Choice::Nothing {
        return;
    }
    let root = format!(r"{letter}:\");
    let mut label = [0u16; 261];
    let read = unsafe { GetVolumeInformationW(&HSTRING::from(&root), Some(&mut label), None, None, None, None) };
    let label = String::from_utf16_lossy(label.split(|unit| *unit == 0).next().unwrap_or_default());
    let name = if label.is_empty() { format!("Drive {letter}") } else { format!("{label} ({letter}:)") };
    match read {
        Err(error) if error.code() == LOCKED => _ = say(letter, &format!("Drive {letter} is locked"), "It opens with its password or its recovery key.", "ms-settings:deviceencryption", "Unlock"),
        Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => {}
        _ => match choice {
            Choice::Open => open(&root),
            Choice::Program(id) if start(&id, &root).is_ok() => {}
            _ if std::path::Path::new(&root).join("Track01.cda").exists() => _ = say(letter, "A CD with music", &format!("It is in drive {letter}."), &format!("ms-media-player:?disc={letter}"), "Play"),
            _ => _ = say(letter, &name, "It is ready to use.", &format!("file:///{letter}:/"), "Open"),
        },
    }
}

fn choice() -> Choice {
    if number(USER, CHOICES, "DisableAutoplay") == Some(1) {
        return Choice::Nothing;
    }
    match text(USER, &format!(r"{CHOICES}\UserChosenExecuteHandlers\StorageOnArrival"), "").unwrap_or_default().as_str() {
        "" | "MSPromptEachTime" => Choice::Ask,
        "MSOpenFolder" => Choice::Open,
        "MSTakeNoAction" => Choice::Nothing,
        id => Choice::Program(id.into()),
    }
}

fn open(root: &str) {
    if let Some(files) = kit::sibling("kfiles.exe") {
        let _ = std::process::Command::new(files).arg(root).spawn();
    }
}

/// Has the program start that wrote itself down for this.
fn start(id: &str, root: &str) -> Result<()> {
    let key = format!(r"{CHOICES}\Handlers\{id}");
    let read = |name: &str| text(USER, &key, name).or_else(|| text(MACHINE, &key, name)).filter(|text| !text.is_empty()).ok_or_else(windows::core::Error::empty);
    let (class, verb, root) = (HSTRING::from(read("InvokeProgID")?), HSTRING::from(read("InvokeVerb")?), HSTRING::from(root));
    let mut what = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_CLASSNAME | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(root.as_ptr()),
        lpClass: PCWSTR(class.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut what) }
}

fn say(letter: char, title: &str, words: &str, leads: &str, button: &str) -> Result<()> {
    // A drive that comes back takes the place of its last notice.
    tell(&format!("drive {letter}"), title, words, leads, button)
}

/// Shows a notice of the suite. The next one with the same `tag` takes its place, and `leads` is where it and its button go.
pub fn tell(tag: &str, title: &str, words: &str, leads: &str, button: &str) -> Result<()> {
    let entry = format!(r"Software\Classes\AppUserModelId\{SUITE}");
    set_text(&entry, "DisplayName", "K Suite");
    set_text(&entry, "IconUri", &kit::settings::folder().join("ksetup.exe").to_string_lossy());
    let notice = XmlDocument::new()?;
    notice.LoadXml(&HSTRING::from(card(title, words, leads, button)))?;
    let notice = ToastNotification::CreateToastNotification(&notice)?;
    notice.SetTag(&HSTRING::from(tag))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(SUITE))?.Show(&notice)
}

fn card(title: &str, words: &str, leads: &str, button: &str) -> String {
    let [title, words] = [title, words].map(|text| text.replace('&', "&amp;").replace('<', "&lt;"));
    format!(
        "<toast activationType='protocol' launch='{leads}'><visual><binding template='ToastGeneric'><text>{title}</text><text>{words}</text></binding></visual>\
        <actions><action content='{button}' activationType='protocol' arguments='{leads}'/></actions></toast>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_drives_of_this_pc_are_told() {
        let told = |kind: u32, drives: u32, flags: u32| unsafe { letters([20, kind, 0, drives, flags].as_ptr()) };
        assert_eq!(told(VOLUME, 0b1_0001_0000, 0), ['E', 'I']);
        assert!(told(VOLUME, 0b1_0000, FAR as u32).is_empty() && told(5, 0b1_0000, 0).is_empty());
        assert!(unsafe { letters(std::ptr::null()) }.is_empty());
    }

    #[test]
    fn any_name_fits_on_a_card() {
        let text = card("R&B <mix> (E:)", "To <everybody> & all.", "file:///E:/", "Open");
        XmlDocument::new().unwrap().LoadXml(&HSTRING::from(&text)).unwrap();
        assert!(text.contains("R&amp;B &lt;mix> (E:)"));
    }
}
