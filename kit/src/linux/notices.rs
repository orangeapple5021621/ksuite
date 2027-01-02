//! What the bar and the settings have to agree on about notifications.

use super::keep::{get, set};

/// Where this is kept.
pub const KEY: &str = "notices";
/// The name that the suite itself notifies under.
pub const SUITE: &str = "KSuite";
const QUIET: &str = "quiet";

/// How much an app may say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Shown,
    /// Goes to the list without showing up on the screen.
    Listed,
    Off,
}

pub fn is_quiet() -> bool {
    get(KEY, QUIET).is_some()
}

/// Do not disturb: everything still goes to the list, but nothing shows up on the screen.
pub fn set_quiet(on: bool) {
    set(KEY, QUIET, on.then_some("yes"));
}

pub fn level(app: &str) -> Level {
    match get(KEY, &format!("app {app}")).as_deref() {
        Some("off") => Level::Off,
        Some("listed") => Level::Listed,
        _ => Level::Shown,
    }
}

pub fn set_level(app: &str, level: Level) {
    let word = match level {
        Level::Shown => None,
        Level::Listed => Some("listed"),
        Level::Off => Some("off"),
    };
    set(KEY, &format!("app {app}"), word);
}

/// These desktops show notifications themselves. Everywhere else the suite does, if nobody else came first.
pub fn are_ours() -> bool {
    const HAVE_THEIR_OWN: [&str; 7] = ["KDE", "GNOME", "X-Cinnamon", "Cinnamon", "XFCE", "MATE", "Budgie"];
    std::env::var_os("KSUITE_NOTICES").is_some() || !HAVE_THEIR_OWN.iter().any(|name| super::places::is_desktop(name))
}
