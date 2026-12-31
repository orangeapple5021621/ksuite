//! What may come in from the network and what may go out, instead of "Windows Defender Firewall with Advanced Security".

use super::{ask, services, List};
use crate::pages::Page;
use crate::picker;
use crate::rows::{Group, Row};
use std::path::Path;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::{VARIANT_BOOL, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::System::Com::{CoCreateInstance, IDispatch, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::SHLoadIndirectString;

const SERVICE: &str = "mpssvc";
const WALL: &str = "\u{EA18}";
const OURS: &str = "Made in the settings of K Suite";
/// How many entries are listed at once.
const LISTED: usize = 150;
/// A name that no rule has, for the moment between finding one and removing it.
const LEAVING: &str = "K Suite removes this rule";

/// The kinds of networks: their name for the copy with administrator rights, for people, and Windows' number.
const NETWORKS: [(&str, &str, NET_FW_PROFILE_TYPE2); 3] = [
    ("home", "At home and in networks you trust", NET_FW_PROFILE2_PRIVATE),
    ("strange", "In strange networks", NET_FW_PROFILE2_PUBLIC),
    ("company", "In the network of a company", NET_FW_PROFILE2_DOMAIN),
];
const WHERE: [(&str, i32); 3] = [("Everywhere", NET_FW_PROFILE2_ALL.0), ("Where you trust", 3), ("Strange networks", 4)];
const KINDS: [&str; 4] = ["Made by you and by programs", "Made by Windows", "Everything that is blocked", "All"];

static LIST: List = List::new();
static KIND: Mutex<usize> = Mutex::new(0);
static OPENED: Mutex<Opening> = Mutex::new(Opening::Both);

/// How a port is spoken to.
#[derive(Clone, Copy, PartialEq)]
enum Opening {
    Both,
    Tcp,
    Udp,
}

#[derive(Clone, Debug, PartialEq)]
struct Rule {
    name: String,
    program: String,
    /// Rules that Windows or an app switches together have the same word here.
    group: String,
    about: String,
    is_on: bool,
    lets_through: bool,
    comes_in: bool,
    protocol: i32,
    ports: String,
    far_ports: String,
    far: String,
    networks: i32,
}

/// Rules that people see as one.
struct Entry {
    key: String,
    name: String,
    rules: Vec<Rule>,
}

pub fn read() -> Vec<Group> {
    if services::is_off(SERVICE) {
        return vec![Group::new("", vec![
            Row::value(WALL, "The firewall of Windows is switched off", "").note("Its service does not run, so other PCs can reach every program that listens"),
            Row::inside("\u{E912}", "See the services", Page::Services),
        ])];
    }
    let Ok(wall) = Wall::open() else { return vec![Group::new("", vec![Row::value(WALL, "The firewall of Windows does not answer", "")])] };
    let mut groups = vec![Group::new("Watches", wall.networks())];
    groups.push(Group::new("Something new", vec![
        Row::button("\u{E711}", "Keep a program away from the network", "Choose\u{2026}", || choose("block")).note("It can neither reach the internet nor be reached"),
        Row::button("\u{E8FB}", "Let others reach a program", "Choose\u{2026}", || choose("let in")).note("For servers and games that you host, in networks you trust"),
        Row::pick("\u{E839}", "A port is spoken to with", vec!["Both".into(), "TCP".into(), "UDP".into()], *OPENED.lock().unwrap() as usize, |i| {
            *OPENED.lock().unwrap() = [Opening::Both, Opening::Tcp, Opening::Udp][i];
        }),
        Row::field("\u{E839}", "Open a port", "", "25565 or 27015-27030", |port| {
            let how = match *OPENED.lock().unwrap() {
                Opening::Both => "both",
                Opening::Tcp => "tcp",
                Opening::Udp => "udp",
            };
            if !port.trim().is_empty() {
                ask(&["firewall", "port", port.trim(), how]);
            }
        }).note("In networks you trust. The router has to let it through as well"),
    ]));
    groups.push(Group::new("Rules", wall.listed()));
    groups.push(Group::new("Everything again", vec![
        Row::careful("\u{E777}", "Rules as Windows comes with them", "Bring back", || ask(&["firewall", "as new"])).note("Removes all rules of yours and of programs. They ask again when they need one"),
    ]));
    groups
}

fn choose(what: &str) {
    if let Some(program) = picker::ask(picker::PROGRAMS) {
        ask(&["firewall", what, &program]);
    }
}

struct Wall(INetFwPolicy2);

impl Wall {
    fn open() -> Result<Self> {
        unsafe { CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER) }.map(Self)
    }

    fn networks(&self) -> Vec<Row> {
        let now = unsafe { self.0.CurrentProfileTypes() }.unwrap_or(0);
        NETWORKS.iter().filter(|(name, _, kind)| *name != "company" || now & kind.0 != 0).flat_map(|(name, title, kind)| {
            let is_on = unsafe { self.0.get_FirewallEnabled(*kind) }.is_ok_and(|on| on.as_bool());
            let is_shut = unsafe { self.0.get_BlockAllInboundTraffic(*kind) }.is_ok_and(|on| on.as_bool());
            let note = match (is_on, now & kind.0 != 0) {
                (false, _) => "Every other PC there can reach this one",
                (_, true) => "You are in one now",
                _ => "",
            };
            let watch = if is_on {
                Row::careful(WALL, *title, "Switch off", || ask(&["firewall", "watch", name, "off"]))
            } else {
                Row::button("\u{E7BA}", *title, "Switch on", || ask(&["firewall", "watch", name, "on"]))
            };
            let shut = is_on.then(|| Row::switch("\u{E72E}", "Let nobody in there, whatever the rules say", is_shut, |on| ask(&["firewall", "shut", name, if on { "on" } else { "off" }])));
            [Some(watch.note(note)), shut].into_iter().flatten()
        }).collect()
    }

    fn each(&self, mut with: impl FnMut(&INetFwRule)) -> Result<()> {
        unsafe {
            let all: IEnumVARIANT = self.0.Rules()?._NewEnum()?.cast()?;
            loop {
                let (mut next, mut count) = ([VARIANT::default()], 0);
                if all.Next(&mut next, &mut count).is_err() || count == 0 {
                    return Ok(());
                }
                if let Ok(rule) = IDispatch::try_from(&next[0]).and_then(|rule| rule.cast::<INetFwRule>()) {
                    with(&rule);
                }
            }
        }
    }

    fn rules(&self) -> Vec<Rule> {
        let mut rules = Vec::new();
        let _ = self.each(|rule| rules.extend(unsafe { Rule::read(rule) }));
        rules
    }

    fn listed(&self) -> Vec<Row> {
        let kind = *KIND.lock().unwrap();
        let mut rows = vec![
            LIST.search("A program, a port or a name"),
            Row::pick("\u{E71C}", "Shown are those", KINDS.map(String::from).to_vec(), kind, |i| *KIND.lock().unwrap() = i),
        ];
        let entries: Vec<Entry> = entries(self.rules()).into_iter().filter(|entry| entry.is_of(kind) && LIST.fits(&entry.words())).collect();
        if entries.is_empty() {
            rows.push(Row::value(WALL, "There is none", ""));
        }
        let more = entries.len().saturating_sub(LISTED);
        rows.extend(entries.into_iter().take(LISTED).flat_map(Entry::rows));
        if more > 0 {
            rows.push(Row::value("\u{E712}", format!("And {more} more"), "").note("Look for one by its name"));
        }
        rows
    }
}

impl Rule {
    unsafe fn read(rule: &INetFwRule) -> Result<Self> {
        let text = |text: Result<BSTR>| text.map(|text| text.to_string()).unwrap_or_default();
        Ok(Self {
            name: plain(&rule.Name()?.to_string()),
            program: text(rule.ApplicationName()),
            group: text(rule.Grouping()),
            about: plain(&text(rule.Description())),
            is_on: rule.Enabled()?.as_bool(),
            lets_through: rule.Action()? == NET_FW_ACTION_ALLOW,
            comes_in: rule.Direction()? == NET_FW_RULE_DIR_IN,
            protocol: rule.Protocol()?,
            ports: text(rule.LocalPorts()),
            far_ports: text(rule.RemotePorts()),
            far: text(rule.RemoteAddresses()),
            networks: rule.Profiles()?,
        })
    }

    /// What is the same for all rules that people see as one.
    fn key(&self) -> String {
        if self.group.is_empty() { format!("{}|{}", self.name, self.program.to_lowercase()) } else { self.group.clone() }
    }

    fn is_from_windows(&self) -> bool {
        self.group.starts_with('@') && !self.group.starts_with("@{") || self.program.eq_ignore_ascii_case("system")
    }

    fn protocol(&self) -> &'static str {
        match self.protocol {
            1 | 58 => "ping",
            2 => "IGMP",
            6 => "TCP",
            17 => "UDP",
            41 => "IPv6",
            47 => "GRE",
            _ => "",
        }
    }

    /// Such as "TCP 80, 443".
    fn way(&self) -> String {
        let is_told = |ports: &str| !ports.is_empty() && ports != "*";
        let mut way = self.protocol().to_string();
        if is_told(&self.ports) {
            way = format!("{way} {}", self.ports.replace(',', ", "));
        }
        if is_told(&self.far_ports) {
            way = format!("{way} to {}", self.far_ports.replace(',', ", "));
        }
        if way.is_empty() { "Everything".into() } else { way.trim().into() }
    }
}

/// Windows and apps write some names as the address of a text.
fn plain(name: &str) -> String {
    if !name.starts_with('@') {
        return name.into();
    }
    let mut words = [0u16; 512];
    match unsafe { SHLoadIndirectString(&HSTRING::from(name), &mut words, None) } {
        Ok(()) => String::from_utf16_lossy(&words).trim_end_matches('\0').into(),
        Err(_) => name.trim_start_matches(['@', '{']).split(['_', '?']).next().unwrap_or(name).into(),
    }
}

/// Those made here stand before all others, and those that are off behind them.
fn entries(rules: Vec<Rule>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut places = std::collections::HashMap::new();
    for rule in rules {
        let key = rule.key();
        let at = *places.entry(key.clone()).or_insert_with(|| {
            let name = if rule.group.is_empty() { rule.name.clone() } else { plain(&rule.group) };
            entries.push(Entry { key, name, rules: Vec::new() });
            entries.len() - 1
        });
        entries[at].rules.push(rule);
    }
    entries.sort_by_key(|entry| (entry.rules[0].about != OURS, !entry.is_on(), entry.name.to_lowercase()));
    entries
}

impl Entry {
    fn is_on(&self) -> bool {
        self.rules.iter().any(|rule| rule.is_on)
    }

    fn is_of(&self, kind: usize) -> bool {
        match kind {
            0 => !self.rules.iter().all(Rule::is_from_windows),
            1 => self.rules.iter().any(Rule::is_from_windows),
            2 => self.rules.iter().any(|rule| rule.is_on && !rule.lets_through),
            _ => true,
        }
    }

    fn words(&self) -> String {
        let more: Vec<String> = self.rules.iter().map(|rule| format!("{} {} {} {}", rule.name, rule.program, rule.ports, rule.protocol())).collect();
        format!("{} {}", self.name, more.join(" "))
    }

    fn program(&self) -> Option<&str> {
        let first = self.rules.first()?.program.as_str();
        (first.contains('\\') && self.rules.iter().all(|rule| rule.program.eq_ignore_ascii_case(first))).then_some(first)
    }

    fn note(&self) -> String {
        let of = |with: fn(&Rule) -> bool| self.rules.iter().any(with);
        let what = match (of(|rule| rule.lets_through), of(|rule| !rule.lets_through)) {
            (true, false) => "Let through",
            (false, _) => "Blocked",
            _ => "Some let through, some blocked",
        };
        let ways = match (of(|rule| rule.comes_in), of(|rule| !rule.comes_in)) {
            (true, false) => "coming in",
            (false, _) => "going out",
            _ => "in both directions",
        };
        let file = self.program().and_then(|path| Path::new(path).file_name()).map(|file| format!("  \u{B7}  {}", file.to_string_lossy())).unwrap_or_default();
        format!("{}{what}, {ways}{file}", if self.is_on() { "" } else { "Off. " })
    }

    fn rows(self) -> Vec<Row> {
        let is_blocked = self.is_on() && self.rules.iter().any(|rule| rule.is_on && !rule.lets_through);
        let glyph = if is_blocked { "\u{E711}" } else if self.is_on() { "\u{E8FB}" } else { "\u{E738}" };
        let (id, name, note) = (self.key.clone(), self.name.clone(), self.note());
        LIST.entry(&id, glyph, name, note, || self.more())
    }

    fn more(&self) -> Vec<Row> {
        let act = |what: &'static str| {
            let key = self.key.clone();
            move || ask(&["firewall", "rules", &key, what])
        };
        let (on, off) = (act("on"), act("off"));
        let mut rows = vec![Row::switch("", "In force", self.is_on(), move |is_on| if is_on { on() } else { off() })];
        rows.extend(self.program().map(|program| Row::value("", "Program", program)));
        for rule in self.rules.iter().take(12) {
            let far = match rule.far.as_str() {
                "" | "*" => String::new(),
                "LocalSubnet" => " with this network".into(),
                far => format!(" with {}", far.replace(',', ", ").replace("/255.255.255.255", "")),
            };
            let direction = if rule.comes_in { "Comes in" } else { "Goes out" };
            let name = if rule.name == self.name { direction.to_string() } else { rule.name.clone() };
            let about = if rule.about == rule.name || rule.about.starts_with("ms-resource") { "" } else { &rule.about };
            let off = if rule.is_on || !self.is_on() { "" } else { "Off. " };
            rows.push(Row::value("", name, format!("{off}{}{far}", rule.way())).note(about));
        }
        if self.rules.len() > 12 {
            rows.push(Row::value("", format!("And {} more", self.rules.len() - 12), ""));
        }
        if self.rules.iter().all(Rule::is_from_windows) {
            return rows;
        }
        let first = &self.rules[0];
        if self.rules.iter().all(|rule| rule.networks == first.networks) {
            let mut places: Vec<(String, i32)> = WHERE.iter().map(|(name, networks)| (name.to_string(), *networks)).collect();
            if !places.iter().any(|(_, networks)| *networks == first.networks) {
                places.push((where_else(first.networks).into(), first.networks));
            }
            let at = places.iter().position(|(_, networks)| *networks == first.networks).unwrap_or(0);
            let (key, all) = (self.key.clone(), places.iter().map(|(_, networks)| *networks).collect::<Vec<_>>());
            rows.push(Row::pick("", "Counts", places.into_iter().map(|(name, _)| name).collect(), at, move |i| if i != at {
                ask(&["firewall", "networks", &key, &all[i].to_string()]);
            }));
        }
        if self.rules.iter().all(|rule| rule.lets_through == first.lets_through) {
            let (block, pass) = (act("block"), act("pass"));
            rows.push(Row::pick("", "What it does", vec!["Let through".into(), "Block".into()], !first.lets_through as usize, move |i| if i == 1 { block() } else { pass() }));
        }
        let gone = act("remove");
        rows.push(Row::careful("", "Remove it", "Remove", move || {
            gone();
            LIST.open("");
        }));
        rows
    }
}

fn where_else(networks: i32) -> &'static str {
    match networks & 7 {
        1 => "In the network of a company",
        2 => "At home",
        5 => "In a company and in strange networks",
        6 => "At home and in strange networks",
        _ => "Everywhere",
    }
}

/// What the copy with administrator rights does.
pub fn run(what: &[&str]) -> bool {
    let Ok(wall) = Wall::open() else { return false };
    let network = |name: &str| NETWORKS.iter().find(|network| network.0 == name).map(|network| network.2);
    let done = match what {
        ["watch", name, on @ ("on" | "off")] => network(name).map(|kind| unsafe { wall.0.put_FirewallEnabled(kind, truth(*on == "on")) }),
        ["shut", name, on @ ("on" | "off")] => network(name).map(|kind| unsafe { wall.0.put_BlockAllInboundTraffic(kind, truth(*on == "on")) }),
        ["block", program] => is_program(program).then(|| wall.block(program)),
        ["let in", program] => is_program(program).then(|| wall.let_in(program, 3)),
        ["let in", program, "everywhere"] => is_program(program).then(|| wall.let_in(program, NET_FW_PROFILE2_ALL.0)),
        ["port", port, how @ ("both" | "tcp" | "udp")] => ports(port).map(|port| wall.open_port(&port, how)),
        ["networks", key, networks] => networks.parse::<i32>().ok().filter(|networks| WHERE.iter().any(|(_, known)| known == networks) || (1..=7).contains(networks)).map(|networks| wall.change(key, |rule| unsafe { rule.SetProfiles(networks) })),
        ["rules", key, "on"] => Some(wall.change(key, |rule| unsafe { rule.SetEnabled(VARIANT_TRUE) })),
        ["rules", key, "off"] => Some(wall.change(key, |rule| unsafe { rule.SetEnabled(VARIANT_FALSE) })),
        ["rules", key, "block"] => Some(wall.change(key, |rule| unsafe { rule.SetAction(NET_FW_ACTION_BLOCK) })),
        ["rules", key, "pass"] => Some(wall.change(key, |rule| unsafe { rule.SetAction(NET_FW_ACTION_ALLOW) })),
        ["rules", key, "remove"] => Some(wall.remove(key)),
        ["as new"] => Some(unsafe { wall.0.RestoreLocalFirewallDefaults() }),
        _ => None,
    };
    done.is_some_and(|done| done.is_ok())
}

fn truth(on: bool) -> VARIANT_BOOL {
    if on { VARIANT_TRUE } else { VARIANT_FALSE }
}

fn is_program(path: &str) -> bool {
    Path::new(path).is_absolute() && Path::new(path).is_file()
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Numbers and spans of them as Windows takes them, or nothing if there is anything else in it.
fn ports(text: &str) -> Option<String> {
    let port = |text: &str| text.trim().parse::<u16>().ok().filter(|port| *port > 0);
    let parts: Option<Vec<String>> = text.split([',', ' ', ';']).filter(|part| !part.is_empty()).map(|part| match part.split_once('-') {
        Some((from, to)) => port(from).zip(port(to)).filter(|(from, to)| from < to).map(|(from, to)| format!("{from}-{to}")),
        None => port(part).map(|port| port.to_string()),
    }).collect();
    parts.filter(|parts| !parts.is_empty()).map(|parts| parts.join(","))
}

impl Wall {
    #[allow(clippy::too_many_arguments)]
    fn add(&self, name: &str, program: Option<&str>, way: NET_FW_RULE_DIRECTION, what: NET_FW_ACTION, protocol: NET_FW_IP_PROTOCOL, ports: &str, networks: i32) -> Result<()> {
        unsafe {
            let rule: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER)?;
            rule.SetName(&name.into())?;
            rule.SetDescription(&OURS.into())?;
            if let Some(program) = program {
                rule.SetApplicationName(&program.into())?;
            }
            rule.SetProtocol(protocol.0)?;
            if !ports.is_empty() {
                rule.SetLocalPorts(&ports.into())?;
            }
            rule.SetDirection(way)?;
            rule.SetProfiles(networks)?;
            rule.SetAction(what)?;
            rule.SetEnabled(VARIANT_TRUE)?;
            self.0.Rules()?.Add(&rule)
        }
    }

    fn let_in(&self, program: &str, networks: i32) -> Result<()> {
        // Whoever said no to Windows' own question has a rule that keeps the program shut whatever else is allowed.
        self.each(|rule| unsafe {
            let is_its = rule.ApplicationName().is_ok_and(|name| name.to_string().eq_ignore_ascii_case(program));
            if is_its && rule.Direction() == Ok(NET_FW_RULE_DIR_IN) && rule.Action() == Ok(NET_FW_ACTION_BLOCK) {
                let _ = rule.SetEnabled(VARIANT_FALSE);
            }
        })?;
        self.add(&format!("{} may be reached", file_name(program)), Some(program), NET_FW_RULE_DIR_IN, NET_FW_ACTION_ALLOW, NET_FW_IP_PROTOCOL_ANY, "", networks)
    }

    fn block(&self, program: &str) -> Result<()> {
        let name = format!("{} stays away from the network", file_name(program));
        for way in [NET_FW_RULE_DIR_IN, NET_FW_RULE_DIR_OUT] {
            self.add(&name, Some(program), way, NET_FW_ACTION_BLOCK, NET_FW_IP_PROTOCOL_ANY, "", NET_FW_PROFILE2_ALL.0)?;
        }
        Ok(())
    }

    fn open_port(&self, port: &str, how: &str) -> Result<()> {
        for (name, protocol) in [("tcp", NET_FW_IP_PROTOCOL_TCP), ("udp", NET_FW_IP_PROTOCOL_UDP)] {
            if how == name || how == "both" {
                self.add(&format!("Port {port}"), None, NET_FW_RULE_DIR_IN, NET_FW_ACTION_ALLOW, protocol, port, 3)?;
            }
        }
        Ok(())
    }

    fn of(&self, key: &str) -> Result<Vec<INetFwRule>> {
        let mut found = Vec::new();
        self.each(|rule| if unsafe { Rule::read(rule) }.is_ok_and(|read| read.key() == key) { found.push(rule.clone()) })?;
        if found.is_empty() { Err(Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG)) } else { Ok(found) }
    }

    fn change(&self, key: &str, how: impl Fn(&INetFwRule) -> Result<()>) -> Result<()> {
        self.of(key)?.iter().try_for_each(how)
    }

    /// Windows removes by the name alone, which other rules may have as well.
    fn remove(&self, key: &str) -> Result<()> {
        let all = unsafe { self.0.Rules()? };
        self.of(key)?.iter().try_for_each(|rule| unsafe {
            rule.SetName(&LEAVING.into())?;
            all.Remove(&LEAVING.into())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(name: &str, program: &str, group: &str) -> Rule {
        Rule {
            name: name.into(), program: program.into(), group: group.into(), about: String::new(), is_on: true, lets_through: true, comes_in: true,
            protocol: 6, ports: "80,443".into(), far_ports: "*".into(), far: "*".into(), networks: 3,
        }
    }

    #[test]
    fn rules_of_one_program_are_seen_as_one() {
        let udp = Rule { protocol: 17, ..rule("Game", r"C:\G\game.exe", "") };
        let blocked = Rule { lets_through: false, comes_in: false, ..rule("Other", r"C:\o.exe", "") };
        let off = Rule { is_on: false, ..rule("A", "", "") };
        let all = entries(vec![rule("Game", r"C:\g\GAME.exe", ""), off, udp, rule("Game", r"D:\else.exe", ""), blocked]);
        assert_eq!(all.iter().map(|entry| (entry.name.as_str(), entry.rules.len())).collect::<Vec<_>>(), [("Game", 2), ("Game", 1), ("Other", 1), ("A", 1)]);
        assert_eq!((all[0].note().as_str(), all[2].note().as_str()), ("Let through, coming in  \u{B7}  GAME.exe", "Blocked, going out  \u{B7}  o.exe"));
        assert!(all[2].is_of(2) && !all[0].is_of(2) && all[3].note().starts_with("Off."));
        assert_eq!(all[0].rules[0].way(), "TCP 80, 443");
    }

    #[test]
    fn only_numbers_are_ports() {
        assert_eq!(ports(" 25565 ").as_deref(), Some("25565"));
        assert_eq!(ports("80, 443 27015-27030").as_deref(), Some("80,443,27015-27030"));
        for wrong in ["", "0", "70000", "9-3", "all", "80;rm", "-5"] {
            assert_eq!(ports(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn nothing_else_is_changed() {
        crate::worker::prepare();
        for wrong in [&["watch", "nowhere", "off"][..], &["watch", "home", "maybe"], &["block", r"C:\no such file.exe"], &["port", "x", "tcp"], &["rules", "no such rule", "off"], &["networks", "x", "99"], &["else"]] {
            assert!(!run(wrong), "{wrong:?}");
        }
    }

    /// Changes the firewall of the PC and puts it back.
    #[test]
    #[ignore]
    fn a_rule_comes_changes_and_goes() {
        crate::worker::prepare();
        let of = |port: &str| Wall::open().unwrap().rules().into_iter().filter(|rule| rule.name == format!("Port {port}")).collect::<Vec<_>>();
        let before = Wall::open().unwrap().rules().len();
        assert!(run(&["port", "25999", "both"]) && run(&["port", "25998", "udp"]));
        let made = of("25999");
        assert_eq!((made.len(), of("25998").len(), made[0].networks, made[0].lets_through), (2, 1, 3, true));
        let key = made[0].key();
        assert!(run(&["rules", &key, "off"]) && of("25999").iter().all(|rule| !rule.is_on));
        assert!(run(&["rules", &key, "block"]) && of("25999").iter().all(|rule| !rule.lets_through));
        assert!(run(&["networks", &key, "4"]) && of("25999").iter().all(|rule| rule.networks == 4));
        assert!(run(&["rules", &key, "remove"]) && of("25999").is_empty() && of("25998").len() == 1);
        let program = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        assert!(run(&["block", &program]) && run(&["let in", &program]));
        let mine: Vec<Rule> = Wall::open().unwrap().rules().into_iter().filter(|rule| rule.program.eq_ignore_ascii_case(&program)).collect();
        assert_eq!(mine.len(), 3);
        for key in [mine[0].key(), mine[2].key(), of("25998")[0].key()] {
            assert!(run(&["rules", &key, "remove"]));
        }
        assert_eq!(Wall::open().unwrap().rules().len(), before);
        for (what, name) in [("shut", "home"), ("watch", "strange")] {
            let (new, old) = if what == "shut" { ("on", "off") } else { ("off", "on") };
            assert!(run(&[what, name, new]) && run(&[what, name, old]));
        }
    }
}
