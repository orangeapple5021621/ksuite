//! What is written in a file about itself, such as the camera of a photo or the artist of a song.

use super::{complain, MORE};
use crate::rows::Row;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{PROPERTYKEY, S_OK};
use windows::Win32::Storage::EnhancedStorage::PKEY_PropList_FullDetails;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};

/// Said by the page itself already, or by other rows of it.
const SAID: [&str; 17] = [
    "System.ItemNameDisplay",
    "System.ItemTypeText",
    "System.ItemType",
    "System.ItemFolderPathDisplay",
    "System.ItemFolderNameDisplay",
    "System.DateCreated",
    "System.DateModified",
    "System.DateAccessed",
    "System.Size",
    "System.FileAttributes",
    "System.FileOwner",
    "System.ComputerName",
    "System.OfflineAvailability",
    "System.OfflineStatus",
    "System.SharedWith",
    "System.IsShared",
    "System.Link.TargetParsingPath",
];

/// Worth a row even where nothing is written yet, because people write these themselves.
const WRITTEN: [&str; 14] = [
    "System.Title",
    "System.Subject",
    "System.Rating",
    "System.Keywords",
    "System.Comment",
    "System.Author",
    "System.Copyright",
    "System.Photo.DateTaken",
    "System.Music.Artist",
    "System.Music.AlbumTitle",
    "System.Music.AlbumArtist",
    "System.Music.TrackNumber",
    "System.Music.Genre",
    "System.Media.Year",
];

struct Detail {
    key: PROPERTYKEY,
    name: String,
    value: String,
    may_change: bool,
}

pub fn rows(path: &Path) -> Vec<Row> {
    let file = path.to_path_buf();
    MORE.entry("details", "\u{E946}", "What is written in it", "Such as the camera of a photo, or the artist of a song", move || {
        let all = with_windows({ let file = file.clone(); move || read(&file) }).unwrap_or_default();
        if all.is_empty() {
            return vec![Row::value("", "Nothing", "")];
        }
        let personal: Vec<PROPERTYKEY> = all.iter().filter(|detail| detail.may_change && !detail.value.is_empty()).map(|detail| detail.key).collect();
        let mut rows: Vec<Row> = all.into_iter().map(|detail| row(&file, detail)).collect();
        if !personal.is_empty() {
            rows.push(Row::careful("\u{E74D}", "Take out all that can be changed", "Take out", move || {
                let (file, keys) = (file.clone(), personal.clone());
                if with_windows(move || keys.iter().map(|key| write(&file, key, "")).collect::<Result<Vec<_>>>()).is_none() {
                    complain("Some of it stays, because the file is in use or does not allow it");
                }
            }).note("Before you give the file to others: what it says about you, your camera and the place"));
        }
        rows
    })
}

fn row(file: &Path, detail: Detail) -> Row {
    if !detail.may_change {
        return Row::value("", detail.name, "").note(detail.value);
    }
    let (file, key) = (file.to_path_buf(), detail.key);
    Row::field("", detail.name, detail.value, "Nothing", move |text| {
        let (file, text) = (file.clone(), text.to_string());
        if with_windows(move || write(&file, &key, &text)).is_none() {
            complain("That could not be written into the file");
        }
    })
}

/// What reads the files belongs to other programs in part, and expects a thread of the usual kind.
fn with_windows<T: Send + 'static>(act: impl FnOnce() -> Result<T> + Send + 'static) -> Option<T> {
    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let result = act().ok();
        CoUninitialize();
        result
    }).join().ok()?
}

fn read(path: &PathBuf) -> Result<Vec<Detail>> {
    unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(path.as_path()), None)?;
        let all: IPropertyDescriptionList = item.GetPropertyDescriptionList(&PKEY_PropList_FullDetails)?;
        let all = (0..all.GetCount()?).map(|i| all.GetAt(i)).collect::<Result<Vec<IPropertyDescription>>>()?;
        let changes = changeable(&item, &all);
        let store: IPropertyStore = item.GetPropertyStore(GPS_DEFAULT)?;
        let detail = |about: IPropertyDescription| -> Result<Option<Detail>> {
            let key = key_of(&about)?;
            let is_group = about.GetTypeFlags(PDTF_ISGROUP)? == PDTF_ISGROUP;
            let id = text(about.GetCanonicalName()?);
            if is_group || SAID.contains(&id.as_str()) {
                return Ok(None);
            }
            // Windows has words for "not there" in part, such as "Unrated".
            let value = store.GetValue(&key).ok().filter(|value| !value.is_empty());
            let value = value.and_then(|value| about.FormatForDisplay(&value, PDFF_DEFAULT).ok()).map_or(String::new(), |value| text(value));
            // Marks for the direction of writing stand between the parts of a date.
            let value = value.replace(['\u{200E}', '\u{200F}'], "").trim().to_string();
            let may_change = changes.contains(&key);
            Ok(Some(Detail { key, name: text(about.GetDisplayName()?), value, may_change }).filter(|detail| !detail.value.is_empty() || may_change && WRITTEN.contains(&id.as_str())))
        };
        Ok(all.into_iter().filter_map(|about| detail(about).ok().flatten()).collect())
    }
}

/// What can be written into the file. Many kinds cannot be changed at all, and one that is open for this cannot
/// be read at the same time.
unsafe fn changeable(item: &IShellItem2, all: &[IPropertyDescription]) -> Vec<PROPERTYKEY> {
    let store = item.GetPropertyStore::<IPropertyStore>(GPS_READWRITE).and_then(|store| store.cast::<IPropertyStoreCapabilities>());
    let Ok(store) = store else { return Vec::new() };
    all.iter().filter_map(|about| key_of(about).ok()).filter(|key| store.IsPropertyWritable(key) == S_OK).collect()
}

unsafe fn key_of(about: &IPropertyDescription) -> Result<PROPERTYKEY> {
    let mut key = PROPERTYKEY::default();
    about.GetPropertyKey(&mut key)?;
    Ok(key)
}

/// Without a text it is taken out.
fn write(path: &Path, key: &PROPERTYKEY, text: &str) -> Result<()> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreFromParsingName(&HSTRING::from(path), None, GPS_READWRITE)?;
        let mut value = PROPVARIANT::default();
        if !text.is_empty() {
            value = PROPVARIANT::from(text);
            description(key)?.CoerceToCanonicalValue(&mut value)?;
        }
        store.SetValue(key, &value)?;
        store.Commit()
    }
}

unsafe fn description(key: &PROPERTYKEY) -> Result<IPropertyDescription> {
    let mut found = std::ptr::null_mut();
    PSGetPropertyDescription(key, &IPropertyDescription::IID, &mut found)?;
    Ok(IPropertyDescription::from_raw(found))
}

unsafe fn text(words: PWSTR) -> String {
    let text = words.to_string().unwrap_or_default();
    CoTaskMemFree(Some(words.0.cast()));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_says_who_made_it() {
        let file = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\where.exe");
        let all = with_windows(move || read(&file)).unwrap();
        assert!(all.iter().any(|detail| detail.value.contains("Microsoft")) && all.iter().all(|detail| !detail.may_change));
    }

    #[test]
    fn a_photo_can_be_told_something_and_forgets_it() {
        let file = std::env::temp_dir().join(format!("ksettings photo {}.jpg", std::process::id()));
        std::fs::write(&file, PHOTO).unwrap();
        let find = |name: &'static str| {
            let file = file.clone();
            with_windows(move || read(&file)).unwrap().into_iter().find(|detail| detail.name == name)
        };
        let title = find("Title").expect("a title can be given");
        assert!(title.value.is_empty() && title.may_change);
        let (at, key) = (file.clone(), title.key);
        with_windows(move || write(&at, &key, "At the lake")).unwrap();
        assert_eq!(find("Title").unwrap().value, "At the lake");
        let at = file.clone();
        with_windows(move || write(&at, &key, "")).unwrap();
        assert_eq!(find("Title").unwrap().value, "");
        std::fs::remove_file(&file).unwrap();
    }

    const PHOTO: &[u8] = include_bytes!("dot.jpg");
}
