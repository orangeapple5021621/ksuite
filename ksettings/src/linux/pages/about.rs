//! What is inside the PC, its name, and what runs on it.

use super::{beyond, heed};
use crate::rows::{Group, Row};
use crate::worker;
use kit::bus::{Bus, Value};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

const HOST: (&str, &str) = ("org.freedesktop.hostname1", "/org/freedesktop/hostname1");
const OWN: &str = env!("CARGO_PKG_VERSION");
const NEWS: &str = "https://github.com/orangeapple5021621/ksuite/releases";
/// Who made it and how a list of cards calls each, where the distribution has such a list.
const LISTS: [&str; 3] = ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids", "/usr/share/pci.ids"];

/// What the page about new versions said last.
static NEWEST: Mutex<String> = Mutex::new(String::new());

pub fn read() -> Vec<Group> {
    let about = Bus::system().and_then(|mut bus| bus.get_all(HOST.0, HOST.1, HOST.0)).ok();
    let said = |name: &str| about.as_ref().and_then(|about| about.get(name)).map(Value::text).unwrap_or_default();
    let model = [said("HardwareVendor"), said("HardwareModel")].join(" ").trim().to_string();
    let updates = ["mintupdate", "plasma-discover --mode update", "update-manager", "gnome-software --mode=updates", "pamac-manager --updates", "octopi"];
    let own = |glyph, title: &str, value: String| (!value.is_empty()).then(|| Row::value(glyph, title, value));
    vec![
        Group::new("", [
            Some(name(&said("StaticHostname"), &said("PrettyHostname"))),
            own("\u{E770}", "Model", model),
            own("\u{E950}", "Processor", tidy(&kit::cpu::name())),
            own("\u{E7F4}", "Graphics", graphics()),
            own("\u{E964}", "Memory", memory()),
        ].into_iter().flatten().collect()),
        Group::new("System", [
            own("\u{E946}", "Version", said("OperatingSystemPrettyName")),
            own("\u{E943}", "Kernel", said("KernelRelease")),
            own("\u{E7C4}", "Desktop", desktop()),
            beyond("\u{E895}", "Updates of the system and its programs", &updates),
        ].into_iter().flatten().collect()),
        Group::new("The suite", vec![suite(), Row::link("\u{E8A7}", "What is new", NEWS)]),
    ]
}

fn name(plain: &str, pretty: &str) -> Row {
    let shown = if pretty.is_empty() { plain } else { pretty };
    Row::field("\u{E977}", "Name", shown, "What others see in the network", |name| {
        const PATIENCE: Duration = Duration::from_secs(180);
        heed(Bus::system().and_then(|mut bus| {
            bus.may_ask = true;
            let mut set = |what: &str, name: &str| bus.ask_for(PATIENCE, HOST.0, HOST.1, HOST.0, what, &[name.into(), true.into()]);
            set("SetStaticHostname", &in_network(name))?;
            set("SetPrettyHostname", name)
        }));
    })
}

/// Names in the network have small letters, digits and dashes.
fn in_network(name: &str) -> String {
    let plain: String = name.to_lowercase().replace('\'', "").chars().map(|letter| if letter.is_ascii_alphanumeric() { letter } else { '-' }).collect();
    let parts: Vec<&str> = plain.split('-').filter(|part| !part.is_empty()).collect();
    let whole = parts.join("-");
    if whole.is_empty() { "linux".into() } else { whole.chars().take(63).collect() }
}

fn tidy(name: &str) -> String {
    let name = name.replace("(R)", "").replace("(TM)", "").replace("(tm)", "").replace(" CPU", "");
    name.split('@').next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn desktop() -> String {
    let name = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let name = name.rsplit(':').next().unwrap_or_default().trim_start_matches("X-").replace("KDE", "KDE Plasma");
    let by = if std::env::var_os("WAYLAND_DISPLAY").is_some() { "Wayland" } else { "X11" };
    if name.is_empty() { by.into() } else { format!("{name} on {by}") }
}

fn memory() -> String {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kilobytes = text.lines().find_map(|line| line.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0);
    // The kernel keeps a little for itself before it counts.
    format!("{:.0} GB", (kilobytes / (1 << 20) as f64).ceil())
}

fn graphics() -> String {
    let list = LISTS.iter().find_map(|path| std::fs::read(path).ok()).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
    let number = |path: &Path| std::fs::read_to_string(path).ok().map(|text| text.trim().trim_start_matches("0x").to_lowercase());
    let mut names = Vec::new();
    for card in std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten() {
        let (device, file) = (card.path().join("device"), card.file_name().to_string_lossy().into_owned());
        if !file.starts_with("card") || file.contains('-') {
            continue;
        }
        let (Some(maker), Some(model)) = (number(&device.join("vendor")), number(&device.join("device"))) else { continue };
        names.extend(card_named(&list, &maker, &model).filter(|name| !names.contains(name)));
    }
    names.join(" and ")
}

/// Makers stand at the start of a line, and below each its cards behind a tab.
fn card_named(list: &str, maker: &str, model: &str) -> Option<String> {
    let mut lines = list.lines().skip_while(|line| !line.to_lowercase().starts_with(maker));
    let by = lines.next()?[maker.len()..].trim();
    let card = lines.take_while(|line| line.starts_with('\t')).find_map(|line| line.strip_prefix('\t')?.strip_prefix(model)).unwrap_or_default();
    let (by, card) = (in_brackets(by), in_brackets(card.trim()));
    Some(format!("{by} {card}").trim().to_string())
}

/// The name that people know, if there is one behind the one of the chip.
fn in_brackets(name: &str) -> &str {
    name.rsplit_once('[').and_then(|(_, rest)| rest.strip_suffix(']')).map_or(name, |name| name.split('/').next().unwrap_or(name).trim())
}

fn suite() -> Row {
    let said = NEWEST.lock().unwrap().clone();
    Row::button("\u{E74C}", format!("K Suite {OWN}"), "Look for updates", || {
        let found = look();
        *NEWEST.lock().unwrap() = found;
        worker::load(super::Page::About);
    }).note(if said.is_empty() { "Comes as a package like other programs. Asks GitHub only when you press this".into() } else { said })
}

/// What GitHub has as the newest version.
fn look() -> String {
    let address = format!("{NEWS}/latest/download/update.txt");
    let Ok(Some(text)) = kit::fetch::text(&address) else { return "GitHub does not answer".into() };
    match text.strip_prefix("K Suite ").and_then(|rest| rest.split_whitespace().next()) {
        Some(newest) if parts(newest) > parts(OWN) => format!("Version {newest} is there. \"What is new\" leads to it"),
        Some(_) => "This is the newest version".into(),
        None => "GitHub says something that this version does not understand".into(),
    }
}

fn parts(version: &str) -> Vec<u32> {
    version.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_have_the_names_that_people_know() {
        let list = "1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t73bf  Navi 21 [Radeon RX 6800/6800 XT / 6900 XT]\n\t\t1002 0e3a  Radeon\n10de  NVIDIA Corporation\n\t2684  AD102 [GeForce RTX 4090]\n";
        assert_eq!(card_named(list, "10de", "2684").unwrap(), "NVIDIA Corporation GeForce RTX 4090");
        assert_eq!(card_named(list, "1002", "73bf").unwrap(), "AMD Radeon RX 6800");
        assert_eq!((card_named(list, "10de", "ffff").unwrap(), card_named(list, "8086", "1")), ("NVIDIA Corporation".into(), None));
    }

    #[test]
    fn names_fit_into_the_network() {
        assert_eq!((in_network("Anna's big PC!"), in_network("box-1"), in_network("\u{fc}\u{df}")), ("annas-big-pc".into(), "box-1".into(), "linux".into()));
        assert_eq!(tidy("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz"), "Intel Core i7-8700K");
        assert!(parts("1.15.10") > parts("1.15.9"));
    }
}
