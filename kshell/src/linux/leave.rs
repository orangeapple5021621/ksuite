//! Turning the PC off and everything that comes close to it, in the way of the desktop that runs: it lets programs
//! save first. Where there is none, the service that looks after everybody's sessions does it.

use kit::apps::find;
use kit::bus::{Bus, Value};
use kit::{hypr, keep};
use std::process::{Command, Stdio};

/// A desktop, and how it signs out, restarts and turns off.
const THEIRS: [(&str, [&str; 3]); 6] = [
    ("X-Cinnamon", ["cinnamon-session-quit --logout --no-prompt", "cinnamon-session-quit --reboot --no-prompt", "cinnamon-session-quit --power-off --no-prompt"]),
    ("GNOME", ["gnome-session-quit --logout --no-prompt", "gnome-session-quit --reboot --no-prompt", "gnome-session-quit --power-off --no-prompt"]),
    ("XFCE", ["xfce4-session-quit --logout", "xfce4-session-quit --reboot", "xfce4-session-quit --halt"]),
    ("MATE", ["mate-session-save --force-logout", "", ""]),
    ("Hyprland", ["hyprshutdown", "", ""]),
    ("sway", ["swaymsg exit", "", ""]),
];
/// What locks the screen, the first that is there. The last ones belong to displays without a desktop.
const LOCKS: [&str; 7] = [
    "cinnamon-screensaver-command --lock",
    "mate-screensaver-command --lock",
    "xflock4",
    "hyprlock",
    "swaylock -f",
    "i3lock",
    "xdg-screensaver lock",
];
const LOGIN: (&str, &str, &str) = ("org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager");

/// `off`, `restart`, `sleep`, `lock` or `signout`.
pub fn carry_out(what: &str) {
    let what = what.to_string();
    // Some of them only answer once it is done.
    std::thread::spawn(move || match &*what {
        "lock" => lock(),
        "sleep" => _ = ask_login("Suspend"),
        "signout" => _ = end(0, "logout") || hypr::is_here() && hypr::leave() || sign_out(),
        "restart" => _ = end(1, "logoutAndReboot") || ask_login("Reboot"),
        "off" => _ = end(2, "logoutAndShutdown") || ask_login("PowerOff"),
        _ => {}
    });
}

fn run(command: &str) -> bool {
    let words: Vec<&str> = command.split(' ').collect();
    if words[0].is_empty() || find(words[0]).is_none() {
        return false;
    }
    Command::new(words[0]).args(&words[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|done| done.success())
}

fn end(way: usize, plasma: &str) -> bool {
    if kit::looks::is_desktop("KDE") {
        let ask = || Bus::session()?.ask("org.kde.Shutdown", "/Shutdown", "org.kde.Shutdown", plasma, &[]);
        return ask().is_ok();
    }
    THEIRS.iter().filter(|(desktop, _)| kit::looks::is_desktop(desktop)).any(|(_, commands)| run(commands[way]))
}

fn ask_login(what: &str) -> bool {
    // The service asks for a password by itself if somebody else is signed in as well.
    let ask = || Bus::system()?.ask(LOGIN.0, LOGIN.1, LOGIN.2, what, &[Value::Flag(true)]);
    ask().is_ok()
}

fn sign_out() -> bool {
    let Ok(session) = std::env::var("XDG_SESSION_ID") else { return false };
    let ask = || Bus::system()?.ask(LOGIN.0, LOGIN.1, LOGIN.2, "TerminateSession", &[(&*session).into()]);
    ask().is_ok()
}

fn lock() {
    /// Of somebody's own, in `power.txt`.
    const OWN: (&str, &str) = ("power", "lock");
    if keep::get(OWN.0, OWN.1).is_some_and(|command| run(&command)) {
        return;
    }
    let ask = |name: &str, path: &str| Bus::session().and_then(|mut bus| if bus.has(name) { bus.ask(name, path, name, "Lock", &[]) } else { Err("nobody has it".into()) }).is_ok();
    let by_desktop = (kit::looks::is_desktop("KDE") && ask("org.freedesktop.ScreenSaver", "/ScreenSaver")) || (kit::looks::is_desktop("GNOME") && ask("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver"));
    if !by_desktop && !LOCKS.iter().any(|command| run(command)) {
        let _ = Command::new("loginctl").arg("lock-session").status();
    }
}
