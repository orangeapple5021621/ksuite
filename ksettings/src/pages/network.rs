//! The connections in use, Mullvad, Wi-Fi and the proxy.

use crate::rows::{Group, Row};
use crate::{admin, radio, wifi};
use kit::mullvad::{self, Tunnel};
use kit::registry::{number, text, USER};
use windows::core::*;
use windows::Devices::Radios::RadioKind;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::NetworkListManager::*;
use windows::Win32::Networking::WinInet::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR_IN, SOCKET_ADDRESS};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

const INTERNET: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
const SERVERS: [(&str, &str); 4] = [
    ("Automatic", ""),
    ("Cloudflare", "1.1.1.1,1.0.0.1"),
    ("Quad9, blocks harmful sites", "9.9.9.9,149.112.112.112"),
    ("AdGuard, blocks ads", "94.140.14.14,94.140.15.15"),
];

pub fn read() -> Vec<Group> {
    let mut groups: Vec<Group> = connections();
    if groups.is_empty() {
        groups.push(Group::new("Connection", vec![Row::value("\u{E774}", "Internet", "Not connected")]));
    }
    let mut wireless = Vec::new();
    if let Some(on) = radio::state(RadioKind::WiFi) {
        wireless.push(Row::switch("\u{E701}", "Wi-Fi", on, |on| radio::set(RadioKind::WiFi, on)));
        if on {
            wireless.extend(wifi::rows());
        }
    }
    groups.insert(0, Group::new("Private connection", vpn().into_iter().collect()));
    groups.push(Group::new("Wi-Fi", wireless));
    groups.push(Group::new("Hotspot", super::hotspot::rows()));
    groups.push(Group::new("Proxy", proxy()));
    groups
}

/// Wi-Fi on or off, and the way to everything else about networks.
pub fn at_hand() -> Vec<Row> {
    let wifi = radio::state(RadioKind::WiFi).map(|on| Row::switch("\u{E701}", "Wi-Fi", on, |on| radio::set(RadioKind::WiFi, on)));
    wifi.into_iter().chain([Row::inside("\u{E774}", "Networks", super::Page::Network).note("Choose another Wi-Fi, a hotspot or a VPN")]).collect()
}

fn proxy() -> Vec<Row> {
    let on = number(USER, INTERNET, "ProxyEnable") == Some(1);
    let server = text(USER, INTERNET, "ProxyServer").unwrap_or_default();
    let script = text(USER, INTERNET, "AutoConfigURL").unwrap_or_default();
    let (known, also) = (server.clone(), script.clone());
    let mut rows = vec![Row::switch("\u{E968}", "Send everything through a proxy", on, {
        let (server, script) = (server.clone(), script.clone());
        move |on| use_proxy(on, &server, &script)
    })];
    if on || !server.is_empty() {
        rows.push(Row::field("\u{E968}", "Its address", server, "server:port", move |server| use_proxy(on, server, &also)));
    }
    rows.push(Row::field("\u{E943}", "Setup script", script, "Address of the script", move |script| use_proxy(on, &known, script)).note("Only if your company or school gave you one"));
    rows
}

/// Browsers and other programs that are open use it from now on.
fn use_proxy(on: bool, server: &str, script: &str) {
    let mut flags = PROXY_TYPE_DIRECT;
    if on {
        flags |= PROXY_TYPE_PROXY;
    }
    if !script.is_empty() {
        flags |= PROXY_TYPE_AUTO_PROXY_URL;
    }
    let units = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (mut server, mut script, mut near) = (units(server), units(script), units("<local>"));
    let words = |what, text: &mut Vec<u16>| INTERNET_PER_CONN_OPTIONW { dwOption: what, Value: INTERNET_PER_CONN_OPTIONW_0 { pszValue: PWSTR(text.as_mut_ptr()) } };
    let mut options = [
        INTERNET_PER_CONN_OPTIONW { dwOption: INTERNET_PER_CONN_FLAGS, Value: INTERNET_PER_CONN_OPTIONW_0 { dwValue: flags } },
        words(INTERNET_PER_CONN_PROXY_SERVER, &mut server),
        words(INTERNET_PER_CONN_PROXY_BYPASS, &mut near),
        words(INTERNET_PER_CONN_AUTOCONFIG_URL, &mut script),
    ];
    let list = INTERNET_PER_CONN_OPTION_LISTW {
        dwSize: size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
        dwOptionCount: options.len() as u32,
        pOptions: options.as_mut_ptr(),
        ..Default::default()
    };
    unsafe {
        let _ = InternetSetOptionW(None, INTERNET_OPTION_PER_CONNECTION_OPTION, Some((&raw const list).cast()), list.dwSize);
        let _ = InternetSetOptionW(None, INTERNET_OPTION_SETTINGS_CHANGED, None, 0);
        let _ = InternetSetOptionW(None, INTERNET_OPTION_REFRESH, None, 0);
    }
}

/// Who turns the names of websites into addresses on this connection.
pub fn name_servers(adapter: &str) -> Option<Row> {
    let id = guid(adapter)?;
    let mut settings = DNS_INTERFACE_SETTINGS { Version: 1, ..Default::default() };
    let own = unsafe {
        if GetInterfaceDnsSettings(id, &mut settings).is_err() {
            return None;
        }
        let own = if settings.NameServer.is_null() { String::new() } else { settings.NameServer.to_string().unwrap_or_default() };
        FreeInterfaceDnsSettings(&mut settings);
        own.replace(' ', ",")
    };
    let mut known: Vec<(String, String)> = SERVERS.iter().map(|(name, servers)| (name.to_string(), servers.to_string())).collect();
    if !known.iter().any(|(_, servers)| *servers == own) {
        known.push((own.clone(), own.clone()));
    }
    let chosen = known.iter().position(|(_, servers)| *servers == own)?;
    let (names, servers): (Vec<String>, Vec<String>) = known.into_iter().unzip();
    let adapter = adapter.to_string();
    Some(Row::pick("\u{E8F1}", "Name servers", names, chosen, move |i| _ = admin::ask(&["name servers", &adapter, &servers[i]])))
}

fn trusted(adapter: &str) -> Option<Row> {
    let network = network_of(guid(adapter)?).ok()?;
    let is_private = unsafe { network.GetCategory() }.ok()? != NLM_NETWORK_CATEGORY_PUBLIC;
    let adapter = adapter.to_string();
    Some(Row::switch("\u{E716}", "Other devices can find this PC", is_private, move |on| {
        admin::ask(&["trust", &adapter, if on { "yes" } else { "no" }]);
    }).note("Only for networks you trust, such as the one at home"))
}

fn network_of(adapter: GUID) -> Result<INetwork> {
    unsafe {
        let manager: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
        let all = manager.GetNetworkConnections()?;
        loop {
            let (mut next, mut count) = ([None], 0);
            all.Next(&mut next, Some(&mut count))?;
            let Some(connection) = next[0].take().filter(|_| count == 1) else { return Err(Error::empty()) };
            if connection.GetAdapterId()? == adapter {
                return connection.GetNetwork();
            }
        }
    }
}

/// An adapter's name is its id in braces.
fn guid(adapter: &str) -> Option<GUID> {
    let plain = adapter.trim_matches(['{', '}']);
    let is_id = plain.len() == 36 && plain.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    is_id.then(|| GUID::try_from(plain).ok())?
}

/// These two run with administrator rights.
pub fn use_servers(adapter: &str, servers: &str) -> bool {
    let is_list = servers.split(',').all(|server| server.is_empty() || server.parse::<std::net::IpAddr>().is_ok());
    let Some(id) = guid(adapter).filter(|_| is_list) else { return false };
    let mut units: Vec<u16> = servers.encode_utf16().chain([0]).collect();
    let settings = DNS_INTERFACE_SETTINGS { Version: 1, Flags: DNS_SETTING_NAMESERVER as u64, NameServer: PWSTR(units.as_mut_ptr()), ..Default::default() };
    unsafe { SetInterfaceDnsSettings(id, &settings) }.is_ok()
}

pub fn trust(adapter: &str, yes: bool) -> bool {
    let category = if yes { NLM_NETWORK_CATEGORY_PRIVATE } else { NLM_NETWORK_CATEGORY_PUBLIC };
    guid(adapter).is_some_and(|id| network_of(id).and_then(|network| unsafe { network.SetCategory(category) }).is_ok())
}

fn vpn() -> Option<Row> {
    let state = mullvad::state();
    let note = match state {
        Tunnel::Unknown => return None,
        Tunnel::Off => "Your internet provider can see where you go",
        Tunnel::Moving => "Changing\u{2026}",
        Tunnel::On => "Everything goes through Mullvad",
        Tunnel::Blocked => "Mullvad blocks the internet until it is connected",
    };
    let on = !matches!(state, Tunnel::Off);
    let glyph = if on { "\u{E72E}" } else { "\u{E785}" };
    Some(Row::switch(glyph, "Mullvad VPN", on, |on| {
        mullvad::connect(on);
        // Settles within a second or two; a page read any earlier would show the old state.
        for _ in 0..20 {
            if mullvad::state() != Tunnel::Moving {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }).note(note))
}

/// One group for each connection that leads to the internet.
fn connections() -> Vec<Group> {
    let mut size = 32 * 1024u32;
    // The list holds pointers, so it needs their alignment.
    let mut buffer = vec![0u64; size as usize / 8];
    let first = buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    if unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(first), &mut size) } != 0 {
        return Vec::new();
    }
    let mut groups = Vec::new();
    let mut next = first as *const IP_ADAPTER_ADDRESSES_LH;
    while let Some(adapter) = unsafe { next.as_ref() } {
        next = adapter.Next;
        if adapter.OperStatus != IfOperStatusUp || adapter.FirstGatewayAddress.is_null() {
            continue;
        }
        let (mut addresses, mut servers) = (Vec::new(), Vec::new());
        unsafe {
            let mut unicast = adapter.FirstUnicastAddress;
            while let Some(address) = unicast.as_ref() {
                addresses.extend(ipv4(&address.Address));
                unicast = address.Next;
            }
            let mut server = adapter.FirstDnsServerAddress;
            while let Some(address) = server.as_ref() {
                servers.extend(ipv4(&address.Address));
                server = address.Next;
            }
        }
        let name = unsafe { adapter.FriendlyName.to_string() }.unwrap_or_default();
        let card = unsafe { adapter.Description.to_string() }.unwrap_or_default();
        let glyph = if adapter.IfType == IF_TYPE_IEEE80211 { "\u{E701}" } else { "\u{E839}" };
        let mut rows = vec![Row::value(glyph, name, speed(adapter.ReceiveLinkSpeed)).note(card)];
        if !addresses.is_empty() {
            rows.push(Row::value("\u{E968}", "Address on this network", addresses.join(", ")));
        }
        if !servers.is_empty() {
            rows.push(Row::value("\u{E8F1}", "Name servers in use", servers.join(", ")));
        }
        // A tunnel brings its own and does not like others to change them.
        if [IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211].contains(&adapter.IfType) {
            let id = unsafe { adapter.AdapterName.to_string() }.unwrap_or_default();
            rows.extend(name_servers(&id));
            rows.extend(trusted(&id));
        }
        groups.push(Group::new("Connection", rows));
    }
    groups
}

fn ipv4(address: &SOCKET_ADDRESS) -> Option<String> {
    unsafe {
        let family = address.lpSockaddr.as_ref()?.sa_family;
        (family == AF_INET).then(|| {
            let bytes = (*(address.lpSockaddr as *const SOCKADDR_IN)).sin_addr.S_un.S_addr.to_ne_bytes();
            bytes.map(|byte| byte.to_string()).join(".")
        })
    }
}

pub fn speed(bits: u64) -> String {
    match bits as f64 / 1e6 {
        mega if mega >= 1000.0 => format!("{} Gbps", (mega / 100.0).round() / 10.0),
        mega => format!("{mega:.0} Mbps"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_ids_and_addresses_are_taken() {
        assert!(guid("{0E796BDB-100D-47D6-A2D5-F7D2DAA51F51}").is_some() && guid("Ethernet").is_none() && guid("{}").is_none());
        assert!(!use_servers("Ethernet", "1.1.1.1") && !use_servers("{0E796BDB-100D-47D6-A2D5-F7D2DAA51F51}", "example.com"));
    }

    #[test]
    fn speeds_read_well() {
        assert_eq!((speed(1_000_000_000), speed(2_500_000_000), speed(866_700_000)), ("1 Gbps".into(), "2.5 Gbps".into(), "867 Mbps".into()));
    }
}
