//! The switches for Wi-Fi and Bluetooth.

use windows::core::Result;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};

fn find(kind: RadioKind) -> Result<Option<Radio>> {
    let all = Radio::GetRadiosAsync()?.join()?;
    Ok(all.into_iter().find(|radio| radio.Kind() == Ok(kind)))
}

/// On or off, or None if this PC has no such radio.
pub fn state(kind: RadioKind) -> Option<bool> {
    Some(find(kind).ok()??.State().ok()? == RadioState::On)
}

pub fn set(kind: RadioKind, on: bool) {
    let state = if on { RadioState::On } else { RadioState::Off };
    if let Ok(Some(radio)) = find(kind) {
        let _ = Radio::RequestAccessAsync().and_then(|access| access.join());
        let _ = radio.SetStateAsync(state).and_then(|done| done.join());
    }
}
