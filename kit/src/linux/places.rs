//! Where programs of a Linux desktop look for things.

use std::path::PathBuf;

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
}

fn named(name: &str, usual: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| home().join(usual))
}

pub fn config() -> PathBuf {
    named("XDG_CONFIG_HOME", ".config")
}

pub fn cache() -> PathBuf {
    named("XDG_CACHE_HOME", ".cache")
}

pub fn own_data() -> PathBuf {
    named("XDG_DATA_HOME", ".local/share")
}

/// The desktops that run, such as "KDE" or "X-Cinnamon" or "GNOME".
pub fn is_desktop(name: &str) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|all| all.split(':').any(|own| own.eq_ignore_ascii_case(name)))
}

/// Everything that programs bring along: the user's own first, then that of the system.
pub fn data() -> Vec<PathBuf> {
    let all = std::env::var("XDG_DATA_DIRS").ok().filter(|all| !all.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    [own_data()].into_iter().chain(all.split(':').map(PathBuf::from)).collect()
}
