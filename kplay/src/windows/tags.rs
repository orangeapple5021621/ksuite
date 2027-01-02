//! What Windows knows about a file.

use crate::tags::Tags;
use std::path::Path;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToStringAlloc, PropVariantToUInt64};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreFromParsingName, GPS_DEFAULT};

pub fn read(path: &Path) -> Tags {
    let store: Result<IPropertyStore> = unsafe { SHGetPropertyStoreFromParsingName(&HSTRING::from(path), None, GPS_DEFAULT) };
    let Ok(store) = store else { return Tags::default() };
    let text = |key: &PROPERTYKEY| unsafe {
        let text = store.GetValue(key).and_then(|value| PropVariantToStringAlloc(&value)).ok()?;
        let owned = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        owned.map(|text| text.trim().replace(['\t', '\n', '\r'], " "))
    };
    let number = |key: &PROPERTYKEY| unsafe { store.GetValue(key).and_then(|value| PropVariantToUInt64(&value)) }.unwrap_or(0);
    Tags {
        title: text(&PKEY_Title).unwrap_or_default(),
        artist: text(&PKEY_Music_DisplayArtist).filter(|artist| !artist.is_empty()).or_else(|| text(&PKEY_Music_AlbumArtist)).unwrap_or_default(),
        album: text(&PKEY_Music_AlbumTitle).unwrap_or_default(),
        number: number(&PKEY_Music_TrackNumber) as u32,
        length: Duration::from_nanos(number(&PKEY_Media_Duration).saturating_mul(100)),
    }
}
