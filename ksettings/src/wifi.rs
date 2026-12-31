//! Wireless networks: which are near, joining and forgetting them.

use crate::rows::Row;
use std::ffi::c_void;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::*;

struct Client(HANDLE);

impl Drop for Client {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

impl Client {
    fn open() -> Option<Self> {
        let (mut version, mut client) = (0, HANDLE::default());
        (unsafe { WlanOpenHandle(2, None, &mut version, &mut client) } == 0).then_some(Self(client))
    }

    fn cards(&self) -> Vec<WLAN_INTERFACE_INFO> {
        let mut list = std::ptr::null_mut();
        unsafe {
            if WlanEnumInterfaces(self.0, None, &mut list) != 0 {
                return Vec::new();
            }
            let cards = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), (*list).dwNumberOfItems as usize).to_vec();
            WlanFreeMemory(list.cast());
            cards
        }
    }
}

#[derive(Clone)]
struct Network {
    card: GUID,
    /// The bytes of its name, which need not be a text.
    id: Vec<u8>,
    name: String,
    /// What Windows remembers it as, if it was joined before.
    profile: String,
    signal: u32,
    way: Way,
    joined: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    Open,
    Password(&'static str),
    /// Companies and schools give out names and certificates.
    Other,
}

fn way(is_secured: bool, algorithm: DOT11_AUTH_ALGORITHM) -> Way {
    match algorithm {
        _ if !is_secured => Way::Open,
        DOT11_AUTH_ALGO_RSNA_PSK => Way::Password("WPA2PSK"),
        DOT11_AUTH_ALGO_WPA_PSK => Way::Password("WPAPSK"),
        DOT11_AUTH_ALGO_WPA3_SAE => Way::Password("WPA3SAE"),
        _ => Way::Other,
    }
}

/// How the wireless network in use is received.
pub struct Reception {
    /// Of 100.
    pub signal: u32,
    /// Such as 5 GHz, in thousandths of a gigahertz.
    pub frequency: u32,
    /// What card and router have agreed on, in kilobits per second.
    pub speed: u32,
}

impl Reception {
    pub fn read() -> Option<Self> {
        let client = Client::open()?;
        client.cards().into_iter().find_map(|card| {
            let link: WLAN_CONNECTION_ATTRIBUTES = client.ask(&card.InterfaceGuid, wlan_intf_opcode_current_connection)?;
            let link = link.wlanAssociationAttributes;
            Some(Self { signal: link.wlanSignalQuality, frequency: client.frequency(&card.InterfaceGuid, link.dot11Bssid)?, speed: link.ulRxRate })
        })
    }

    pub fn band(&self) -> &'static str {
        match self.frequency {
            ..3000 => "2.4 GHz",
            3000..5925 => "5 GHz",
            _ => "6 GHz",
        }
    }
}

impl Client {
    fn ask<T: Copy>(&self, card: &GUID, what: WLAN_INTF_OPCODE) -> Option<T> {
        let (mut size, mut found) = (0, std::ptr::null_mut());
        unsafe {
            if WlanQueryInterface(self.0, card, what, None, &mut size, &mut found, None) != 0 {
                return None;
            }
            let value = (size as usize >= size_of::<T>()).then(|| found.cast::<T>().read_unaligned());
            WlanFreeMemory(found);
            value
        }
    }

    /// Where the sender with this address is heard, in megahertz.
    fn frequency(&self, card: &GUID, sender: [u8; 6]) -> Option<u32> {
        let mut list = std::ptr::null_mut();
        unsafe {
            if WlanGetNetworkBssList(self.0, card, None, dot11_BSS_type_any, false, None, &mut list) != 0 {
                return None;
            }
            let all = std::slice::from_raw_parts((*list).wlanBssEntries.as_ptr(), (*list).dwNumberOfItems as usize);
            let found = all.iter().find(|entry| entry.dot11Bssid == sender).map(|entry| entry.ulChCenterFrequency / 1000);
            WlanFreeMemory(list.cast());
            found
        }
    }
}

/// Every network in reach, the joined one first and then the strongest.
pub fn rows() -> Vec<Row> {
    let Some(client) = Client::open() else { return Vec::new() };
    let mut near: Vec<Network> = Vec::new();
    for card in client.cards() {
        // The answer to this comes later and shows when the page is read again.
        unsafe { WlanScan(client.0, &card.InterfaceGuid, None, None, None) };
        for network in networks(&client, card.InterfaceGuid) {
            match near.iter_mut().find(|known| known.id == network.id && known.card == network.card) {
                Some(known) if network.joined || !network.profile.is_empty() => *known = network,
                Some(_) => {}
                None => near.push(network),
            }
        }
    }
    near.sort_by_key(|network| (!network.joined, std::cmp::Reverse(network.signal)));
    near.truncate(24);
    near.into_iter().map(row).collect()
}

fn networks(client: &Client, card: GUID) -> Vec<Network> {
    let mut list = std::ptr::null_mut();
    unsafe {
        if WlanGetAvailableNetworkList(client.0, &card, 0, None, &mut list) != 0 {
            return Vec::new();
        }
        let all = std::slice::from_raw_parts((*list).Network.as_ptr(), (*list).dwNumberOfItems as usize);
        let named = all.iter().filter(|network| network.dot11Ssid.uSSIDLength > 0).map(|network| {
            let id = network.dot11Ssid.ucSSID[..(network.dot11Ssid.uSSIDLength as usize).min(32)].to_vec();
            Network {
                card,
                name: String::from_utf8_lossy(&id).into_owned(),
                id,
                profile: String::from_utf16_lossy(network.strProfileName.split(|unit| *unit == 0).next().unwrap_or_default()),
                signal: network.wlanSignalQuality,
                way: way(network.bSecurityEnabled.as_bool(), network.dot11DefaultAuthAlgorithm),
                joined: network.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
            }
        }).collect();
        WlanFreeMemory(list.cast::<c_void>());
        named
    }
}

fn row(network: Network) -> Row {
    let glyph = match network.signal {
        0..=25 => "\u{E872}",
        26..=50 => "\u{E873}",
        51..=75 => "\u{E874}",
        _ => "\u{E701}",
    };
    let (name, own) = (network.name.clone(), network.clone());
    if network.joined {
        return Row::careful(glyph, name, "Forget", move || forget(&own)).note("Connected");
    }
    match network.way {
        _ if !network.profile.is_empty() => Row::button(glyph, name, "Connect", move || join(&own, None)).note("Known"),
        Way::Open => Row::button(glyph, name, "Connect", move || join(&own, None)).note("No password, so others can listen in"),
        Way::Password(_) => Row::secret(glyph, name, "Password", move |password| join(&own, Some(password))),
        Way::Other => Row::value(glyph, name, "Needs an account"),
    }
}

fn forget(network: &Network) {
    if let Some(client) = Client::open() {
        unsafe { WlanDeleteProfile(client.0, &network.card, &HSTRING::from(network.profile.as_str()), None) };
    }
}

/// Joins a network and waits a moment for it, so that the page then shows what became of it.
fn join(network: &Network, password: Option<&str>) {
    let Some(client) = Client::open() else { return };
    let name = if network.profile.is_empty() { &network.name } else { &network.profile };
    unsafe {
        if network.profile.is_empty() {
            let (Some(profile), mut reason) = (profile(network, password), 0) else { return };
            if WlanSetProfile(client.0, &network.card, 0, &HSTRING::from(profile), PCWSTR::null(), true, None, &mut reason) != 0 {
                return;
            }
        }
        let name = HSTRING::from(name.as_str());
        let how = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(name.as_ptr()),
            dot11BssType: dot11_BSS_type_infrastructure,
            ..Default::default()
        };
        if WlanConnect(client.0, &network.card, &how, None) != 0 {
            return;
        }
    }
    let is_joined = || networks(&client, network.card).iter().any(|near| near.joined && near.id == network.id);
    for _ in 0..24 {
        std::thread::sleep(Duration::from_millis(400));
        if is_joined() {
            return;
        }
    }
    // A network that was never reached is most likely one with a wrong password, which has to be asked again.
    if password.is_some() {
        forget(&Network { profile: network.name.clone(), ..network.clone() });
    }
}

/// How Windows wants a network described.
fn profile(network: &Network, password: Option<&str>) -> Option<String> {
    let safe = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let id: String = network.id.iter().map(|byte| format!("{byte:02X}")).collect();
    let (kind, cipher, key) = match (network.way, password) {
        (Way::Open, _) => ("open", "none", String::new()),
        (Way::Password(kind), Some(password)) if (8..=64).contains(&password.len()) => {
            let key = format!("<sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>", safe(password));
            (kind, "AES", key)
        }
        _ => return None,
    };
    Some(format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{}</name>\
         <SSIDConfig><SSID><hex>{id}</hex></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>auto</connectionMode>\
         <MSM><security><authEncryption><authentication>{kind}</authentication><encryption>{cipher}</encryption><useOneX>false</useOneX></authEncryption>\
         {key}</security></MSM></WLANProfile>", safe(&network.name)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_is_described_the_way_windows_wants() {
        let mut home = Network { card: GUID::zeroed(), id: b"A<b".to_vec(), name: "A<b".into(), profile: String::new(), signal: 80, way: Way::Password("WPA2PSK"), joined: false };
        let text = profile(&home, Some("salt&pepper")).unwrap();
        assert!(text.contains("<name>A&lt;b</name>") && text.contains("<hex>413C62</hex>") && text.contains("salt&amp;pepper") && text.contains("WPA2PSK"));
        assert!(profile(&home, Some("short")).is_none() && profile(&home, None).is_none());
        home.way = Way::Open;
        assert!(profile(&home, None).unwrap().contains("<authentication>open</authentication>"));
        assert_eq!((way(false, DOT11_AUTH_ALGO_80211_OPEN), way(true, DOT11_AUTH_ALGO_RSNA)), (Way::Open, Way::Other));
    }

    /// Asks Windows whether it would take a description, without keeping it.
    #[test]
    #[ignore = "needs a wireless card"]
    fn near_networks() {
        let client = Client::open().expect("the wireless service");
        for card in client.cards() {
            for network in networks(&client, card.InterfaceGuid) {
                println!("a network with a name of {} letters, {}%, {:?}, known: {}", network.name.chars().count(), network.signal, network.way, !network.profile.is_empty());
            }
        }
    }

    #[test]
    fn a_band_is_told_by_its_frequency() {
        let band = |frequency| Reception { signal: 0, frequency, speed: 0 }.band();
        assert_eq!([2412, 2484, 5180, 5885, 5955, 7115].map(band), ["2.4 GHz", "2.4 GHz", "5 GHz", "5 GHz", "6 GHz", "6 GHz"]);
    }
}
