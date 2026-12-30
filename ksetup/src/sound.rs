//! The Soundboard's way into the microphone: a sound effect that Windows' own sound engine loads. This only makes it
//! known to Windows. The Soundboard puts it on a microphone when it is needed, which takes no administrator.

use crate::change::{number, text, Change};
use kit::registry::{string, MACHINE};
use std::path::Path;
use windows::core::Interface;
use windows::Win32::Media::Audio::Apo::IAudioProcessingObject;

pub const FILE: &str = "kmic.dll";
const NAME: &str = "K Suite Soundboard";
const ENGINE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio";
/// Windows only loads effects that Microsoft has signed, unless it is told to load all of them.
const LOAD_ALL: &str = "DisableProtectedAudioDG";

pub fn changes(file: &Path) -> Vec<Change> {
    let own = kmic::effect::class();
    let (class, about) = (format!(r"SOFTWARE\Classes\CLSID\{own}"), format!(r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{own}"));
    let library = format!(r"{class}\InprocServer32");
    let numbers = [
        ("Flags", kmic::effect::FLAGS.0 as u32),
        ("MajorVersion", 1),
        ("MinorVersion", 0),
        ("MinInputConnections", 1),
        ("MaxInputConnections", 1),
        ("MinOutputConnections", 1),
        ("MaxOutputConnections", 1),
        ("MaxInstances", u32::MAX),
        ("NumAPOInterfaces", 1),
    ];
    let mut all = vec![
        text(true, &class, "", NAME),
        text(true, &library, "", &file.display().to_string()),
        text(true, &library, "ThreadingModel", "Both"),
        text(true, &about, "FriendlyName", NAME),
        text(true, &about, "Copyright", "K Suite contributors"),
        text(true, &about, "APOInterface0", &format!("{{{:?}}}", IAudioProcessingObject::IID)),
    ];
    all.extend(numbers.map(|(name, value)| number(true, &about, name, value)));
    all.push(number(true, ENGINE, LOAD_ALL, 1));
    all
}

/// Equalizer APO needs the same permission, and may have come later.
pub fn left_for_others() -> Option<Change> {
    string(MACHINE, r"SOFTWARE\EqualizerAPO", "InstallPath").map(|_| number(true, ENGINE, LOAD_ALL, 1))
}
