//! What keeps the network from being quick: a measurement, and every setting of TCP, the network card and the Wi-Fi
//! that has something to do with it.

use super::probe::{self, Found, Pings, State};
use super::{ask, List};
use crate::admin::{quietly, remove, write_number, write_text};
use crate::pages::{power, Page};
use crate::rows::{Group, Row};
use crate::wifi::Reception;
use crate::wmi::{Directory, Thing};
use kit::registry::{number, subkeys, text, MACHINE};
use kit::settings::{self, Settings};
use windows::core::GUID;

const NETWORK: &str = r"root\StandardCimv2";
const PROPERTIES: &str = "SELECT * FROM MSFT_NetAdapterAdvancedPropertySettingData";
const INTERFACES: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
const DRIVERS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
/// Both together make Windows send and confirm every small packet at once.
const AT_ONCE: [&str; 2] = ["TcpAckFrequency", "TCPNoDelay"];
const MEDIA: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const BRAKE: &str = "NetworkThrottlingIndex";
/// Packets in a thousandth of a second while sound plays.
const BRAKED: u32 = 10;

/// How Windows counts the ways to grow a download.
const GROWTH: [(&str, &str); 5] = [("Never", "disabled"), ("Hardly", "highlyrestricted"), ("A little", "restricted"), ("As needed", "normal"), ("Without limit", "experimental")];
const AS_NEEDED: usize = 3;
/// How Windows counts the ways to share a line with others.
const SHARING: [&str; 7] = ["Windows' choice", "NewReno", "CTCP", "DCTCP", "LEDBAT", "CUBIC", "BBR2"];
const CUBIC: usize = 5;

const WIRELESS: GUID = GUID::from_u128(0x19cbb8fa_5279_450e_9fac_8a3d5fedd0c1);
const WIRELESS_SAVING: GUID = GUID::from_u128(0x12bbebe6_58d6_4636_95bb_3217ef867c1a);

/// Settings of network cards that cost time: what their driver calls them, what is best, and why.
const BEST: [(&str, &str, &str); 17] = [
    ("*InterruptModeration", "0", "Off: every packet is handed on at once. Costs some processor time"),
    ("*FlowControl", "0", "Off: a busy switch or router cannot make this PC wait"),
    ("*EEE", "0", "Off: the card does not doze between packets"),
    ("AdvancedEEE", "0", "Off: the card does not doze between packets"),
    ("EnableGreenEthernet", "0", "Off: the card does not save power"),
    ("GigaLite", "0", "Off: always the full speed of the cable"),
    ("PowerSavingMode", "0", "Off: the card does not save power"),
    ("*SelectiveSuspend", "0", "Off: the card never sleeps"),
    ("*PacketCoalescing", "0", "Off: packets do not wait for each other"),
    ("uAPSDSupport", "0", "Off: some routers get slow with it"),
    ("MIMOPowerSaveMode", "3", "Every antenna stays awake"),
    ("ThroughputBoosterEnabled", "0", "Off: long bursts make everybody else wait"),
    ("*RSS", "1", "On: several cores share the work"),
    ("*TCPChecksumOffloadIPv4", "3", "The card checks packets, not the processor"),
    ("*TCPChecksumOffloadIPv6", "3", "The card checks packets, not the processor"),
    ("*UDPChecksumOffloadIPv4", "3", "The card checks packets, not the processor"),
    ("*UDPChecksumOffloadIPv6", "3", "The card checks packets, not the processor"),
];

static LIST: List = List::new();

pub fn read() -> Vec<Group> {
    let network = Directory::open(NETWORK);
    let find = |question: &str| network.as_ref().ok().and_then(|network| network.find(question).ok()).unwrap_or_default();
    let cards = find("SELECT * FROM MSFT_NetAdapter WHERE Hidden = FALSE AND Virtual = FALSE AND HardwareInterface = TRUE");
    let settings = find(PROPERTIES);
    vec![
        Group::new("How quick it is now", measured(probe::state())),
        Group::new("Wi-Fi", wireless(Reception::read(), cards.iter().any(is_wireless))),
        Group::new("The network card", cards.iter().flat_map(|adapter| card(adapter, &settings)).collect()),
        Group::new("Windows", windows(&find("SELECT * FROM MSFT_NetOffloadGlobalSetting"), &find("SELECT * FROM MSFT_NetTCPSetting"))),
        Group::new("More", vec![
            Row::lead("\u{E8F1}", "Name servers", Page::Network, "Name servers").note("How fast websites are found. Games do not get faster by it"),
            Row::lead("\u{E945}", "What slows down games", Page::Lean, "What slows down games"),
            Row::inside("\u{E962}", "Input delay", Page::Delay).note("Mouse, screen, timer and power"),
        ]),
    ]
}

fn is_wireless(adapter: &Thing) -> bool {
    [9, 71].contains(&adapter.number("InterfaceType"))
}

fn measured(state: State) -> Vec<Row> {
    let start = |label| Row::button("\u{E9D9}", "Measure the way to the internet", label, probe::start)
        .note("Takes 13 seconds and fills the line with data from Cloudflare. Best while nobody plays or calls");
    match state {
        State::Never => vec![start("Measure")],
        State::Busy(what) => vec![Row::value("\u{E9D9}", "Measuring", "").note(what)],
        State::Done(found) => {
            let mut rows = vec![start("Again")];
            rows.extend(found.router.map(|pings| Row::value("\u{E839}", "To the router", time(pings)).note(details(pings))));
            rows.push(match found.internet {
                Some(pings) => Row::value("\u{E774}", "To the internet", time(pings)).note(details(pings)),
                None => Row::value("\u{E774}", "To the internet", "No answer"),
            });
            for (glyph, name, load) in [("\u{E896}", "During a download", found.down), ("\u{E898}", "During an upload", found.up)] {
                if !load.is_full() {
                    rows.push(Row::value(glyph, name, "Not measured").note("Cloudflare did not answer"));
                    continue;
                }
                let speed = format!("{:.0} Mbit/s", load.speed / 1e6);
                rows.push(Row::value(glyph, name, load.pings.map_or("No answer".into(), time)).note(load.pings.map_or(speed.clone(), |pings| format!("{speed}  \u{B7}  {}", details(pings)))));
            }
            let (word, why) = verdict(&found, Reception::read().is_some());
            rows.push(Row::value("\u{E946}", word, "").note(why));
            rows
        }
    }
}

fn time(pings: Pings) -> String {
    if pings.middle < 10.0 { format!("{:.1} ms", pings.middle) } else { format!("{:.0} ms", pings.middle) }
}

fn details(pings: Pings) -> String {
    let lost = if pings.lost > 0.0 { format!("{:.1}% lost", pings.lost * 100.0) } else { "nothing lost".into() };
    format!("Wobbles by {:.1} ms  \u{B7}  {lost}", pings.wobble)
}

/// What stands in the way the most, and what can be done about it.
fn verdict(found: &Found, is_wireless: bool) -> (&'static str, String) {
    let Some(free) = found.internet else { return ("Not connected", "Nothing came back from the internet".into()) };
    let more = |load: probe::Load| load.pings.map_or(0.0, |pings| (pings.middle - free.middle).max(0.0));
    let (down, up) = (more(found.down), more(found.up));
    let limit = |speed: f64| (speed * 0.9 / 1e6).max(1.0);
    if found.router.is_some_and(|near| near.wobble > 3.0 || near.lost > 0.01 || near.middle > 10.0) {
        ("The way to the router is the weak spot", if is_wireless {
            "Use a cable if you can. Otherwise 5 or 6 GHz, closer to the router, and the settings for Wi-Fi below".into()
        } else {
            "Try another cable, or another socket of the router. A PC that was busy meanwhile looks the same, so measure again first".into()
        })
    } else if [found.down, found.up].iter().any(|load| load.is_full() && load.pings.is_none_or(|pings| pings.lost > 0.05)) {
        ("A full line stops everything else", format!("Packets of games get lost while somebody loads something. Turn on SQM or QoS in the router and limit it to {:.0} down and {:.0} up Mbit/s", limit(found.down.speed), limit(found.up.speed)))
    } else if down.max(up) >= 30.0 {
        ("A full line slows down everything else", format!("Games lag by {:.0} ms more while somebody loads something. Turn on SQM or QoS in the router and limit it to {:.0} down and {:.0} up Mbit/s", down.max(up), limit(found.down.speed), limit(found.up.speed)))
    } else if free.lost > 0.005 || free.wobble > 8.0 {
        ("The trouble starts behind your router", "Packets get lost or late at your internet provider. Nothing on this PC can change that".into())
    } else if !found.down.is_full() || !found.up.is_full() {
        ("Fine while the line is free", "What a full line does to it could not be measured. Try again later".into())
    } else {
        ("Nothing stands in the way", format!("A full line adds {:.0} ms. What is left is the distance to the server of the game", down.max(up)))
    }
}

fn wireless(link: Option<Reception>, has_card: bool) -> Vec<Row> {
    if !has_card {
        return Vec::new();
    }
    let mut rows = Vec::new();
    if let Some(link) = link {
        let note = match (link.band(), link.signal) {
            ("2.4 GHz", _) => "The slow and crowded band. Choose the 5 or 6 GHz network of your router, if it has one",
            (_, ..60) => "Weak. Closer to the router, or with a cable, it gets faster",
            _ => "Good",
        };
        rows.push(Row::value("\u{E701}", format!("{}, signal {}%", link.band(), link.signal), format!("{} Mbit/s", link.speed / 1000)).note(note));
    }
    let is_quiet = Settings::load().text("quiet wifi") == "yes";
    rows.push(Row::switch("\u{E701}", "Do not look for other networks during a game", is_quiet, |on| settings::change("quiet wifi", if on { "yes" } else { "no" }))
        .note("Windows otherwise does that again and again, and the game stutters each time. Some cards do it all the same"));
    if let Some(saving) = power::value(WIRELESS, WIRELESS_SAVING) {
        rows.push(Row::switch("\u{E945}", "Wi-Fi at full power", saving == 0, |on| {
            let value = if on { 0 } else { power::usual(WIRELESS, WIRELESS_SAVING).unwrap_or(2) };
            power::set_value(WIRELESS, WIRELESS_SAVING, value);
        }).note("The card does not doze between packets"));
    }
    rows
}

/// A card, and everything that its driver lets people choose.
fn card(adapter: &Thing, all: &[Thing]) -> Vec<Row> {
    let id = adapter.text("InterfaceGuid");
    let own: Vec<&Thing> = all.iter().filter(|setting| setting.text("InstanceID").starts_with(&id)).collect();
    if own.is_empty() {
        return Vec::new();
    }
    let costly: Vec<&&Thing> = own.iter().filter(|setting| best(setting).is_some_and(|(best, _)| now(setting) != best)).collect();
    let glyph = if is_wireless(adapter) { "\u{E701}" } else { "\u{E839}" };
    let state = match costly.len() {
        0 => "Set for the least delay".into(),
        1 => "One setting costs time".into(),
        many => format!("{many} settings cost time"),
    };
    LIST.entry(&id, glyph, adapter.text("InterfaceDescription"), state, || {
        let mut rows = Vec::new();
        let set = |how: &'static str| {
            let id = id.clone();
            move || ask(&["card", &id, how])
        };
        if !costly.is_empty() {
            rows.push(Row::button("", "The least delay", "Set all", set("quick")).note("The connection is gone for a few seconds"));
        }
        if own.iter().any(|setting| now(setting) != setting.text("DefaultRegistryValue")) {
            rows.push(Row::button("", "As its maker had it", "Set back", set("usual")).note("The connection is gone for a few seconds"));
        }
        let mut sorted = own.clone();
        sorted.sort_by_key(|setting| (BEST.iter().position(|(word, ..)| *word == setting.text("RegistryKeyword")).unwrap_or(BEST.len()), setting.text("DisplayName")));
        rows.extend(sorted.into_iter().filter_map(|setting| choice(&id, setting)));
        rows
    })
}

fn now(setting: &Thing) -> String {
    setting.texts("RegistryValue").into_iter().next().unwrap_or_default()
}

/// The best value for one that costs time, if the card offers it.
fn best(setting: &Thing) -> Option<(&'static str, &'static str)> {
    let word = setting.text("RegistryKeyword");
    let (_, value, why) = BEST.iter().find(|(known, ..)| *known == word)?;
    setting.texts("ValidRegistryValues").iter().any(|offered| offered == value).then_some((value, why))
}

fn choice(id: &str, setting: &Thing) -> Option<Row> {
    let (name, word, now) = (setting.text("DisplayName"), setting.text("RegistryKeyword"), now(setting));
    let (values, names) = (setting.texts("ValidRegistryValues"), setting.texts("ValidDisplayValues"));
    let id = id.to_string();
    let row = if values.is_empty() {
        Row::field("", name, now, "The driver's own", move |new| ask(&["card", &id, &word, new.trim()]))
    } else {
        let chosen = values.iter().position(|value| *value == now)?;
        (names.len() == values.len()).then(|| Row::pick("", name, names, chosen, move |i| ask(&["card", &id, &word, &values[i]])))?
    };
    Some(match best(setting) {
        Some((_, why)) => row.note(why),
        None => row,
    })
}

fn windows(offload: &[Thing], tcp: &[Thing]) -> Vec<Row> {
    let mut rows = Vec::new();
    let known = subkeys(MACHINE, INTERFACES);
    let is_set = |interface: &String| AT_ONCE.iter().all(|name| number(MACHINE, &format!(r"{INTERFACES}\{interface}"), name) == Some(1));
    // Adapters that are long gone keep their keys, so one with an address decides.
    let used: Vec<&String> = known.iter().filter(|interface| is_used(interface)).collect();
    rows.push(Row::switch("\u{E724}", "Send small packets at once", !used.is_empty() && used.into_iter().all(is_set), |on| ask(&["packets at once", if on { "on" } else { "off" }]))
        .note("Only helps games that use TCP, such as many older online worlds. Shooters and Roblox use UDP, which never waits. Counts after a restart"));
    if let Some(offload) = offload.first() {
        rows.push(Row::switch("\u{E8C8}", "Hand on packets one by one", offload.number("ReceiveSegmentCoalescing") == 0, |on| ask(&["packets one by one", if on { "on" } else { "off" }]))
            .note("Windows otherwise collects several first, also those of games (RSC and URO). Costs a little work on very fast lines"));
    }
    rows.push(Row::switch("\u{E767}", "No brake while sound plays", number(MACHINE, MEDIA, BRAKE) == Some(u32::MAX), |on| ask(&["network brake", if on { "off" } else { "on" }]))
        .note("Windows otherwise takes only 10 packets in a thousandth of a second then, which fast downloads feel. Counts after a restart"));
    if let Some(internet) = tcp.iter().find(|setting| setting.text("SettingName") == "Internet") {
        let growth = (internet.number("AutoTuningLevelLocal") as usize).min(GROWTH.len() - 1);
        rows.push(Row::pick("\u{E896}", "Downloads speed up", GROWTH.map(|(name, _)| name.to_string()).to_vec(), growth, |i| ask(&["download growth", GROWTH[i].1]))
            .note(if growth == AS_NEEDED { "The right one for every line" } else { "This holds fast lines back. \"As needed\" is the right one" }));
        let sharing = (internet.number("CongestionProvider") as usize).min(SHARING.len() - 1);
        if sharing != CUBIC {
            rows.push(Row::button("\u{E7BA}", format!("The line is shared by {}", SHARING[sharing]), "Set back", || ask(&["line sharing"]))
                .note("Windows comes with CUBIC. BBR2 has kept Steam and other programs from starting"));
        }
    }
    rows
}

fn is_used(interface: &str) -> bool {
    let key = format!(r"{INTERFACES}\{interface}");
    let has = |name: &str| kit::registry::string(MACHINE, &key, name).is_some_and(|address| !address.is_empty() && address != "0.0.0.0");
    has("DhcpIPAddress") || kit::registry::lines(MACHINE, &key, "IPAddress").iter().any(|address| !address.is_empty() && address != "0.0.0.0")
}

/// These run with administrator rights.
pub fn set_packets_at_once(on: bool) -> bool {
    subkeys(MACHINE, INTERFACES).iter().map(|interface| format!(r"{INTERFACES}\{interface}")).all(|key| AT_ONCE.iter().all(|name| {
        if !on {
            remove(&key, name);
        }
        !on || write_number(&key, name, 1)
    }))
}

pub fn set_brake(on: bool) -> bool {
    write_number(MEDIA, BRAKE, if on { BRAKED } else { u32::MAX })
}

fn set_tcp(what: &str, to: &str) -> bool {
    quietly("netsh.exe", &["int", "tcp", "set", "global", &format!("{what}={to}")])
}

pub fn set_one_by_one(on: bool) -> bool {
    let to = if on { "disabled" } else { "enabled" };
    // Older versions only collect packets of TCP and do not know this.
    quietly("netsh.exe", &["int", "udp", "set", "global", &format!("uro={to}")]);
    set_tcp("rsc", to)
}

pub fn set_growth(level: &str) -> bool {
    GROWTH.iter().any(|(_, known)| *known == level) && set_tcp("autotuninglevel", level)
}

pub fn share_as_windows_does() -> bool {
    ["internet", "internetcustom"].iter().all(|template| quietly("netsh.exe", &["int", "tcp", "set", "supplemental", &format!("template={template}"), "congestionprovider=cubic"]))
}

/// Where the driver of the card `id` finds its settings.
fn driver_of(id: &str) -> Option<String> {
    let keys = subkeys(MACHINE, DRIVERS).into_iter().map(|key| format!(r"{DRIVERS}\{key}"));
    keys.into_iter().find(|key| text(MACHINE, key, "NetCfgInstanceId").is_some_and(|own| own.eq_ignore_ascii_case(id)))
}

/// Whether the driver knows what to do with `value`: one of those it offers, or a number within its limits.
fn is_allowed(value: &str, offered: &[String], [least, most]: [u64; 2]) -> bool {
    if !offered.is_empty() {
        offered.iter().any(|one| one == value)
    } else if most > 0 {
        value.parse().is_ok_and(|number: u64| (least..=most).contains(&number))
    } else {
        value.len() <= 64 && value.chars().all(|letter| letter.is_ascii_alphanumeric())
    }
}

/// Sets one setting of a card, or all of them for the least delay or as its maker had them.
pub fn set_card(id: &str, which: &str, to: &str) -> windows::core::Result<()> {
    let network = Directory::open(NETWORK)?;
    let own: Vec<Thing> = network.find(PROPERTIES)?.into_iter().filter(|setting| setting.text("InstanceID").starts_with(id)).collect();
    let mut changes: Vec<(&Thing, String)> = Vec::new();
    for setting in &own {
        let new = match which {
            "quick" => best(setting).map(|(best, _)| best.to_string()),
            "usual" => Some(setting.text("DefaultRegistryValue")).filter(|value| !value.is_empty()),
            word => (setting.text("RegistryKeyword") == word).then(|| to.to_string()),
        };
        changes.extend(new.filter(|new| *new != now(setting)).map(|new| (setting, new)));
    }
    if changes.is_empty() {
        return Ok(());
    }
    let driver = driver_of(id).ok_or_else(windows::core::Error::empty)?;
    // Windows' own way starts the card again after each of them, and refuses programs that ask it like this one.
    let is_done = changes.iter().all(|(setting, new)| {
        let (offered, limits) = (setting.texts("ValidRegistryValues"), ["NumericParameterMinValue", "NumericParameterMaxValue"].map(|name| setting.number(name)));
        is_allowed(new, &offered, limits) && write_text(&driver, &setting.text("RegistryKeyword"), new)
    });
    if !is_done {
        return Err(windows::core::Error::empty());
    }
    // Once for all of them, because the connection is gone meanwhile.
    let cards = network.find("SELECT * FROM MSFT_NetAdapter")?;
    let card = cards.iter().find(|card| card.text("InterfaceGuid") == id).ok_or_else(windows::core::Error::empty)?;
    network.have(card, "Restart", &[]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use probe::Load;

    fn pings(middle: f32) -> Pings {
        Pings { middle, wobble: 0.5, lost: 0.0 }
    }

    fn found(router: Pings, internet: Pings, full: f32) -> Found {
        let load = Load { pings: Some(pings(full)), speed: 100e6 };
        Found { router: Some(router), internet: Some(internet), down: load, up: load }
    }

    #[test]
    fn the_weakest_spot_is_named_first() {
        let word = |found: Found| verdict(&found, false).0;
        assert_eq!(word(found(pings(0.5), pings(15.0), 18.0)), "Nothing stands in the way");
        assert_eq!(word(found(pings(0.5), pings(15.0), 90.0)), "A full line slows down everything else");
        assert_eq!(word(found(Pings { wobble: 12.0, ..pings(4.0) }, pings(20.0), 90.0)), "The way to the router is the weak spot");
        let far = found(Pings { wobble: 12.0, ..pings(4.0) }, pings(20.0), 21.0);
        assert!(verdict(&far, true).1.starts_with("Use a cable") && verdict(&far, false).1.starts_with("Try another cable"));
        assert_eq!(word(found(pings(0.5), Pings { lost: 0.02, ..pings(20.0) }, 21.0)), "The trouble starts behind your router");
        assert!(verdict(&found(pings(0.5), pings(15.0), 90.0), true).1.contains("75 ms more") && verdict(&found(pings(0.5), pings(15.0), 90.0), true).1.contains("90 down"));
        let choked = Load { pings: None, speed: 100e6 };
        assert_eq!(word(Found { down: choked, ..found(pings(0.5), pings(15.0), 15.0) }), "A full line stops everything else");
        let empty = Load { pings: Some(pings(15.0)), speed: 0.0 };
        assert_eq!(word(Found { down: empty, ..found(pings(0.5), pings(15.0), 15.0) }), "Fine while the line is free");
        assert_eq!(word(Found { internet: None, ..found(pings(1.0), pings(1.0), 1.0) }), "Not connected");
    }

    #[test]
    fn a_driver_only_gets_what_it_offers() {
        let offered = ["0", "1", "3"].map(String::from);
        assert!(is_allowed("3", &offered, [0, 0]) && !is_allowed("2", &offered, [0, 0]) && !is_allowed("", &offered, [0, 0]));
        assert!(is_allowed("80", &[], [80, 2048]) && !is_allowed("79", &[], [80, 2048]) && !is_allowed("4096", &[], [80, 2048]) && !is_allowed("fast", &[], [80, 2048]));
        assert!(is_allowed("02AB34CD56EF", &[], [0, 0]) && !is_allowed(r"..\other", &[], [0, 0]));
    }

    #[test]
    fn only_known_levels_are_set() {
        assert!(!set_growth("fast") && !set_growth("normal rsc=enabled"));
        assert!(set_card("{no such card}", "quick", "").is_ok_and(|()| true) || Directory::open(NETWORK).is_err());
    }
}
