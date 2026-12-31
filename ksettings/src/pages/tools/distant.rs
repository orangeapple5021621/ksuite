//! Drives that stand in another machine and still count as drives of this PC, instead of the "iSCSI Initiator".

use super::{admin, ask, services, List};
use crate::rows::{Group, Row};
use crate::wmi::{Directory, Thing};
use windows::core::*;
use windows::Win32::System::Variant::VARIANT;

const PLACE: &str = r"root\microsoft\windows\storage";
const SERVICE: &str = "MSiSCSI";
const PORT: u16 = 3260;

static LIST: List = List::new();

pub fn read() -> Vec<Group> {
    let is_on = services::is_running(SERVICE);
    let mut groups = vec![Group::new("", vec![
        Row::switch("\u{E839}", "Use drives of other machines", is_on, |on| ask(&["distant drives", if on { "on" } else { "off" }]))
            .note("For a storage box or a server that lends whole drives (iSCSI). Shared folders do not need this"),
    ])];
    let Some(directory) = Directory::open(PLACE).ok().filter(|_| is_on) else { return groups };
    let find = |kind: &str| directory.find(&format!("SELECT * FROM {kind}")).unwrap_or_default();
    let mut machines: Vec<Row> = find("MSFT_iSCSITargetPortal").iter().flat_map(|machine| {
        let (address, port) = (machine.text("TargetPortalAddress"), machine.number("TargetPortalPortNumber"));
        LIST.entry(&address, "\u{E977}", address.clone(), if port == PORT as u64 { String::new() } else { format!("Port {port}") }, || {
            let forget = address.clone();
            vec![Row::careful("", "Forget it", "Forget", move || ask(&["distant machine", &forget, &port.to_string(), "forget"])).note("Drives that are in use stay until they are given back")]
        })
    }).collect();
    machines.push(Row::field("\u{E710}", "One more machine", "", "Its name or address", |text| match address(text) {
        Some((name, port)) => ask(&["distant machine", &name, &port.to_string(), "add"]),
        None if text.is_empty() => (),
        None => super::complain("That is no name or address of a machine"),
    }).note("Asks it at once which drives it lends"));
    groups.push(Group::new("Machines", machines));
    groups.push(Group::new("Drives", find("MSFT_iSCSITarget").iter().flat_map(drive).collect()));
    let own = find("MSFT_iSCSISession").iter().map(|session| session.text("InitiatorNodeAddress")).find(|name| !name.is_empty()).or_else(own_name);
    if let Some(own) = own {
        groups.push(Group::new("This PC", vec![Row::value("\u{E8EC}", "Name of this PC over there", own).note("The other machine may ask for it before it lends anything")]));
    }
    groups
}

fn drive(drive: &Thing) -> Vec<Row> {
    let (name, is_here) = (drive.text("NodeAddress"), drive.is("IsConnected"));
    LIST.entry(&name, "\u{EDA2}", name.clone(), if is_here { "In use" } else { "Not in use" }, || {
        let act = |what: &'static str| {
            let name = name.clone();
            move || ask(&["distant drive", &name, what])
        };
        if is_here {
            vec![
                Row::inside("", "Give it a letter, or prepare it", crate::pages::Page::Disks),
                Row::careful("", "Give it back", "Disconnect", act("off")).note("Close what is open on it first"),
            ]
        } else {
            vec![
                Row::button("", "Use it", "Connect", act("on")).note("Comes back by itself after every start"),
                Row::secret("", "Use it with a password", "Name, a colon, then the password", {
                    let name = name.clone();
                    move |text| if !text.is_empty() {
                        ask(&["distant drive", &name, &format!("on:{}", admin::seal(text))]);
                    }
                }),
            ]
        }
    })
}

fn own_name() -> Option<String> {
    let ports = Directory::open(r"root\wmi").ok()?.find("SELECT iSCSINodeName FROM MSiSCSIInitiator_MethodClass").ok()?;
    ports.first().map(|port| port.text("iSCSINodeName")).filter(|name| !name.is_empty())
}

/// `name`, `name:port` or an address of the internet, also a long one in brackets.
fn address(text: &str) -> Option<(String, u16)> {
    let text = text.trim();
    let (name, port) = match text.rsplit_once(':') {
        Some((name, port)) if !name.contains(':') || name.ends_with(']') => (name, port.parse().ok()?),
        _ => (text, PORT),
    };
    let name = name.trim_matches(['[', ']']);
    let fits = !name.is_empty() && name.len() < 254 && name.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c)) && !name.starts_with('-');
    (fits && port != 0).then(|| (name.into(), port))
}

/// This runs with administrator rights.
pub fn switch(on: bool) -> bool {
    if on { services::set(SERVICE, "auto") && (services::is_running(SERVICE) || services::set(SERVICE, "start")) } else { services::set(SERVICE, "stop") && services::set(SERVICE, "manual") }
}

/// This runs with administrator rights.
pub fn set_machine(name: &str, port: &str, what: &str) -> Result<()> {
    let ((name, _), port) = (address(name).ok_or_else(Error::empty)?, port.parse::<u16>().map_err(|_| Error::empty())?);
    let directory = Directory::open(PLACE)?;
    let kind = "MSFT_iSCSITargetPortal";
    match what {
        "add" => {
            let with = [("TargetPortalAddress", VARIANT::from(name.as_str())), ("TargetPortalPortNumber", VARIANT::from(port as i32))];
            directory.have(&directory.kind(kind)?, "New", &with).map(drop)
        }
        "forget" => {
            let all = directory.find(&format!("SELECT * FROM {kind}"))?;
            let machine = all.iter().find(|machine| machine.text("TargetPortalAddress") == name).ok_or_else(Error::empty)?;
            let with = [("TargetPortalAddress", VARIANT::from(name.as_str())), ("TargetPortalPortNumber", VARIANT::from(port as i32))];
            directory.have(machine, "Remove", &with).map(drop)
        }
        _ => Err(Error::empty()),
    }
}

/// This runs with administrator rights.
pub fn set_drive(name: &str, what: &str) -> Result<()> {
    let directory = Directory::open(PLACE)?;
    let all = directory.find("SELECT * FROM MSFT_iSCSITarget")?;
    let drive = all.iter().find(|drive| drive.text("NodeAddress") == name).ok_or_else(Error::empty)?;
    if what == "off" {
        return directory.have(drive, "Disconnect", &[]).map(drop);
    }
    let mut with = vec![("NodeAddress", VARIANT::from(name)), ("IsPersistent", VARIANT::from(true))];
    if let Some(sealed) = what.strip_prefix("on:") {
        let secret = admin::unseal(sealed).ok_or_else(Error::empty)?;
        let (who, password) = secret.split_once(':').ok_or_else(Error::empty)?;
        with.extend([("AuthenticationType", VARIANT::from("ONEWAYCHAP")), ("ChapUsername", VARIANT::from(who.trim())), ("ChapSecret", VARIANT::from(password.trim()))]);
    } else if what != "on" {
        return Err(Error::empty());
    }
    directory.have(&directory.kind("MSFT_iSCSITarget")?, "Connect", &with).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_is_a_name_or_an_address() {
        assert_eq!(address("nas"), Some(("nas".into(), 3260)));
        assert_eq!(address(" 192.168.1.9:3261 "), Some(("192.168.1.9".into(), 3261)));
        assert_eq!(address("fe80::1"), Some(("fe80::1".into(), 3260)));
        assert_eq!(address("[fe80::1]:99"), Some(("fe80::1".into(), 99)));
        assert!(address("").is_none() && address("a b").is_none() && address("nas:0").is_none() && address("nas:x").is_none() && address("-x").is_none());
    }
}
