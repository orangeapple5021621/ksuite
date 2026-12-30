//! Bluetooth, the devices that belong to this PC, and printers.

use super::Page;
use crate::radio;
use crate::rows::{Group, Row};
use crate::worker;
use std::sync::Mutex;
use windows::core::*;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::*;
use windows::Devices::Radios::RadioKind;
use windows::Foundation::TypedEventHandler;

const GLYPH: &str = "\u{E702}";

enum Search {
    Quiet,
    Looking,
    /// Id and name of everything that wants to be found.
    Found(Vec<(String, String)>),
    /// The name, and what is happening with it.
    Pairing(String, String),
}

static SEARCH: Mutex<Search> = Mutex::new(Search::Quiet);

pub fn read() -> Vec<Group> {
    let mut groups = match radio::state(RadioKind::Bluetooth) {
        None => vec![Group::new("", vec![Row::value(GLYPH, "Bluetooth", "This PC has none")])],
        Some(on) => {
            let mut groups = vec![Group::new("", vec![Row::switch(GLYPH, "Bluetooth", on, |on| radio::set(RadioKind::Bluetooth, on))])];
            if on {
                groups.push(Group::new("Your devices", paired()));
                groups.push(Group::new("Add a device", nearby()));
            }
            groups
        }
    };
    groups.extend(super::printers::read());
    groups
}

struct Device {
    id: String,
    name: String,
    connected: bool,
}

fn paired() -> Vec<Row> {
    let mut devices = classic(true).unwrap_or_default();
    for device in low_energy(true).unwrap_or_default() {
        if !devices.iter().any(|known| known.name == device.name) {
            devices.push(device);
        }
    }
    devices.sort_by_key(|device| (!device.connected, device.name.to_lowercase()));
    let row = |device: Device| {
        let note = if device.connected { "Connected" } else { "Not connected" };
        Row::careful(GLYPH, device.name, "Remove", move || _ = forget(&device.id)).note(note)
    };
    devices.into_iter().map(row).collect()
}

fn nearby() -> Vec<Row> {
    let look = |label| Row::button("\u{E710}", "Something new", label, look_around).note("Turn on pairing on the device first");
    match &*SEARCH.lock().unwrap() {
        Search::Quiet => vec![look("Look around")],
        Search::Looking => vec![Row::value("\u{E710}", "Something new", "Looking around\u{2026}").note("Takes about half a minute")],
        Search::Pairing(name, what) => vec![Row::value(GLYPH, name.as_str(), what.as_str())],
        Search::Found(found) => {
            let row = |(id, name): &(String, String)| {
                let (id, shown) = (id.clone(), name.clone());
                Row::button(GLYPH, name.as_str(), "Pair", move || pair(id.clone(), shown.clone()))
            };
            let again = look("Look again").note(if found.is_empty() { "Nothing was found. Is pairing on?" } else { "Turn on pairing on the device first" });
            found.iter().map(row).chain([again]).collect()
        }
    }
}

fn set(search: Search) {
    *SEARCH.lock().unwrap() = search;
    worker::load(Page::Devices);
}

fn look_around() {
    *SEARCH.lock().unwrap() = Search::Looking;
    std::thread::spawn(|| {
        worker::prepare();
        let small = std::thread::spawn(|| {
            worker::prepare();
            low_energy(false).unwrap_or_default()
        });
        let mut found: Vec<(String, String)> = Vec::new();
        for device in classic(false).unwrap_or_default().into_iter().chain(small.join().unwrap_or_default()) {
            if !device.name.is_empty() && !found.iter().any(|(_, name)| *name == device.name) {
                found.push((device.id, device.name));
            }
        }
        set(Search::Found(found));
    });
}

fn pair(id: String, name: String) {
    *SEARCH.lock().unwrap() = Search::Pairing(name.clone(), "Pairing\u{2026}".into());
    std::thread::spawn(move || {
        worker::prepare();
        let worked = join(&id, &name).unwrap_or(false);
        if !worked {
            set(Search::Pairing(name, "It did not answer".into()));
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        set(Search::Quiet);
    });
}

fn join(id: &str, name: &str) -> Result<bool> {
    let pairing = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id))?.join()?.Pairing()?.Custom()?;
    let name = name.to_string();
    pairing.PairingRequested(&TypedEventHandler::new(move |_, request: Ref<DevicePairingRequestedEventArgs>| {
        let request = request.ok()?;
        // Keyboards want a number typed on them; everything else was chosen by the user right here.
        if request.PairingKind()? == DevicePairingKinds::DisplayPin {
            set(Search::Pairing(name.clone(), format!("Type {} on it", request.Pin()?)));
        }
        request.Accept()
    }))?;
    let kinds = DevicePairingKinds::ConfirmOnly | DevicePairingKinds::DisplayPin | DevicePairingKinds::ConfirmPinMatch;
    let status = pairing.PairAsync(kinds)?.join()?.Status()?;
    Ok([DevicePairingResultStatus::Paired, DevicePairingResultStatus::AlreadyPaired].contains(&status))
}

fn forget(id: &str) -> Result<()> {
    DeviceInformation::CreateFromIdAsync(&HSTRING::from(id))?.join()?.Pairing()?.UnpairAsync()?.join()?;
    Ok(())
}

fn classic(paired: bool) -> Result<Vec<Device>> {
    let connected = |id: &HSTRING| BluetoothDevice::FromIdAsync(id)?.join()?.ConnectionStatus();
    named(&BluetoothDevice::GetDeviceSelectorFromPairingState(paired)?, paired.then_some(connected))
}

fn low_energy(paired: bool) -> Result<Vec<Device>> {
    let connected = |id: &HSTRING| BluetoothLEDevice::FromIdAsync(id)?.join()?.ConnectionStatus();
    named(&BluetoothLEDevice::GetDeviceSelectorFromPairingState(paired)?, paired.then_some(connected))
}

fn named(which: &HSTRING, status: Option<impl Fn(&HSTRING) -> Result<BluetoothConnectionStatus>>) -> Result<Vec<Device>> {
    let device = |info: DeviceInformation| {
        let id = info.Id()?;
        let connected = status.as_ref().is_some_and(|status| status(&id) == Ok(BluetoothConnectionStatus::Connected));
        Ok(Device { id: id.to_string(), name: info.Name()?.to_string(), connected })
    };
    DeviceInformation::FindAllAsyncAqsFilter(which)?.join()?.into_iter().map(device).collect()
}
