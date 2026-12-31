//! Whether pages may draw with the graphics card, as chosen on `tangerine://home/webgl`. The engine only takes that
//! when it starts.

use crate::{bring, home, home_folder};
use serde_json::json;
use std::path::PathBuf;
use std::sync::OnceLock;

pub const ADDRESS: &str = "tangerine://home/webgl";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Choice {
    Off,
    /// Where the engine trusts the graphics card.
    On,
    Always,
}
use Choice::*;

const NAMES: [(Choice, &str); 3] = [(Off, "off"), (On, "on"), (Always, "always")];

/// What the running engine was told.
static BEGUN: OnceLock<Choice> = OnceLock::new();

impl Choice {
    fn of(name: &str) -> Option<Self> {
        NAMES.iter().find(|(_, known)| *known == name.trim()).map(|(choice, _)| *choice)
    }

    fn name(self) -> &'static str {
        NAMES.iter().find(|(choice, _)| *choice == self).map_or("on", |(_, name)| name)
    }

    fn switches(self) -> &'static [&'static str] {
        match self {
            Off => &["disable-3d-apis"],
            On => &[],
            // Drivers on the engine's black list, a processor instead of a card, and pages that made the card crash.
            Always => &["ignore-gpu-blocklist", "enable-unsafe-swiftshader", "disable-domain-blocking-for-3d-apis"],
        }
    }
}

fn note() -> PathBuf {
    home_folder().join("User Data").join("Tangerine WebGL")
}

fn chosen() -> Choice {
    std::fs::read_to_string(note()).ok().and_then(|name| Choice::of(&name)).unwrap_or(On)
}

/// What the engine has to be started with.
pub fn switches() -> &'static [&'static str] {
    BEGUN.get_or_init(chosen).switches()
}

/// What stands behind `ADDRESS`. Only our own page knows `pass`.
pub fn page(address: &str, pass: &str) -> Option<String> {
    let rest = address.strip_prefix("webgl")?;
    let asked = rest.strip_prefix('?').and_then(|asked| asked.strip_prefix(pass)).and_then(|asked| asked.strip_prefix('&'));
    if let Some(choice) = asked.and_then(Choice::of) {
        let _ = std::fs::write(note(), choice.name());
    } else if asked == Some("again") {
        bring::start_again(ADDRESS);
    }
    let state = json!({ "chosen": chosen().name(), "begun": BEGUN.get().map_or("on", |begun| begun.name()), "pass": pass }).to_string();
    Some(include_str!("webgl.html").replace("{style}", home::STYLE).replace("{fruit}", &home::fruit()).replace("{state}", &home::quoted(&state)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_survives_being_written_down() {
        for (choice, name) in NAMES {
            assert_eq!((Choice::of(name), Choice::of(&format!("{name}\r\n")), choice.name()), (Some(choice), Some(choice), name));
        }
        assert_eq!(Choice::of("again"), None);
        assert!(On.switches().is_empty() && Off.switches() == ["disable-3d-apis"]);
    }

    #[test]
    fn only_our_own_page_changes_it() {
        assert!(page("bring", "7").is_none());
        let shown = page("webgl", "7").unwrap();
        assert!(shown.contains(r#"\"pass\":\"7\""#) && !shown.contains("{style}") && !shown.contains("{state}"));
        let before = chosen();
        page(if before == Off { "webgl?8&on" } else { "webgl?8&off" }, "7").unwrap();
        assert_eq!(chosen(), before);
    }
}
