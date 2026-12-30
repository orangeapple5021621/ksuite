//! Every way into a network, instead of the Control Panel's "Network Connections".

use super::{ask, vpn, List};
use crate::admin::quietly;
use crate::pages::network;
use crate::rows::{Group, Row};
use crate::wmi::{Directory, Thing};
use kit::registry::{lines, number, string, MACHINE};
use std::net::Ipv4Addr;
use std::sync::Mutex;

const INTERFACES: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
const ON: u64 = 1;

static LIST: List = List::new();
/// The address, mask and gateway that are being typed, and for which adapter.
static DRAFT: Mutex<(String, [String; 3])> = Mutex::new((String::new(), [String::new(), String::new(), String::new()]));

pub fn read() -> Vec<Group> {
    let mut all = Directory::open(r"root\StandardCimv2").and_then(|network| network.find("SELECT * FROM MSFT_NetAdapter WHERE Hidden = FALSE")).unwrap_or_default();
    all.sort_by_key(|adapter| (adapter.number("MediaConnectState") != ON, adapter.text("Name").to_lowercase()));
    let (real, made): (Vec<Thing>, Vec<Thing>) = all.into_iter().partition(|adapter| adapter.is("HardwareInterface") && !adapter.is("Virtual"));
    vec![
        Group::new("In this PC", real.iter().flat_map(rows).collect()),
        Group::new("Made by programs", made.iter().flat_map(rows).collect()),
        Group::new("VPN", vpn::rows()),
        Group::new("A new VPN", vpn::draft()),
        Group::new("When something is wrong", vec![
            Row::button("\u{E72C}", "Forget the addresses of websites", "Forget", || _ = quietly("ipconfig.exe", &["/flushdns"])).note("Helps when a site has moved or does not open"),
            Row::careful("\u{E7BA}", "Set up all networks anew", "Reset", || ask(&["reset network"])).note("Counts after a restart. VPN programs may have to be installed again"),
        ]),
    ]
}

fn rows(adapter: &Thing) -> Vec<Row> {
    let (name, id) = (adapter.text("Name"), adapter.text("InterfaceGuid"));
    let is_on = adapter.number("InterfaceAdminStatus") == ON;
    let is_connected = adapter.number("MediaConnectState") == ON;
    let state = match (is_on, is_connected) {
        (false, _) => "Switched off".into(),
        (_, false) => "Not connected".into(),
        _ => network::speed(adapter.number("ReceiveLinkSpeed")),
    };
    let is_wireless = [9, 71].contains(&adapter.number("InterfaceType"));
    let glyph = if is_wireless { "\u{E701}" } else { "\u{E839}" };
    LIST.entry(&id, glyph, name.clone(), format!("{state}  \u{B7}  {}", adapter.text("InterfaceDescription")), || {
        let own = name.clone();
        let mut rows = vec![Row::switch("", "On", is_on, move |on| ask(&["adapter", &own, if on { "on" } else { "off" }]))];
        if is_on {
            rows.extend(address(&name, &id));
            rows.extend(network::name_servers(&id));
            let own = name.clone();
            rows.push(Row::button("", "Ask the router for a new address", "Renew", move || ask(&["adapter", &own, "renew"])));
        }
        let own = name.clone();
        rows.push(Row::field("", "Name", name.clone(), "A name for it", move |new| ask(&["name adapter", &own, new])));
        rows.push(Row::value("", "Its number (MAC)", adapter.text("PermanentAddress").as_bytes().chunks(2).map(String::from_utf8_lossy).collect::<Vec<_>>().join("-")));
        rows
    })
}

/// How the PC gets its address on this network, and which one it has.
fn address(name: &str, id: &str) -> Vec<Row> {
    let key = format!(r"{INTERFACES}\{id}");
    let is_automatic = number(MACHINE, &key, "EnableDHCP") != Some(0);
    let own = |value: &str| lines(MACHINE, &key, value).into_iter().next().unwrap_or_default();
    let given = |value: &str| string(MACHINE, &key, value).unwrap_or_default();
    let now = if is_automatic {
        [given("DhcpIPAddress"), given("DhcpSubnetMask"), lines(MACHINE, &key, "DhcpDefaultGateway").into_iter().next().unwrap_or_default()]
    } else {
        [own("IPAddress"), own("SubnetMask"), own("DefaultGateway")]
    };
    let mut draft = DRAFT.lock().unwrap();
    let is_typing = draft.0 == id;
    let shown = if is_typing { draft.1.clone() } else { now.clone() };
    let (adapter, key, start) = (name.to_string(), id.to_string(), now);
    let mut rows = vec![Row::pick("", "Address", vec!["Automatic".into(), "By hand".into()], (!is_automatic || is_typing) as usize, move |by_hand| {
        if by_hand == 1 {
            *DRAFT.lock().unwrap() = (key.clone(), start.clone());
        } else {
            *DRAFT.lock().unwrap() = Default::default();
            if !is_automatic {
                ask(&["address", &adapter, "", "", ""]);
            }
        }
    }).note(if shown[0].is_empty() || is_typing { String::new() } else { format!("{}, router {}", shown[0], shown[2]) })];
    if !is_automatic && !is_typing {
        *draft = (id.into(), shown.clone());
    }
    if !is_automatic || is_typing {
        for (at, (title, hint)) in [("This PC", "192.168.1.20"), ("Mask", "255.255.255.0"), ("Router", "192.168.1.1")].into_iter().enumerate() {
            rows.push(Row::field("", title, shown[at].clone(), hint, move |text| DRAFT.lock().unwrap().1[at] = text.into()));
        }
        if is_whole(&shown[0], &shown[1], &shown[2]) {
            let adapter = name.to_string();
            rows.push(Row::button("", "All set", "Use it", move || {
                ask(&["address", &adapter, &shown[0], &shown[1], &shown[2]]);
                *DRAFT.lock().unwrap() = Default::default();
            }));
        }
    }
    rows
}

/// Whether these can be used together: a mask is a row of ones, and the router is on the same network.
fn is_whole(address: &str, mask: &str, router: &str) -> bool {
    let read = |text: &str| text.parse::<Ipv4Addr>().ok().map(u32::from);
    let (Some(address), Some(mask)) = (read(address), read(mask)) else { return false };
    let fits = mask != 0 && (!mask).wrapping_add(1) & !mask == 0;
    fits && (router.is_empty() || read(router).is_some_and(|router| router & mask == address & mask && router != address))
}

/// These run with administrator rights.
pub fn set(name: &str, what: &str) -> bool {
    match what {
        "on" | "off" => quietly("netsh.exe", &["interface", "set", "interface", &format!("name={name}"), &format!("admin={}", if what == "on" { "enabled" } else { "disabled" })]),
        "renew" => quietly("ipconfig.exe", &["/renew", name]),
        _ => false,
    }
}

pub fn rename(name: &str, new: &str) -> bool {
    !new.is_empty() && quietly("netsh.exe", &["interface", "set", "interface", &format!("name={name}"), &format!("newname={new}")])
}

pub fn use_address(name: &str, address: &str, mask: &str, router: &str) -> bool {
    let name = format!("name={name}");
    if address.is_empty() {
        return quietly("netsh.exe", &["interface", "ipv4", "set", "address", &name, "source=dhcp"]);
    }
    let gateway = if router.is_empty() { "none" } else { router };
    is_whole(address, mask, router) && quietly("netsh.exe", &["interface", "ipv4", "set", "address", &name, "source=static", &format!("address={address}"), &format!("mask={mask}"), &format!("gateway={gateway}")])
}

pub fn reset() -> bool {
    // The second one reports trouble with entries that nobody may write, although it has done its work.
    quietly("netsh.exe", &["winsock", "reset"]) | quietly("netsh.exe", &["int", "ip", "reset"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_that_work_together_are_used() {
        assert!(is_whole("192.168.1.20", "255.255.255.0", "192.168.1.1") && is_whole("10.0.0.5", "255.0.0.0", ""));
        assert!(!is_whole("192.168.1.20", "255.255.255.0", "192.168.2.1") && !is_whole("192.168.1.20", "255.0.255.0", "") && !is_whole("192.168.1.20", "0.0.0.0", ""));
        assert!(!is_whole("192.168.1.1", "255.255.255.0", "192.168.1.1") && !is_whole("home", "255.255.255.0", ""));
        assert!(!use_address("Ethernet", "1.2.3.4", "all", "") && !set("Ethernet", "explode") && !rename("Ethernet", ""));
    }
}
