//! How the desktop wants programs to look, wherever it keeps that.

pub use super::places::is_desktop;
use super::{ini, places};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

/// What a file of settings says, from the first of these places that has it.
pub fn said(files: &[PathBuf], part: &str, name: &str) -> Option<String> {
    files.iter().find_map(|file| {
        let text = std::fs::read_to_string(file).ok()?;
        let value = ini::parts(&text).get(part)?.get(name)?.trim_matches('"').to_string();
        (!value.is_empty()).then_some(value)
    })
}

pub fn kde() -> Vec<PathBuf> {
    vec![places::config().join("kdeglobals"), places::config().join("kdedefaults/kdeglobals"), "/etc/xdg/kdeglobals".into()]
}

fn gtk() -> Vec<PathBuf> {
    vec![places::config().join("gtk-4.0/settings.ini"), places::config().join("gtk-3.0/settings.ini"), "/etc/gtk-3.0/settings.ini".into()]
}

/// The text that a desktop on X11 tells all its programs under this name.
fn told(name: &str) -> Option<String> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let atom = |name: &str| Some(conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom);
    let owner = conn.get_selection_owner(atom(&format!("_XSETTINGS_S{screen}"))?).ok()?.reply().ok()?.owner;
    if owner == x11rb::NONE || conn.setup().roots.is_empty() {
        return None;
    }
    let all = conn.get_property(false, owner, atom("_XSETTINGS_SETTINGS")?, AtomEnum::ANY, 0, 1 << 16).ok()?.reply().ok()?.value;
    setting(&all, name)
}

fn setting(all: &[u8], wanted: &str) -> Option<String> {
    let is_big = *all.first()? == 1;
    let number = |at: usize, long: usize| {
        let bytes = all.get(at..at + long)?;
        let add = |sum: usize, byte: &u8| sum << 8 | *byte as usize;
        Some(if is_big { bytes.iter().fold(0, add) } else { bytes.iter().rev().fold(0, add) })
    };
    let mut at = 12;
    for _ in 0..number(8, 4)? {
        const NUMBER: u8 = 0;
        const TEXT: u8 = 1;
        let (kind, long) = (*all.get(at)?, number(at + 2, 2)?);
        let name = all.get(at + 4..at + 4 + long)?;
        let value = at + 4 + long.next_multiple_of(4) + 4;
        at = match kind {
            NUMBER => value + 4,
            TEXT => {
                let long = number(value, 4)?;
                if name == wanted.as_bytes() {
                    return String::from_utf8(all.get(value + 4..value + 4 + long)?.to_vec()).ok();
                }
                value + 4 + long.next_multiple_of(4)
            }
            _ => value + 8,
        };
    }
    None
}

/// What the desktop says about its own programs, through the service that is the same on all of them.
pub fn asked(part: &str, name: &str) -> Option<super::bus::Value> {
    let answer = super::bus::Bus::session().ok()?.ask("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings", "Read", &[part.into(), name.into()]).ok()?;
    answer.into_iter().next()
}

/// The themes that icons come from, the one of the desktop first.
pub fn icon_themes() -> Vec<String> {
    static KNOWN: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    const STAYS: Duration = Duration::from_secs(20);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, themes)) = known.as_ref().filter(|(since, _)| since.elapsed() < STAYS) {
        return themes.clone();
    }
    let own = if is_desktop("KDE") { said(&kde(), "Icons", "Theme").or_else(|| Some("breeze".into())) } else { told("Net/IconThemeName") };
    let own = own.or_else(|| said(&gtk(), "Settings", "gtk-icon-theme-name")).or_else(|| asked("org.gnome.desktop.interface", "icon-theme").map(|name| name.text()));
    let usual = ["breeze", "Mint-Y", "Adwaita", "Papirus", "gnome"].map(String::from);
    let themes: Vec<String> = own.into_iter().chain(usual).collect();
    *known = Some((Instant::now(), themes.clone()));
    themes
}

/// Says which picture the bar shows behind everything, where no desktop does that.
pub fn own_wallpaper() -> PathBuf {
    crate::settings::folder().join("wallpaper")
}

/// The program that draws the background beside a plain window manager, if it is one that can be told what to draw.
/// https://github.com/LGFae/swww, called awww since 2025.
fn painter() -> Option<(&'static str, String)> {
    ["awww", "swww"].into_iter().find_map(|name| {
        let told = Command::new(name).arg("query").stderr(Stdio::null()).output().ok()?;
        told.status.success().then(|| (name, String::from_utf8_lossy(&told.stdout).into_owned()))
    })
}

/// The picture of the desktop, if the desktop says which it is.
pub fn wallpaper() -> Option<PathBuf> {
    // The suite's own desktop comes first, where it is the one that draws.
    let own = std::fs::read_to_string(own_wallpaper()).ok().map(|path| PathBuf::from(path.trim()));
    let asked = |part: &str, name: &str| {
        let told = Command::new("gsettings").args(["get", part, name]).stderr(Stdio::null()).output().ok()?;
        address(String::from_utf8_lossy(&told.stdout).trim().trim_matches('\''))
    };
    let plasma = || {
        let text = std::fs::read_to_string(places::config().join("plasma-org.kde.plasma.desktop-appletsrc")).unwrap_or_default();
        text.lines().filter_map(|line| line.strip_prefix("Image=")).find_map(address).or_else(given)
    };
    let hyprland = || {
        let hyprpaper = std::fs::read_to_string(places::config().join("hypr/hyprpaper.conf")).ok()?;
        let lines = hyprpaper.lines().map(str::trim).filter(|line| !line.ends_with('{'));
        let path = lines.filter_map(|line| line.strip_prefix("wallpaper").or_else(|| line.strip_prefix("path"))).find_map(|rest| rest.rsplit([',', '=']).next())?;
        address(path.trim())
    };
    let xfce = || {
        let all = run("xfconf-query", &["-c", "xfce4-desktop", "-l", "-v"])?;
        all.lines().filter_map(|line| line.split_once("/last-image")).find_map(|(_, path)| address(path.trim()))
    };
    own.filter(|path| path.is_file())
        .or_else(|| is_desktop("KDE").then(plasma).flatten())
        .or_else(|| painter().and_then(|(_, told)| address(told.lines().next()?.split_once("image: ")?.1.trim())))
        .or_else(|| is_desktop("Hyprland").then(hyprland).flatten())
        .or_else(|| is_desktop("XFCE").then(xfce).flatten())
        .or_else(|| is_desktop("MATE").then(|| asked("org.mate.background", "picture-filename")).flatten())
        .or_else(|| is_desktop("X-Cinnamon").then(|| asked("org.cinnamon.desktop.background", "picture-uri")).flatten())
        .or_else(|| asked("org.gnome.desktop.background", "picture-uri"))
}

/// Has the desktop show another picture. False if it has no way to be told.
pub fn set_wallpaper(path: &std::path::Path) -> bool {
    let done = |program: &str, words: &[&str]| {
        let mut command = Command::new(program);
        command.args(words).arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        command.status().is_ok_and(|done| done.success())
    };
    let link = super::uri::of_path(path);
    let set = |part: &str| Command::new("gsettings").args(["set", part, "picture-uri", &link]).stderr(Stdio::null()).status().is_ok_and(|done| done.success());
    if is_desktop("KDE") {
        return done("plasma-apply-wallpaperimage", &[]);
    }
    if is_desktop("X-Cinnamon") {
        return set("org.cinnamon.desktop.background");
    }
    if is_desktop("MATE") {
        return done("gsettings", &["set", "org.mate.background", "picture-filename"]);
    }
    if is_desktop("XFCE") {
        // It has one for every screen and every desktop.
        let all = run("xfconf-query", &["-c", "xfce4-desktop", "-l"]).unwrap_or_default();
        let set = all.lines().filter(|name| name.ends_with("/last-image")).filter(|name| done("xfconf-query", &["-c", "xfce4-desktop", "-p", name, "-s"])).count();
        return set > 0;
    }
    if is_desktop("GNOME") {
        let dark = Command::new("gsettings").args(["set", "org.gnome.desktop.background", "picture-uri-dark", &link]).stderr(Stdio::null()).status();
        return set("org.gnome.desktop.background") && dark.is_ok();
    }
    painter().is_some_and(|(name, _)| done(name, &["img"]))
}

/// Whether this desktop opens a menu of its own with the Super key.
pub fn has_own_menu() -> bool {
    ["KDE", "GNOME", "X-Cinnamon", "MATE", "XFCE", "Budgie", "LXQt"].iter().any(|desktop| is_desktop(desktop))
}

/// Where a desktop keeps the name of its look: the program that knows it, how to ask it, and how to tell it.
struct Place {
    program: &'static str,
    ask: &'static [&'static str],
    tell: &'static [&'static str],
}

fn places_of_looks() -> Vec<Place> {
    let setting = |ask, tell| Place { program: "gsettings", ask, tell };
    if is_desktop("X-Cinnamon") {
        return vec![
            setting(&["get", "org.cinnamon.desktop.interface", "gtk-theme"], &["set", "org.cinnamon.desktop.interface", "gtk-theme"]),
            setting(&["get", "org.cinnamon.theme", "name"], &["set", "org.cinnamon.theme", "name"]),
        ];
    }
    if is_desktop("MATE") {
        return vec![setting(&["get", "org.mate.interface", "gtk-theme"], &["set", "org.mate.interface", "gtk-theme"])];
    }
    if is_desktop("XFCE") {
        let asks = ["-c", "xsettings", "-p", "/Net/ThemeName"].as_slice();
        return vec![Place { program: "xfconf-query", ask: asks, tell: &["-c", "xsettings", "-p", "/Net/ThemeName", "-s"] }];
    }
    vec![setting(&["get", "org.gnome.desktop.interface", "gtk-theme"], &["set", "org.gnome.desktop.interface", "gtk-theme"])]
}

fn run(program: &str, words: &[&str]) -> Option<String> {
    let done = Command::new(program).args(words).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    done.status.success().then(|| String::from_utf8_lossy(&done.stdout).trim().trim_matches('\'').to_string())
}

const PREFERENCE: [&str; 2] = ["org.gnome.desktop.interface", "color-scheme"];

/// Whether programs on this desktop are asked to be dark. None if it does not say.
pub fn is_dark() -> Option<bool> {
    if is_desktop("KDE") {
        return Some(said(&kde(), "General", "ColorScheme").is_some_and(|name| is_dark_name(&name)));
    }
    let by_name = || places_of_looks().first().and_then(|place| run(place.program, place.ask)).map(|name| is_dark_name(&name));
    let preference = || run("gsettings", &["get", PREFERENCE[0], PREFERENCE[1]]);
    if has_own_menu() && !is_desktop("GNOME") { by_name() } else { preference().map(|said| said == "prefer-dark").or_else(by_name) }
}

/// Has programs be dark or light from now on. False if the look in use has no partner for that.
pub fn set_dark(on: bool) -> bool {
    if is_desktop("KDE") {
        let now = said(&kde(), "General", "ColorScheme").unwrap_or_default();
        let schemes: Vec<String> = places::data().iter().flat_map(|folder| names_in(&folder.join("color-schemes"))).map(|name| name.trim_end_matches(".colors").to_string()).collect();
        let usual = if on { "BreezeDark" } else { "BreezeLight" };
        return run("plasma-apply-colorscheme", &[&partner(&now, on, &schemes).unwrap_or_else(|| usual.into())]).is_some();
    }
    let preferred = run("gsettings", &["set", PREFERENCE[0], PREFERENCE[1], if on { "prefer-dark" } else { "default" }]).is_some();
    let folders = places::data().iter().map(|folder| folder.join("themes")).chain([PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".themes")]).collect::<Vec<_>>();
    let themes: Vec<String> = folders.iter().flat_map(|folder| names_in(folder)).collect();
    let told = places_of_looks().iter().filter(|place| {
        let Some(other) = run(place.program, place.ask).and_then(|now| partner(&now, on, &themes)) else { return false };
        run(place.program, &[place.tell, &[&*other]].concat()).is_some()
    }).count();
    told > 0 || preferred && (!has_own_menu() || is_desktop("GNOME"))
}

fn names_in(folder: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(folder).into_iter().flatten().flatten().map(|one| one.file_name().to_string_lossy().into_owned()).collect()
}

fn is_dark_name(name: &str) -> bool {
    name.to_lowercase().contains("dark")
}

/// The look that goes by the same name except for the word that says whether it is dark.
fn partner(now: &str, dark: bool, all: &[String]) -> Option<String> {
    const SHADES: [&str; 3] = ["darker", "dark", "light"];
    let plain = |name: &str| SHADES.iter().fold(name.to_lowercase(), |name, shade| name.replace(shade, "")).replace(['-', '_', ' '], "");
    if is_dark_name(now) == dark {
        return Some(now.into());
    }
    let mut fits: Vec<&String> = all.iter().filter(|name| plain(name) == plain(now) && is_dark_name(name) == dark).collect();
    // "Darker" only has dark frames around light windows.
    fits.sort_by_key(|name| (name.to_lowercase().contains("darker"), name.len()));
    fits.first().map(|name| name.to_string())
}

/// The picture that Plasma starts with, where nobody has chosen one.
fn given() -> Option<PathBuf> {
    let looks = PathBuf::from("/usr/share/plasma/look-and-feel");
    let own = said(&kde(), "KDE", "LookAndFeelPackage").map(|name| looks.join(name));
    // A distribution brings its own beside those of KDE.
    let all = std::fs::read_dir(&looks).into_iter().flatten().flatten().map(|one| one.path());
    let others = all.filter(|path| !path.file_name().unwrap_or_default().to_string_lossy().starts_with("org.kde."));
    let files: Vec<PathBuf> = own.into_iter().chain(others).chain([looks.join("org.kde.breeze.desktop")]).map(|look| look.join("contents/defaults")).collect();
    files.iter().filter_map(|file| said(std::slice::from_ref(file), "Wallpaper", "Image")).find_map(|name| address(&format!("/usr/share/wallpapers/{name}")))
}

/// The picture at an address or a path. Plasma names a folder that has one picture in many sizes.
fn address(text: &str) -> Option<PathBuf> {
    let path = if text.starts_with("file:") { super::uri::to_path(text)? } else { PathBuf::from(text.replacen('~', &std::env::var("HOME").unwrap_or_default(), if text.starts_with("~/") { 1 } else { 0 })) };
    if !path.is_dir() {
        return path.is_file().then_some(path);
    }
    let all: Vec<PathBuf> = std::fs::read_dir(path.join("contents/images")).ok()?.flatten().map(|one| one.path()).collect();
    fitting(&all).cloned()
}

/// Of the same picture in many sizes, each called like `1920x1080.png`, the largest in the shape of most screens.
pub fn fitting(all: &[PathBuf]) -> Option<&PathBuf> {
    const USUAL: f32 = 16.0 / 9.0;
    let size = |path: &PathBuf| {
        let (w, h) = path.file_stem()?.to_str()?.split_once('x')?;
        Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok().filter(|h| *h > 0)?))
    };
    all.iter().max_by_key(|path| {
        let (w, h) = size(path).unwrap_or((0, 1));
        (-((w as f32 / h as f32 - USUAL).abs() * 10.0).round() as i32, w)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_have_a_darker_partner() {
        let all = ["Mint-Y", "Mint-Y-Dark", "Mint-Y-Darker", "Mint-Y-Aqua", "Mint-Y-Dark-Aqua", "BreezeLight", "BreezeDark", "Adwaita"].map(String::from);
        let other = |now: &str, dark| partner(now, dark, &all);
        assert_eq!(other("Mint-Y", true).as_deref(), Some("Mint-Y-Dark"));
        assert_eq!(other("Mint-Y-Dark-Aqua", false).as_deref(), Some("Mint-Y-Aqua"));
        assert_eq!(other("BreezeLight", true).as_deref(), Some("BreezeDark"));
        assert_eq!((other("Adwaita", true), other("Mint-Y-Dark", true).as_deref()), (None, Some("Mint-Y-Dark")));
    }

    #[test]
    fn the_picture_for_most_screens_is_taken() {
        let all = ["1080x2160.svg", "2520x1080.svg", "1280x720.svg", "1920x1080.svg", "5120x3200.svg", "other.png"].map(PathBuf::from);
        assert_eq!(fitting(&all), Some(&all[3]));
        assert_eq!((fitting(&all[5..]), fitting(&[])), (Some(&all[5]), None));
    }

    #[test]
    fn the_settings_of_x11_are_read() {
        let mut all = vec![0u8, 0, 0, 0, 7, 0, 0, 0, 3, 0, 0, 0];
        all.extend(b"\0\0\x07\0Gtk/Num\0\x01\0\0\0\x2A\0\0\0");
        all.extend(b"\x02\0\x03\0Col\0\x01\0\0\0\x01\0\x02\0\x03\0\x04\0");
        all.extend(b"\x01\0\x11\0Net/IconThemeName\0\0\0\x01\0\0\0\x06\0\0\0Mint-Y\0\0");
        assert_eq!(setting(&all, "Net/IconThemeName").as_deref(), Some("Mint-Y"));
        assert_eq!((setting(&all, "Gtk/Num"), setting(&all[..40], "Net/IconThemeName"), setting(&[], "x")), (None, None, None));
    }
}
