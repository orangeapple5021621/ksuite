//! Takes over what someone has set in Windows Terminal.

use crate::json::Json;
use crate::look::{Book, Values, COLOURS};
use crate::schemes::{self, hex, Scheme};
use std::path::PathBuf;

/// Schemes that come with Windows Terminal and are not written in its settings: the name there, and the one here.
const SAME: [(&str, &str); 7] = [
    ("Campbell", "Windows"),
    ("Campbell Powershell", "Windows"),
    ("One Half Dark", "One Dark"),
    ("One Half Light", "One Light"),
    ("Solarized Dark", "Solarized Dark"),
    ("Solarized Light", "Solarized Light"),
    ("Vintage", "CGA"),
];

const TANGO: [u32; 16] = [0x000000, 0xCC0000, 0x4E9A06, 0xC4A000, 0x3465A4, 0x75507B, 0x06989A, 0xD3D7CF, 0x555753, 0xEF2929, 0x8AE234, 0xFCE94F, 0x729FCF, 0xAD7FA8, 0x34E2E2, 0xEEEEEC];
const CGA: [u32; 16] = [0x000000, 0xAA0000, 0x00AA00, 0xAA5500, 0x0000AA, 0xAA00AA, 0x00AAAA, 0xAAAAAA, 0x555555, 0xFF5555, 0x55FF55, 0xFFFF55, 0x5555FF, 0xFF55FF, 0x55FFFF, 0xFFFFFF];

/// The last one is what the installer keeps when it takes Windows Terminal away.
const PATHS: [&str; 4] = [
    r"Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\settings.json",
    r"Packages\Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe\LocalState\settings.json",
    r"Microsoft\Windows Terminal\settings.json",
    r"ksuite\Windows Terminal settings.json",
];

/// What the settings of Windows Terminal come to here, if it has any.
pub fn windows_terminal() -> Option<Book> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default());
    let text = PATHS.iter().find_map(|path| std::fs::read_to_string(local.join(path)).ok())?;
    book(&Json::read(&text)?)
}

fn book(json: &Json) -> Option<Book> {
    let mut book = Book { schemes: json.list("schemes").iter().filter_map(scheme).collect(), ..Default::default() };
    let old = |name: &str, colours: [u32; 16]| Scheme { name: name.into(), back: 0, text: colours[7], cursor: colours[15], mark: 0x3A3D41, colours };
    book.schemes.extend([old("Tango Dark", TANGO), old("CGA", CGA)]);
    let profiles = json.get("profiles")?;
    let (nothing, list) = (Json::Map(Vec::new()), if let Json::List(_) = profiles { json.list("profiles") } else { profiles.list("list") });
    book.general = values(profiles.get("defaults").unwrap_or(&nothing));
    if json.yes("copyOnSelect") {
        book.general.insert("copy at once".into(), "yes".into());
    }
    for profile in list.iter().filter(|profile| profile.text("source") != Some("Windows.Terminal.Azure")) {
        let Some(name) = profile.text("name") else { continue };
        if profile.text("guid").is_some_and(|guid| Some(guid) == json.text("defaultProfile")) {
            book.general.insert("shell".into(), name.into());
        }
        let mut own = values(profile);
        for (theirs, ours) in [("commandline", "command"), ("startingDirectory", "folder")] {
            own.extend(profile.text(theirs).map(|value| (ours.to_string(), value.to_string())));
        }
        if profile.yes("hidden") {
            own.insert("hidden".into(), "yes".into());
        }
        if !own.is_empty() {
            book.shells.push((name.into(), own));
        }
    }
    // Only what is used, and what the user has made or fetched themselves.
    let used: Vec<String> = book.shells.iter().map(|(_, values)| values).chain([&book.general]).filter_map(|values| values.get("colours").cloned()).collect();
    book.schemes.retain(|scheme| used.contains(&scheme.name) || !["Tango Dark", "CGA"].contains(&scheme.name.as_str()));
    let known = schemes::known();
    book.schemes.retain(|scheme| known.iter().all(|known| known.name != scheme.name));
    Some(book)
}

fn scheme(json: &Json) -> Option<Scheme> {
    const NAMES: [&str; 16] = ["black", "red", "green", "yellow", "blue", "purple", "cyan", "white", "brightBlack", "brightRed", "brightGreen", "brightYellow", "brightBlue", "brightPurple", "brightCyan", "brightWhite"];
    debug_assert_eq!(NAMES.len(), COLOURS.len());
    let color = |name: &str| json.text(name).and_then(hex);
    let mut colours = [0; 16];
    for (place, name) in colours.iter_mut().zip(NAMES) {
        *place = color(name)?;
    }
    let (back, text) = (color("background")?, color("foreground")?);
    let mark = color("selectionBackground").filter(|mark| schemes::contrast(*mark, text) > 2.0);
    Some(Scheme { name: json.text("name")?.replace(['[', ']'], ""), back, text, cursor: color("cursorColor").unwrap_or(text), mark: mark.unwrap_or(schemes::mix(back, text, 0.25)), colours })
}

/// What a profile says about looks, in the words of this program.
fn values(json: &Json) -> Values {
    let mut out = Values::new();
    let mut set = |name: &str, value: String| _ = out.insert(name.to_string(), value);
    let pick = |value: Option<&str>, words: &[(&str, &str)]| words.iter().find(|(theirs, _)| Some(*theirs) == value).map(|(_, ours)| ours.to_string());
    // The scheme may have a name for light and one for dark mode.
    let colours = json.text("colorScheme").or_else(|| json.get("colorScheme")?.text("dark"));
    if let Some(name) = colours {
        let name = SAME.iter().find(|(theirs, _)| *theirs == name).map_or(name, |(_, ours)| ours);
        set("colours", name.replace(['[', ']'], ""));
    }
    let font = json.get("font");
    if let Some(face) = font.and_then(|font| font.text("face")).or(json.text("fontFace")) {
        set("font", face.split(',').next().unwrap_or(face).trim().into());
    }
    if let Some(size) = font.and_then(|font| font.number("size")).or(json.number("fontSize")) {
        set("size", size.to_string());
    }
    if let Some(solid) = json.number("opacity") {
        set("solid", solid.to_string());
    }
    if json.get("useAcrylic").is_some() {
        set("frosted", if json.yes("useAcrylic") { "yes" } else { "no" }.into());
    }
    if let Some(cursor) = pick(json.text("cursorShape"), &[("bar", "bar"), ("vintage", "underline"), ("underscore", "underline"), ("doubleUnderscore", "underline"), ("filledBox", "block"), ("emptyBox", "box")]) {
        set("cursor", cursor);
    }
    if let Some(bar) = pick(json.text("scrollbarState"), &[("hidden", "never"), ("visible", "when needed"), ("always", "always")]) {
        set("scroll bar", bar);
    }
    if let Some(bold) = json.text("intenseTextStyle") {
        set("bold is brighter", if ["bright", "all"].contains(&bold) { "yes" } else { "no" }.into());
        set("bold letters", if ["bold", "all"].contains(&bold) { "yes" } else { "no" }.into());
    }
    if let Some(edge) = json.text("padding").and_then(|padding| padding.split(',').next()?.trim().parse::<f32>().ok()).or(json.number("padding").map(|edge| edge as f32)) {
        set("edge", edge.to_string());
    }
    if let Some(picture) = json.text("backgroundImage").filter(|picture| !picture.is_empty()) {
        let is_wallpaper = picture == "desktopWallpaper";
        set("behind", if is_wallpaper { "wallpaper" } else { "picture" }.into());
        if !is_wallpaper {
            set("picture", crate::shells::expand(picture));
        }
        set("strength", format!("{:.0}", json.number("backgroundImageOpacity").unwrap_or(1.0) * 100.0));
        if let Some(fit) = pick(json.text("backgroundImageStretchMode"), &[("fill", "stretch"), ("none", "real size"), ("uniform", "whole"), ("uniformToFill", "fill")]) {
            set("fit", fit);
        }
    }
    if json.yes("experimental.retroTerminalEffect") {
        [("screen lines", "45"), ("glow", "50")].iter().for_each(|(name, value)| set(name, value.to_string()));
    }
    if let Some(history) = json.number("historySize") {
        set("history", history.to_string());
    }
    for (theirs, ours) in [("foreground", "letters"), ("background", "background"), ("cursorColor", "cursor colour"), ("selectionBackground", "selection")] {
        if let Some(color) = json.text(theirs).and_then(hex) {
            set(ours, format!("{color:06X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_comes_along() {
        let text = r##"{ "copyOnSelect": true, "defaultProfile": "{2}", "profiles": { "defaults": { "colorScheme": "CGA", "cursorShape": "vintage", "font": { "face": "0xProto Nerd Font", "size": 10 }, "opacity": 80, "scrollbarState": "hidden", "useAcrylic": false },
            "list": [ { "guid": "{1}", "name": "Cloud", "source": "Windows.Terminal.Azure" }, { "guid": "{2}", "name": "Mine", "commandline": "x.exe", "colorScheme": "Odd", "useAcrylic": true, "hidden": false, "backgroundImage": "desktopWallpaper", "backgroundImageOpacity": 0.4 }, { "name": "Off", "hidden": true, } ] },
            "schemes": [ { "name": "Odd", "background": "#101112", "foreground": "#eeeeee", "black": "#000000", "red": "#110000", "green": "#001100", "yellow": "#111100", "blue": "#000011", "purple": "#110011", "cyan": "#001111", "white": "#aaaaaa", "brightBlack": "#222222", "brightRed": "#330000", "brightGreen": "#003300", "brightYellow": "#333300", "brightBlue": "#000033", "brightPurple": "#330033", "brightCyan": "#003333", "brightWhite": "#ffffff" }, { "name": "half", "red": "#123456" } ] }"##;
        let book = book(&Json::read(text).unwrap()).unwrap();
        let (all, mine) = (book.look(""), book.look("Mine"));
        assert_eq!((all.kind.family.as_str(), all.solid, all.cursor, all.bar, all.frosted, all.copy_at_once), ("0xProto Nerd Font", 0.8, "underline", "never", false, true));
        assert_eq!((mine.scheme.back, mine.scheme.colours[5], mine.frosted, mine.solid), (0x101112, 0x110011, true, 0.8));
        assert_eq!((book.value("", "shell"), book.value("Mine", "command"), book.value("Mine", "strength"), book.value("Off", "hidden")), ("Mine", "x.exe", "40", "yes"));
        assert_eq!(book.schemes.iter().map(|scheme| scheme.name.as_str()).collect::<Vec<_>>(), ["Odd", "CGA"]);
        assert_eq!(all.scheme.colours[1], 0xAA0000);
    }

    #[test]
    #[ignore]
    fn show_what_is_here() {
        println!("{}", windows_terminal().map(|book| book.text()).unwrap_or_default());
    }
}
