//! Cables, Wi-Fi and tunnels, as NetworkManager has them.

use super::{beyond, heed};
use crate::rows::{percent, Group, Row};
use crate::worker;
use kit::bus::{Bus, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::Result;

const KEEPER: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop/NetworkManager";
/// Instead of the path of something that is not there.
const NONE: &str = "/";

const CABLE: i64 = 1;
const WIFI: i64 = 2;
const CONNECTED: i64 = 100;
const TUNNELS: [&str; 2] = ["vpn", "wireguard"];

/// What the keeper knows about one of its things.
fn about(bus: &mut Bus, path: &str, part: &str) -> Value {
    let interface = if part.is_empty() { KEEPER.to_string() } else { format!("{KEEPER}.{part}") };
    bus.get_all(KEEPER, path, &interface).unwrap_or(Value::Group(Vec::new()))
}

fn text(about: &Value, name: &str) -> String {
    about.get(name).map(Value::text).unwrap_or_default()
}

fn number(about: &Value, name: &str) -> i64 {
    about.get(name).and_then(Value::as_int).unwrap_or(0)
}

fn paths(about: &Value, name: &str) -> Vec<String> {
    about.get(name).map(Value::items).unwrap_or_default().iter().map(Value::text).collect()
}

/// A network in the air.
#[derive(Clone, Debug, PartialEq)]
struct Air {
    name: String,
    strength: f32,
    lock: Lock,
    point: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lock {
    Open,
    Password,
    /// Names and passwords for each person, as in companies and schools.
    Person,
}

/// A connection that was made before.
struct Known {
    path: String,
    name: String,
    kind: String,
    air: Option<String>,
}

pub fn read() -> Vec<Group> {
    let more = ["systemsettings kcm_networkmanagement", "nm-connection-editor", "cinnamon-settings network", "gnome-control-center network", "iwgtk"];
    let more = Group::new("More", beyond("\u{E839}", "Everything about each connection", &more).into_iter().collect());
    let Some(mut bus) = Bus::system().ok().and_then(|mut bus| bus.has(KEEPER).then_some(bus)) else {
        return vec![Group::new("", vec![Row::value("\u{E774}", "NetworkManager does not run here", "").note("This page shows what it knows. Whatever connects this PC instead has its own settings")]), more];
    };
    let whole = about(&mut bus, ROOT, "");
    let devices: Vec<(String, Value)> = paths(&whole, "AllDevices").into_iter().map(|path| { let about = about(&mut bus, &path, "Device"); (path, about) }).collect();
    let known = known(&mut bus);
    let active: Vec<(String, Value)> = paths(&whole, "ActiveConnections").into_iter().map(|path| { let about = about(&mut bus, &path, "Connection.Active"); (path, about) }).collect();
    let mut groups = vec![Group::new("", vec![now(&mut bus, &whole)])];
    let of = |kind: i64| devices.iter().filter(move |(_, about)| number(about, "DeviceType") == kind).collect::<Vec<_>>();
    groups.push(Group::new("Cable", of(CABLE).into_iter().map(|(path, about)| cable(&mut bus, path, about)).collect()));
    if let Some((path, device)) = of(WIFI).first() {
        groups.push(wifi(&mut bus, &whole, path, device, &known));
    }
    groups.push(Group::new("Tunnels", tunnels(&known, &active)));
    groups.push(Group::new("Networks that this PC remembers", known.iter().filter(|one| one.air.is_some()).map(forget).collect()));
    groups.extend(phone());
    groups.push(more);
    groups
}

fn phone() -> Option<Group> {
    let send = Row::program("\u{E8EA}", "Send files to a phone", kit::sibling("ksend")?, "");
    Some(Group::new("A phone nearby", vec![send.note("With a code to scan, straight through your own network. The phone can send some back")]))
}

fn now(bus: &mut Bus, whole: &Value) -> Row {
    const ONLINE: i64 = 4;
    const NO_WAY_OUT: i64 = 3;
    const SIGN_IN: i64 = 2;
    let main = text(whole, "PrimaryConnection");
    if main.len() <= NONE.len() {
        return Row::value("\u{E774}", "Not connected", "");
    }
    let about = about(bus, &main, "Connection.Active");
    let words = match number(whole, "Connectivity") {
        NO_WAY_OUT => "Connected, but not to the internet",
        SIGN_IN => "This network wants a sign-in first. Open any page in the browser",
        ONLINE => "Connected to the internet",
        _ => "Connected",
    };
    Row::value("\u{E774}", text(&about, "Id"), address(bus, &text(&about, "Ip4Config"))).note(words)
}

/// The address of this PC on a connection.
fn address(bus: &mut Bus, config: &str) -> String {
    if config.len() <= NONE.len() {
        return String::new();
    }
    let about = about(bus, config, "IP4Config");
    about.get("AddressData").and_then(|all| all.items().first()).map(|first| text(first, "address")).unwrap_or_default()
}

fn cable(bus: &mut Bus, path: &str, device: &Value) -> Row {
    let wired = about(bus, path, "Device.Wired");
    let (is_in, is_on) = (wired.get("Carrier").is_some_and(Value::is_on), number(device, "State") == CONNECTED);
    let name = text(device, "Interface");
    let speed = match number(&wired, "Speed") {
        0 => String::new(),
        speed if speed >= 1000 => format!("{} Gbit/s", speed as f32 / 1000.0),
        speed => format!("{speed} Mbit/s"),
    };
    let note = if !is_in { "No cable is plugged in".into() } else { [String::from(if is_on { "Connected" } else { "Not connected" }), speed].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ") };
    let (device, connection) = (path.to_string(), text(device, "ActiveConnection"));
    Row::switch("\u{E839}", if name.is_empty() { "Cable".into() } else { format!("Cable {name}") }, is_on, move |on| {
        if on { ask("ActivateConnection", &[Value::Path(NONE.into()), Value::Path(device.clone()), Value::Path(NONE.into())]) } else { ask("DeactivateConnection", &[Value::Path(connection.clone())]) }
    }).note(note)
}

/// Has the keeper do something, which takes a password where the user may not do it alone.
fn ask(what: &'static str, with: &[Value]) {
    heed(change(what, with));
}

fn change(what: &str, with: &[Value]) -> Result<Vec<Value>> {
    const PATIENCE: Duration = Duration::from_secs(120);
    let mut bus = Bus::system()?;
    bus.may_ask = true;
    bus.ask_for(PATIENCE, KEEPER, ROOT, KEEPER, what, with)
}

fn wifi(bus: &mut Bus, whole: &Value, path: &str, device: &Value, known: &[Known]) -> Group {
    let is_on = whole.get("WirelessEnabled").is_some_and(Value::is_on);
    let mut rows = vec![Row::switch("\u{E701}", "Wi-Fi", is_on, |on| {
        heed(Bus::system().and_then(|mut bus| {
            bus.may_ask = true;
            bus.set(KEEPER, ROOT, KEEPER, "WirelessEnabled", on.into())
        }));
    })];
    if !whole.get("WirelessHardwareEnabled").is_none_or(Value::is_on) {
        rows[0].note = "A switch or key on the PC itself has it off".into();
    }
    if is_on {
        look_around(bus, path);
        let air = about(bus, path, "Device.Wireless");
        let used = text(&air, "ActiveAccessPoint");
        let points = paths(&air, "AccessPoints").into_iter().filter_map(|point| {
            let about = about(bus, &point, "AccessPoint");
            read_point(point, &about)
        });
        let all = strongest(points.collect(), &used);
        let is_connected = number(device, "State") == CONNECTED;
        rows.extend(all.iter().map(|one| network(one, path, one.point == used, is_connected, known, &text(device, "ActiveConnection"))));
    }
    Group::new("Wi-Fi", rows)
}

/// The list of networks gets old if nobody looks, and nobody has to look all the time.
fn look_around(bus: &mut Bus, device: &str) {
    const PAUSE: Duration = Duration::from_secs(15);
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if last.is_none_or(|last| last.elapsed() > PAUSE) {
        *last = Some(Instant::now());
        let _ = bus.tell(KEEPER, device, &format!("{KEEPER}.Device.Wireless"), "RequestScan", &[Value::options([])]);
    }
}

fn read_point(point: String, about: &Value) -> Option<Air> {
    const PRIVACY: i64 = 1;
    const BY_PERSON: i64 = 0x200;
    let name = String::from_utf8_lossy(&about.get("Ssid")?.as_bytes()?).into_owned();
    let (old, new) = (number(about, "WpaFlags"), number(about, "RsnFlags"));
    let lock = match old | new {
        flags if flags & BY_PERSON != 0 => Lock::Person,
        0 if number(about, "Flags") & PRIVACY == 0 => Lock::Open,
        _ => Lock::Password,
    };
    (!name.is_empty()).then(|| Air { name, strength: number(about, "Strength") as f32 / 100.0, lock, point })
}

/// Each network once, with the point that is nearest or in use, and the one in use before all others.
fn strongest(all: Vec<Air>, used: &str) -> Vec<Air> {
    let mut best = BTreeMap::<String, Air>::new();
    for one in all {
        match best.get(&one.name) {
            Some(known) if known.point == used || known.strength >= one.strength && one.point != used => {}
            _ => _ = best.insert(one.name.clone(), one),
        }
    }
    let mut all: Vec<Air> = best.into_values().collect();
    all.sort_by(|a, b| (b.point == used).cmp(&(a.point == used)).then(b.strength.total_cmp(&a.strength)));
    all
}

fn network(one: &Air, device: &str, is_used: bool, is_connected: bool, known: &[Known], connection: &str) -> Row {
    const GLYPH: &str = "\u{E701}";
    let way = [Value::Path(device.into()), Value::Path(one.point.clone())];
    let lock = if one.lock == Lock::Open { "open" } else { "with a password" };
    let note = format!("{}, {lock}", percent(one.strength));
    if is_used {
        let connection = connection.to_string();
        return Row::button(GLYPH, one.name.as_str(), "Disconnect", move || ask("DeactivateConnection", &[Value::Path(connection.clone())])).note(format!("{}, {note}", if is_connected { "Connected" } else { "Connecting" }));
    }
    if let Some(before) = known.iter().find(|known| known.air.as_deref() == Some(&one.name)) {
        let with = [[Value::Path(before.path.clone())].as_slice(), &way].concat();
        return Row::button(GLYPH, one.name.as_str(), "Connect", move || ask("ActivateConnection", &with)).note(note);
    }
    match one.lock {
        Lock::Open => Row::button(GLYPH, one.name.as_str(), "Connect", move || join(None, &way)).note(note),
        Lock::Password => Row::secret(GLYPH, one.name.as_str(), "Password", move |password| join(Some(password), &way)).note(note),
        Lock::Person => Row::value(GLYPH, one.name.as_str(), "").note(format!("{}, for people with a name and a password of their own. \"Everything about each connection\" can set that up", percent(one.strength))),
    }
}

/// Connects to a network for the first time, while the page goes on.
fn join(password: Option<&str>, way: &[Value]) {
    let (password, way) = (password.map(String::from), way.to_vec());
    std::thread::spawn(move || {
        begin(password.as_deref(), &way);
        worker::load(super::Page::Network);
    });
}

/// The keeper finds out everything that is not said here.
fn begin(password: Option<&str>, way: &[Value]) {
    let lock = password.map(|password| ("802-11-wireless-security", Value::options([("psk", password.into())])));
    let parts = lock.into_iter().map(|(name, about)| Value::Pair(Box::new((name.into(), about)))).collect();
    let with = [[Value::List("{sa{sv}}".into(), parts)].as_slice(), way].concat();
    let Some(answer) = heed(change("AddAndActivateConnection", &with)) else { return };
    let (Some(made), Some(active)) = (answer.first().map(Value::text), answer.get(1).map(Value::text)) else { return };
    if !comes_up(&active) {
        // A wrong password would be tried again and again.
        let _ = Bus::system().and_then(|mut bus| bus.ask(KEEPER, &made, &format!("{KEEPER}.Settings.Connection"), "Delete", &[]));
        super::complain(if password.is_some() { "That did not work. Is the password right?" } else { "That network does not let this PC in" });
    }
}

fn comes_up(active: &str) -> bool {
    const UP: i64 = 2;
    let end = Instant::now() + Duration::from_secs(40);
    let Ok(mut bus) = Bus::system() else { return false };
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(300));
        match bus.get(KEEPER, active, &format!("{KEEPER}.Connection.Active"), "State").ok().and_then(|state| state.as_int()) {
            Some(UP) => return true,
            Some(state) if state < UP => {}
            _ => return false,
        }
    }
    false
}

fn known(bus: &mut Bus) -> Vec<Known> {
    let listed = bus.ask(KEEPER, &format!("{ROOT}/Settings"), &format!("{KEEPER}.Settings"), "ListConnections", &[]).unwrap_or_default();
    let paths: Vec<String> = listed.first().map(Value::items).unwrap_or_default().iter().map(Value::text).collect();
    let mut all: Vec<Known> = paths.into_iter().filter_map(|path| {
        let about = bus.ask(KEEPER, &path, &format!("{KEEPER}.Settings.Connection"), "GetSettings", &[]).ok()?.into_iter().next()?;
        let own = about.get("connection")?;
        let air = about.get("802-11-wireless").and_then(|air| air.get("ssid")).and_then(Value::as_bytes).map(|name| String::from_utf8_lossy(&name).into_owned());
        Some(Known { name: text(own, "id"), kind: text(own, "type"), air, path })
    }).collect();
    all.sort_by_key(|one| one.name.to_lowercase());
    all
}

fn tunnels(known: &[Known], active: &[(String, Value)]) -> Vec<Row> {
    known.iter().filter(|one| TUNNELS.contains(&&*one.kind)).map(|one| {
        let (path, runs) = (one.path.clone(), active.iter().find(|(_, about)| text(about, "Connection") == one.path).map(|(path, _)| path.clone()));
        Row::switch("\u{E72E}", one.name.as_str(), runs.is_some(), move |on| match &runs {
            Some(runs) if !on => ask("DeactivateConnection", &[Value::Path(runs.clone())]),
            _ => ask("ActivateConnection", &[Value::Path(path.clone()), Value::Path(NONE.into()), Value::Path(NONE.into())]),
        })
    }).collect()
}

fn forget(one: &Known) -> Row {
    let path = one.path.clone();
    Row::careful("\u{E701}", one.name.as_str(), "Forget", move || {
        heed(Bus::system().and_then(|mut bus| {
            bus.may_ask = true;
            bus.ask(KEEPER, &path, &format!("{KEEPER}.Settings.Connection"), "Delete", &[])
        }));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_network_is_there_once() {
        let air = |name: &str, strength: f32, point: &str| Air { name: name.into(), strength, lock: Lock::Open, point: point.into() };
        let all = strongest(vec![air("home", 0.9, "/1"), air("home", 0.4, "/2"), air("cafe", 0.95, "/3"), air("cafe", 0.2, "/4")], "/2");
        assert_eq!(all.iter().map(|one| &*one.point).collect::<Vec<_>>(), ["/2", "/3"]);
    }

    #[test]
    fn locks_are_told_by_their_flags() {
        let point = |flags: u32, old: u32, new: u32| Value::options([("Ssid", Value::bytes(b"net")), ("Strength", Value::Byte(55)), ("Flags", flags.into()), ("WpaFlags", old.into()), ("RsnFlags", new.into())]);
        let lock = |about: Value| read_point("/1".into(), &about).unwrap().lock;
        assert_eq!([lock(point(0, 0, 0)), lock(point(1, 0, 0x188)), lock(point(1, 0, 0x400)), lock(point(1, 0, 0x288)), lock(point(1, 0, 0))], [Lock::Open, Lock::Password, Lock::Password, Lock::Person, Lock::Password]);
    }
}
