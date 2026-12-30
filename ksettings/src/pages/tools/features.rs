//! Parts of Windows that can be switched on and off, instead of `OptionalFeatures.exe`.

use super::{ask, List};
use crate::rows::{Group, Row};
use crate::wmi::Directory;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static LIST: List = List::new();
/// Something was changed that only counts after a restart.
static WAITS: AtomicBool = AtomicBool::new(false);

struct Feature {
    name: String,
    title: String,
    about: String,
    on: bool,
}

pub fn read() -> Vec<Group> {
    let mut all = features();
    all.sort_by_key(|feature| feature.title.to_lowercase());
    all.retain(|feature| LIST.fits(&format!("{} {} {}", feature.title, feature.name, feature.about)));
    let (on, off): (Vec<Feature>, Vec<Feature>) = all.into_iter().partition(|feature| feature.on);
    let mut top = vec![LIST.search("Name of a feature")];
    if WAITS.load(Relaxed) {
        top.push(Row::value("\u{E777}", "Restart the PC to finish", "").note("What you changed is ready, but only counts after that"));
    }
    vec![Group::new("", top), Group::new("On", on.iter().map(row).collect()), Group::new("Off", off.iter().map(row).collect())]
}

fn row(feature: &Feature) -> Row {
    let name = feature.name.clone();
    let row = Row::switch("\u{E9F5}", feature.title.clone(), feature.on, move |on| {
        ask(&["feature", &name, if on { "on" } else { "off" }]);
        WAITS.store(true, Relaxed);
    });
    let about = if feature.about.is_empty() || feature.about == feature.title { feature.name.clone() } else { feature.about.clone() };
    row.note(about)
}

fn features() -> Vec<Feature> {
    let all = Directory::open(r"root\cimv2").and_then(|directory| directory.find("SELECT Name, Caption, Description, InstallState FROM Win32_OptionalFeature")).unwrap_or_default();
    let one = |thing: &crate::wmi::Thing| {
        let (name, title) = (thing.text("Name"), thing.text("Caption"));
        Feature { title: if title.is_empty() { name.clone() } else { title }, name, about: thing.text("Description"), on: thing.number("InstallState") == 1 }
    };
    all.iter().map(one).filter(|feature| !feature.name.is_empty()).collect()
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && !name.starts_with('-')
}

/// This runs with administrator rights.
pub fn set(name: &str, what: &str) -> bool {
    let feature = format!("/FeatureName:{name}");
    is_name(name) && match what {
        "on" => service(&["/Enable-Feature", "/All", &feature]),
        "off" => service(&["/Disable-Feature", &feature]),
        _ => false,
    }
}

/// Windows' own servicing changes its parts, so that updates know about it.
pub fn service(what: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    /// It worked, and the PC has to be restarted.
    const RESTART: i32 = 3010;
    // It only knows a name once it knows what to do.
    let status = std::process::Command::new("dism.exe").args(["/Online", "/NoRestart", "/Quiet"]).args(what).creation_flags(NO_WINDOW).status();
    status.is_ok_and(|status| matches!(status.code(), Some(0 | RESTART)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_are_found_and_only_their_names_are_passed_on() {
        crate::worker::prepare();
        let all = features();
        assert!(all.len() > 10 && all.iter().all(|feature| is_name(&feature.name) && !feature.title.is_empty()));
        assert!(!set("a /b", "on") && !set("-a", "on") && !set("", "off") && !set("TelnetClient", "maybe"));
    }
}
