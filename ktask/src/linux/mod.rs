//! What only Linux does, and how.

pub mod process;
pub mod sample;

pub use kit::startup;
use kit::apps;

/// What the system is called, and how programs that start by themselves are spoken of.
pub const SYSTEM: &str = "Linux";
pub const STARTS: &str = "start when you sign in";
pub const DISK: &str = "Disk";

/// Linux stops working or signs out without these.
pub const NEEDED: [&str; 31] = [
    "system", "systemd", "init", "runit", "openrc", "systemd-journald", "systemd-logind", "systemd-udevd", "systemd-userwork", "elogind", "seatd",
    "dbus-daemon", "dbus-broker", "dbus-broker-launch", "polkitd", "xorg", "xwayland", "kwin_wayland", "kwin_wayland_wrapper", "kwin_x11", "hyprland",
    "cinnamon", "cinnamon-session-binary", "gnome-shell", "gnome-session-binary", "ksmserver", "startplasma-wayland", "startplasma-x11", "sddm", "lightdm", "greetd",
];

/// Whoever ends this only wants it to begin anew, because something starts it again at once.
pub fn comes_back(file: &str) -> bool {
    file == "plasmashell"
}

/// A file whose icon stands for a program that has none.
pub fn own_icon(_: &str) -> Option<String> {
    None
}

/// Runs this program once more as administrator, if the desktop can ask for that.
pub fn ask_as_admin(words: impl IntoIterator<Item = String>) {
    let Ok(own) = std::env::current_exe() else { return };
    let all = ["pkexec".into(), own.to_string_lossy().into_owned()].into_iter().chain(words).collect::<Vec<String>>();
    let _ = apps::launch(&all, None, None);
}

/// Every desktop has settings of its own.
pub fn open_settings() {
    const KNOWN: [&str; 5] = ["systemsettings", "cinnamon-settings", "gnome-control-center", "xfce4-settings-manager", "nwg-look"];
    if let Some(program) = KNOWN.iter().find(|program| apps::find(program).is_some()) {
        let _ = apps::launch(&[program.to_string()], None, None);
    }
}
