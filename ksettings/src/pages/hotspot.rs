//! Other devices use the internet connection of this PC over Wi-Fi.

use super::Page;
use crate::rows::Row;
use crate::worker;
use std::sync::Mutex;
use windows::core::*;
use windows::Networking::Connectivity::NetworkInformation;
use windows::Networking::NetworkOperators::*;

const GLYPH: &str = "\u{E88A}";
/// Windows takes no shorter passwords.
const SHORTEST: usize = 8;

static ANSWER: Mutex<&str> = Mutex::new("");

/// Nothing if this PC cannot do it.
pub fn rows() -> Vec<Row> {
    read().unwrap_or_default()
}

fn manager() -> Result<NetworkOperatorTetheringManager> {
    let connection = NetworkInformation::GetInternetConnectionProfile()?;
    match NetworkOperatorTetheringManager::GetTetheringCapabilityFromConnectionProfile(&connection)? {
        TetheringCapability::Enabled => NetworkOperatorTetheringManager::CreateFromConnectionProfile(&connection),
        _ => Err(Error::empty()),
    }
}

fn read() -> Result<Vec<Row>> {
    let manager = manager()?;
    let (point, is_on) = (manager.GetCurrentAccessPointConfiguration()?, manager.TetheringOperationalState()? == TetheringOperationalState::On);
    let note = match (*ANSWER.lock().unwrap(), manager.ClientCount().unwrap_or(0)) {
        ("", 0) => "Other devices go online over this PC's Wi-Fi".to_string(),
        ("", 1) => "One device uses it".into(),
        ("", count) => format!("{count} devices use it"),
        (answer, _) => answer.into(),
    };
    Ok(vec![
        Row::switch(GLYPH, "Share this connection", is_on, |on| turn(move |manager| {
            let done = if on { manager.StartTetheringAsync() } else { manager.StopTetheringAsync() }?.join()?;
            if done.Status()? == TetheringOperationStatus::Success { Ok(()) } else { Err(Error::empty()) }
        })).note(note),
        Row::field("", "Its name", point.Ssid()?.to_string(), "What other devices see", |name| set(name, NetworkOperatorTetheringAccessPointConfiguration::SetSsid, 1)),
        Row::field("", "Its password", point.Passphrase()?.to_string(), "At least 8 letters or digits", |word| set(word, NetworkOperatorTetheringAccessPointConfiguration::SetPassphrase, SHORTEST)),
    ])
}

fn set(text: &str, how: fn(&NetworkOperatorTetheringAccessPointConfiguration, &HSTRING) -> Result<()>, shortest: usize) {
    let text = text.trim().to_string();
    if text.chars().count() >= shortest {
        turn(move |manager| {
            let point = manager.GetCurrentAccessPointConfiguration()?;
            how(&point, &HSTRING::from(text))?;
            manager.ConfigureAccessPointAsync(&point)?.join()
        });
    }
}

fn turn(act: impl FnOnce(&NetworkOperatorTetheringManager) -> Result<()> + Send + 'static) {
    std::thread::spawn(move || {
        worker::prepare();
        *ANSWER.lock().unwrap() = if manager().and_then(|manager| act(&manager)).is_ok() { "" } else { "Windows did not manage it. Is Wi-Fi on?" };
        worker::load(Page::Network);
    });
}
