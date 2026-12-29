//! The suite's own mouse pointers, drawn by `icons/pointers.py`. They are set where Windows' standard ones are
//! in use. Whoever has chosen others keeps those.

use crate::change::{self, number, text, Change};
use kit::registry::{self, USER};
use std::path::{Path, PathBuf};
use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_SETCURSORS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

const KEY: &str = r"Control Panel\Cursors";
const NAME: &str = "K Suite";
/// What Windows calls them, in the order that it keeps sets of pointers in, and our files.
const FILES: [(&str, &str); 17] = [
    ("Arrow", "arrow.cur"),
    ("Help", "help.cur"),
    ("AppStarting", "starting.ani"),
    ("Wait", "wait.ani"),
    ("Crosshair", "crosshair.cur"),
    ("IBeam", "text.cur"),
    ("NWPen", "pen.cur"),
    ("No", "no.cur"),
    ("SizeNS", "down.cur"),
    ("SizeWE", "across.cur"),
    ("SizeNWSE", "falling.cur"),
    ("SizeNESW", "rising.cur"),
    ("SizeAll", "everywhere.cur"),
    ("UpArrow", "up.cur"),
    ("Hand", "hand.cur"),
    ("Pin", "pin.cur"),
    ("Person", "person.cur"),
];

#[derive(PartialEq, Debug)]
enum Whose {
    Windows,
    Ours,
    /// Chosen by the user.
    Other,
}

fn folder() -> PathBuf {
    kit::settings::folder().join("Pointers")
}

fn whose(arrow: Option<&str>, ours: &Path) -> Whose {
    let arrow = arrow.unwrap_or_default().to_lowercase();
    match () {
        _ if arrow.is_empty() || arrow.contains(r"\cursors\aero_") => Whose::Windows,
        _ if arrow.starts_with(&ours.to_string_lossy().to_lowercase()) => Whose::Ours,
        _ => Whose::Other,
    }
}

fn now() -> Whose {
    whose(registry::string(USER, KEY, "Arrow").as_deref(), &folder())
}

/// For an installation: it does not touch pointers that somebody has chosen, or chosen not to have.
pub fn offer(is_wanted: bool) {
    if is_wanted && now() != Whose::Other || now() == Whose::Ours {
        turn(true);
    }
}

pub fn turn(on: bool) -> bool {
    let record = kit::settings::folder().join("pointers.txt");
    let done = match (on, now()) {
        (true, _) => change::make(&changes(&folder()), &record).is_ok_and(|refused| refused.is_empty()),
        (false, Whose::Ours) => {
            change::undo(&record);
            true
        }
        // Others have been chosen since, and they stay.
        (false, _) => {
            let _ = std::fs::remove_file(record);
            return true;
        }
    };
    done && unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok()
}

fn changes(folder: &Path) -> Vec<Change> {
    let path = |file: &str| folder.join(file).display().to_string();
    let mut changes: Vec<Change> = FILES.iter().map(|(name, file)| text(false, KEY, name, &path(file))).collect();
    changes.push(text(false, KEY, "", NAME));
    changes.push(number(false, KEY, "Scheme Source", 1));
    changes.push(text(false, &format!(r"{KEY}\Schemes"), NAME, &FILES.map(|(_, file)| path(file)).join(",")));
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP};
    use windows::Win32::UI::WindowsAndMessaging::*;

    #[test]
    fn windows_can_read_every_pointer() {
        let drawn = Path::new(env!("CARGO_MANIFEST_DIR")).join("../icons/pointers");
        for (name, file) in FILES {
            for size in [32, 48, 64] {
                let path = HSTRING::from(drawn.join(file).as_os_str());
                let (mut about, mut picture) = (ICONINFO::default(), BITMAP::default());
                unsafe {
                    let pointer = HCURSOR(LoadImageW(None, &path, IMAGE_CURSOR, size, size, LR_LOADFROMFILE).expect(name).0);
                    GetIconInfo(pointer.into(), &mut about).unwrap();
                    GetObjectW(about.hbmColor.into(), size_of::<BITMAP>() as i32, Some((&raw mut picture).cast()));
                    let _ = (DeleteObject(about.hbmColor.into()), DeleteObject(about.hbmMask.into()), DestroyCursor(pointer));
                }
                assert_eq!((picture.bmWidth, picture.bmHeight), (size, size), "{name}");
                assert!((about.xHotspot as i32) < size && (about.yHotspot as i32) < size && !about.fIcon.as_bool());
                if name == "Arrow" {
                    assert_eq!(about.xHotspot as i32, 2 * size / 32);
                }
            }
        }
    }

    #[test]
    fn chosen_pointers_are_left_alone() {
        let ours = Path::new(r"C:\Users\Jo\AppData\Local\ksuite\Pointers");
        assert_eq!(whose(None, ours), Whose::Windows);
        assert_eq!(whose(Some(""), ours), Whose::Windows);
        assert_eq!(whose(Some(r"C:\WINDOWS\cursors\aero_arrow_l.cur"), ours), Whose::Windows);
        assert_eq!(whose(Some(r"C:\WINDOWS\Cursors\Some Set\arrow.cur"), ours), Whose::Other);
        assert_eq!(whose(Some(r"c:\users\jo\appdata\local\ksuite\pointers\arrow.cur"), ours), Whose::Ours);
    }
}
