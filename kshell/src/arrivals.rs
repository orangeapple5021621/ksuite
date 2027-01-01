//! What happens when a stick, a card, a disc or a phone is put in while the suite's own desktop runs. Otherwise Explorer sees to it.

use kit::notices::SUITE;
use kit::registry::{number, set_text, text, MACHINE, USER};
use std::path::Path;
use windows::core::{Result, GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Win32::Devices::PortableDevices::{IPortableDeviceManager, PortableDeviceManager};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HANDLE, HWND};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::WindowsProgramming::DRIVE_CDROM;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_CLASSNAME, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{RegisterDeviceNotificationW, DEVICE_NOTIFY_WINDOW_HANDLE, SW_SHOWNORMAL};
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

/// The place where Windows and the page "When something is plugged in" keep the choices.
const CHOICES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers";
/// "This drive is locked by BitLocker Drive Encryption."
const LOCKED: HRESULT = HRESULT(0x8031_0000_u32 as i32);

const VOLUME: u32 = 2;
/// The drive lies in the network.
const FAR: u16 = 2;

const INTERFACE: u32 = 5;
/// Phones, cameras and players. A stick counts as one too, and has this in its address.
const PHONES: GUID = GUID::from_u128(0x6ac27878_a6fa_4155_ba85_f98f491d4f33);
const DRIVES: &str = "wpdbusenum";

const STICKS: &str = "StorageOnArrival";
const PHONE: &str = r"WPD\ImageSource";
/// What a drive can be full of, and how such files end.
const CONTENTS: [(&str, &[&str]); 3] = [
    ("ShowPicturesOnArrival", &["jpg", "jpeg", "png", "gif", "bmp", "webp", "heic", "heif", "avif", "tif", "tiff", "dng", "cr2", "cr3", "nef", "arw"]),
    ("PlayVideoFilesOnArrival", &["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mpg", "mpeg", "mts", "m2ts", "3gp"]),
    ("PlayMusicFilesOnArrival", &["mp3", "m4a", "aac", "flac", "wav", "ogg", "opus", "wma"]),
];
/// Discs are told by what always lies on them.
const DISCS: [(&str, &str); 3] = [("PlayCDAudioOnArrival", "Track01.cda"), ("PlayDVDMovieOnArrival", "VIDEO_TS"), ("PlayBluRayOnArrival", "BDMV")];
const EMPTY_DISC: &str = "HandleDVDBurningOnArrival";

/// What Windows sends about a new phone. The name goes on behind it.
#[repr(C)]
struct About {
    size: u32,
    kind: u32,
    reserved: u32,
    class: GUID,
    name: u16,
}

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

/// Has Windows tell this window of new phones. It tells of drives by itself.
pub fn ask_about_phones(window: HWND) {
    let about = About { size: size_of::<About>() as u32, kind: INTERFACE, reserved: 0, class: PHONES, name: 0 };
    let _ = unsafe { RegisterDeviceNotificationW(HANDLE(window.0), (&raw const about).cast(), DEVICE_NOTIFY_WINDOW_HANDLE) };
}

/// The address of the phone that a message about a new device is about.
///
/// # Safety
/// `about` is what came with `DBT_DEVICEARRIVAL`.
pub unsafe fn phone(about: *const u32) -> Option<String> {
    if about.is_null() || *about.add(1) != INTERFACE || (*about.cast::<About>()).class != PHONES {
        return None;
    }
    let address = PCWSTR(&raw const (*about.cast::<About>()).name).to_string().ok()?;
    (!address.to_lowercase().contains(DRIVES)).then_some(address)
}

/// A phone has come, and only Files knows the way into it.
pub fn plugged_in(address: &str) {
    match choice(&[PHONE]) {
        Choice::Nothing => {}
        Choice::Open => open("--phone"),
        Choice::Program(id) if start(&id, &format!(r"::{{20D04FE0-3AEA-1069-A2D8-08002B30309D}}\{address}")).is_ok() => {}
        _ => _ = tell("phone", &name_of(address).unwrap_or("A phone or a camera".into()), "It is connected. A phone only shows its files while it is unlocked.", "ksuite:phone", "Open"),
    }
}

fn name_of(address: &str) -> Option<String> {
    let address = HSTRING::from(address);
    let mut name = [0u16; 260];
    let mut room = name.len() as u32;
    unsafe {
        let manager: IPortableDeviceManager = CoCreateInstance(&PortableDeviceManager, None, CLSCTX_INPROC_SERVER).ok()?;
        manager.GetDeviceFriendlyName(&address, PWSTR(name.as_mut_ptr()), &mut room).ok()?;
    }
    Some(String::from_utf16_lossy(name.split(|unit| *unit == 0).next()?)).filter(|name| !name.trim().is_empty())
}

/// A drive has got this letter.
pub fn arrived(letter: char) {
    let root = format!(r"{letter}:\");
    let kinds = kinds(root.as_ref(), unsafe { GetDriveTypeW(&HSTRING::from(&root)) } == DRIVE_CDROM);
    let choice = choice(&kinds);
    if choice == Choice::Nothing {
        return;
    }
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

/// What is in a drive, in the words of Windows. The first for which something was chosen counts.
fn kinds(root: &Path, is_disc: bool) -> Vec<&'static str> {
    let disc = is_disc.then(|| match DISCS.iter().find(|(_, sign)| root.join(sign).exists()) {
        Some((kind, _)) => Some(*kind),
        None => std::fs::read_dir(root).is_err().then_some(EMPTY_DISC),
    });
    let has_choice = CONTENTS.iter().any(|(kind, _)| chosen(kind).is_some());
    [disc.flatten(), has_choice.then(|| content(root)).flatten(), Some(STICKS)].into_iter().flatten().collect()
}

/// Pictures, videos or music, if that is all there is. A look at the first few hundred has to do.
fn content(root: &Path) -> Option<&'static str> {
    const ENOUGH: usize = 300;
    let mut folders = vec![root.to_path_buf()];
    let (mut found, mut seen) = (None, 0);
    while let (Some(folder), true) = (folders.pop(), seen < ENOUGH) {
        for entry in std::fs::read_dir(folder).ok()?.flatten().take(ENOUGH) {
            let (path, name) = (entry.path(), entry.file_name());
            // Windows and phones put their own among them.
            if name == "System Volume Information" || name.to_string_lossy().starts_with('.') {
                continue;
            }
            seen += 1;
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            let (kind, _) = CONTENTS.iter().find(|(_, endings)| endings.contains(&ending.as_str()))?;
            if found.is_some_and(|found| found != *kind) {
                return None;
            }
            found = Some(*kind);
        }
    }
    found
}

fn choice(kinds: &[&str]) -> Choice {
    if number(USER, CHOICES, "DisableAutoplay") == Some(1) {
        return Choice::Nothing;
    }
    kinds.iter().find_map(|kind| chosen(kind)).unwrap_or(Choice::Ask)
}

fn chosen(kind: &str) -> Option<Choice> {
    let id = text(USER, &format!(r"{CHOICES}\UserChosenExecuteHandlers\{kind}"), "").filter(|id| !id.is_empty())?;
    Some(match id.as_str() {
        "MSPromptEachTime" => Choice::Ask,
        "MSOpenFolder" => Choice::Open,
        "MSTakeNoAction" => Choice::Nothing,
        _ => Choice::Program(id),
    })
}

fn open(what: &str) {
    if let Some(files) = kit::sibling("kfiles.exe") {
        let _ = std::process::Command::new(files).arg(what).spawn();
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
    fn a_phone_is_told_from_a_stick() {
        let told = |class: GUID, name: &str| {
            let mut message: Vec<u32> = vec![0; 7];
            unsafe { message.as_mut_ptr().cast::<About>().write_unaligned(About { size: 0, kind: INTERFACE, reserved: 0, class, name: 0 }) };
            let units: Vec<u16> = name.encode_utf16().chain([0, 0]).collect();
            message.extend(units.chunks_exact(2).map(|pair| pair[0] as u32 | (pair[1] as u32) << 16).chain([0]));
            unsafe { phone(message.as_ptr()) }
        };
        assert_eq!(told(PHONES, r"\\?\usb#vid_18d1").as_deref(), Some(r"\\?\usb#vid_18d1"));
        assert!(told(PHONES, r"\\?\swd#WPDBUSENUM#x").is_none() && told(GUID::zeroed(), "x").is_none());
        assert!(unsafe { phone([20, VOLUME, 0, 16, 0].as_ptr()) }.is_none() && unsafe { phone(std::ptr::null()) }.is_none());
    }

    #[test]
    fn a_drive_full_of_pictures_is_known() {
        let root = std::env::temp_dir().join(format!("kshell-arrivals-{}", std::process::id()));
        std::fs::create_dir_all(root.join("DCIM/100")).unwrap();
        assert_eq!(content(&root), None);
        std::fs::write(root.join("DCIM/100/one.JPG"), "").unwrap();
        std::fs::write(root.join("DCIM/.nomedia"), "").unwrap();
        assert_eq!(content(&root), Some("ShowPicturesOnArrival"));
        std::fs::write(root.join("film.mp4"), "").unwrap();
        assert_eq!(content(&root), None);
        std::fs::create_dir(root.join("VIDEO_TS")).unwrap();
        assert_eq!(kinds(&root, true)[0], "PlayDVDMovieOnArrival");
        assert_eq!(kinds(&root, false).last(), Some(&STICKS));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn any_name_fits_on_a_card() {
        let text = card("R&B <mix> (E:)", "To <everybody> & all.", "file:///E:/", "Open");
        XmlDocument::new().unwrap().LoadXml(&HSTRING::from(&text)).unwrap();
        assert!(text.contains("R&amp;B &lt;mix> (E:)"));
    }
}
