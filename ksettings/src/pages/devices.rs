//! Bluetooth, the devices that belong to this PC, printers and scanners.

use super::nearby::{Finder, Question, Search};
use crate::radio;
use crate::rows::{Group, Row};
use crate::worker;
use windows::core::*;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::*;
use windows::Devices::Radios::RadioKind;
use windows::Foundation::TypedEventHandler;

const GLYPH: &str = "\u{E702}";

/// The id and the name of everything that wants to be found.
static FINDER: Finder<(String, String)> = Finder::new();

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
    let send = |sender| Row::program("\u{E8EA}", "Send files to a phone", sender, "").note("With a code to scan, straight through your own network. The phone can send some back");
    groups.extend(kit::sibling("ksend.exe").map(|sender| Group::new("A phone nearby", vec![send(sender)])));
    groups.extend(super::printers::read());
    groups.extend(super::scanners::read());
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
    match &*FINDER.search() {
        Search::Quiet => vec![look("Look around")],
        Search::Busy(name, what) => vec![Row::value(GLYPH, name.as_str(), what.as_str())],
        Search::Looking(found) => {
            let looking = Row::value("\u{E710}", "Something new", "Looking around\u{2026}").note("Takes about half a minute");
            offers(found).chain([looking]).collect()
        }
        Search::Found(found) => {
            let again = look("Look again").note(if found.is_empty() { "Nothing was found. Is pairing on?" } else { "Turn on pairing on the device first" });
            offers(found).chain([again]).collect()
        }
    }
}

fn offers(found: &[(String, String)]) -> impl Iterator<Item = Row> + '_ {
    found.iter().map(|(id, name)| {
        let (id, shown) = (id.clone(), name.clone());
        Row::button(GLYPH, name.as_str(), "Pair", move || pair(id.clone(), shown.clone()))
    })
}

fn look_around() {
    let which = [BluetoothDevice::GetDeviceSelectorFromPairingState(false), BluetoothLEDevice::GetDeviceSelectorFromPairingState(false)];
    let questions = which.into_iter().flatten().map(|which| Question { which: which.to_string(), wanted: &[], kind: DeviceInformationKind::AssociationEndpoint });
    let read = |one: &DeviceInformation| Some((one.Id().ok()?.to_string(), one.Name().ok()?.to_string()));
    FINDER.look(questions.collect(), read, |found, one| {
        // Many do not tell their name at once, or never.
        let is_new = !one.1.is_empty() && !found.iter().any(|(_, name)| *name == one.1);
        if is_new {
            found.push(one);
        }
        is_new
    });
}

fn pair(id: String, name: String) {
    FINDER.busy(&name, "Pairing\u{2026}");
    std::thread::spawn(move || {
        worker::prepare();
        let worked = join(&id, &name).unwrap_or(false);
        if !worked {
            FINDER.busy(&name, "It did not answer");
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        FINDER.set(Search::Quiet);
    });
}

fn join(id: &str, name: &str) -> Result<bool> {
    let pairing = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id))?.join()?.Pairing()?.Custom()?;
    let name = name.to_string();
    pairing.PairingRequested(&TypedEventHandler::new(move |_, request: Ref<DevicePairingRequestedEventArgs>| {
        let request = request.ok()?;
        // Keyboards want a number typed on them; everything else was chosen by the user right here.
        if request.PairingKind()? == DevicePairingKinds::DisplayPin {
            FINDER.busy(&name, &format!("Type {} on it", request.Pin()?));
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
