//! Programs that start when somebody signs in, and whether they are switched on.

use super::{apps, hypr, ini, places};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub command: String,
    pub on: bool,
    /// The file that it is called by, in whichever folder.
    file: String,
    /// The one that everybody has, if it does not only belong to this user.
    given: Option<PathBuf>,
}

fn own() -> PathBuf {
    places::config().join("autostart")
}

fn given() -> Vec<PathBuf> {
    let all = std::env::var("XDG_CONFIG_DIRS").ok().filter(|all| !all.is_empty()).unwrap_or_else(|| "/etc/xdg".into());
    all.split(':').map(|folder| Path::new(folder).join("autostart")).collect()
}

const PART: &str = "Desktop Entry";
/// Two ways to say that something does not start.
const HIDDEN: &str = "Hidden";
const ENABLED: &str = "X-GNOME-Autostart-enabled";

pub fn entries() -> Vec<Entry> {
    in_folders(&own(), &given())
}

fn in_folders(own: &Path, given: &[PathBuf]) -> Vec<Entry> {
    let mut found = Vec::<Entry>::new();
    for (folder, is_own) in [(own, true)].into_iter().chain(given.iter().map(|folder| (folder.as_path(), false))) {
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let (path, name) = (file.path(), file.file_name().to_string_lossy().into_owned());
            if !name.ends_with(".desktop") {
                continue;
            }
            if let Some(known) = found.iter_mut().find(|known| known.file == name) {
                known.given = known.given.take().or(Some(path).filter(|_| !is_own));
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let Some(entry) = read(&text, name, (!is_own).then_some(path)) else { continue };
            found.push(entry);
        }
    }
    found.sort_by_key(|entry| (!entry.on, entry.name.to_lowercase()));
    found
}

fn read(text: &str, file: String, given: Option<PathBuf>) -> Option<Entry> {
    let parts = ini::parts(text);
    let about = parts.get(PART)?;
    let is_there = about.get("TryExec").is_none_or(|program| apps::find(program).is_some());
    if !is_there || !apps::is_for_here(about) {
        return None;
    }
    let name = about.get("Name").map_or(file.trim_end_matches(".desktop"), |name| name).to_string();
    let on = about.get(HIDDEN) != Some(&"true") && about.get(ENABLED) != Some(&"false");
    Some(Entry { name, command: about.get("Exec").unwrap_or(&"").to_string(), on, file, given })
}

/// Whether this very program starts by itself.
pub fn starts(program: &str) -> bool {
    entries().iter().any(|entry| entry.on && entry.command.starts_with(program))
}

/// Switches something on or off for this user alone.
pub fn set(entry: &Entry, on: bool) -> bool {
    set_in(&own(), entry, on)
}

fn set_in(folder: &Path, entry: &Entry, on: bool) -> bool {
    let path = folder.join(&entry.file);
    let Ok(text) = std::fs::read_to_string(&path).or_else(|_| std::fs::read_to_string(entry.given.as_ref().unwrap_or(&path))) else { return false };
    let text = ini::with(&ini::with(&text, PART, ENABLED, None), PART, HIDDEN, if on { None } else { Some("true") });
    // A copy that says nothing of its own would only hide later changes to the one for everybody.
    let same = |given: &PathBuf| std::fs::read_to_string(given).is_ok_and(|given| ini::parts(&given) == ini::parts(&text));
    if on && entry.given.as_ref().is_some_and(same) {
        return std::fs::remove_file(path).is_ok();
    }
    std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&path, text)).is_ok()
}

/// Has a program start from now on, or takes it out again.
pub fn add(id: &str, name: &str, command: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(own())?;
    std::fs::write(own().join(format!("{id}.desktop")), format!("[{PART}]\nType=Application\nName={name}\nExec={command}\n"))
}

pub fn remove(id: &str) {
    let _ = std::fs::remove_file(own().join(format!("{id}.desktop")));
}

/// As the bar is called everywhere.
const BAR: &str = "ksuite-kshell";
/// How the settings of Hyprland say that, those since 0.55 and those before.
const LINES: [&str; 2] = [r#"hl.on("hyprland.start", function () hl.exec_cmd("ksuite-kshell") end)"#, "exec-once = ksuite-kshell"];

/// Whether the bar starts with the desktop. Hyprland has no folder for that, only its settings.
pub fn has_bar(bar: &str) -> bool {
    if !hypr::is_here() {
        return starts(bar);
    }
    starts_bar(&hypr::settings().and_then(|file| std::fs::read_to_string(file).ok()).unwrap_or_default())
}

/// Has the bar start with the desktop, or no longer. Says what somebody has to do by hand if that cannot be.
pub fn set_bar(bar: &str, on: bool) -> Result<(), String> {
    let cannot = |_| "That could not be written down.".to_string();
    if !hypr::is_here() {
        if on {
            return add(BAR, "K Suite", bar).map_err(cannot);
        }
        remove(BAR);
        return Ok(());
    }
    let file = hypr::settings().ok_or("Hyprland has no settings of your own yet.")?;
    let text = std::fs::read_to_string(&file).map_err(cannot)?;
    let is_new = file.extension().is_some_and(|ending| ending == "lua");
    let new = with_bar(&text, LINES[!is_new as usize], on);
    if starts_bar(&new) != on {
        return Err(format!("You have written that into {} yourself. Take {BAR} out there.", file.display()));
    }
    std::fs::write(file, new).map_err(cannot)
}

fn starts_bar(settings: &str) -> bool {
    let is_note = |line: &str| line.starts_with("--") || line.starts_with('#');
    settings.lines().map(str::trim).filter(|line| !is_note(line)).any(|line| line.contains(BAR) && !line.contains(&format!("{BAR} --")))
}

fn with_bar(settings: &str, line: &str, on: bool) -> String {
    if !on {
        return settings.split_inclusive('\n').filter(|own| own.trim() != line).collect();
    }
    if starts_bar(settings) {
        return settings.into();
    }
    // Nothing may follow a `return`.
    if settings.lines().any(|own| own.starts_with("return")) {
        return format!("{line}\n{settings}");
    }
    let end = if settings.is_empty() || settings.ends_with('\n') { "" } else { "\n" };
    format!("{settings}{end}{line}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_goes_into_the_settings_of_hyprland_and_out_again() {
        let [new, old] = LINES;
        for (settings, line) in [("hl.config({})", new), ("", new), ("monitor = ,preferred,auto,1\n", old)] {
            let with = with_bar(settings, line, true);
            assert!(!starts_bar(settings) && starts_bar(&with) && with_bar(&with, line, true) == with, "{settings}");
            assert_eq!(with_bar(&with, line, false).trim_end(), settings.trim_end());
        }
        assert_eq!(with_bar("local a = 1\nreturn a\n", new, true), format!("{new}\nlocal a = 1\nreturn a\n"));
        let own = "hl.on(\"hyprland.start\", function ()\n  hl.exec_cmd(\"ksuite-kshell\")\nend)\n";
        assert!(starts_bar(own) && with_bar(own, new, false) == own, "what somebody wrote is left alone");
        assert!(!starts_bar("-- ksuite-kshell\nbind = ALT, S, exec, ksuite-kshell --toggle\n# exec-once = ksuite-kshell\n"));
    }

    #[test]
    fn what_starts_is_switched_for_one_user() {
        let home = std::env::temp_dir().join(format!("kit startup {}", std::process::id()));
        let (own, given) = (home.join("own"), home.join("given"));
        std::fs::create_dir_all(&given).unwrap();
        std::fs::write(given.join("a.desktop"), "[Desktop Entry]\nName=A\nExec=a --start\n").unwrap();
        std::fs::write(given.join("b.desktop"), "[Desktop Entry]\nName=B\nExec=b\nOnlyShowIn=NoSuchDesktop;\n").unwrap();
        let read = || in_folders(&own, std::slice::from_ref(&given));
        let first = read();
        assert_eq!((first.len(), first[0].name.as_str(), first[0].on), (1, "A", true));
        assert!(set_in(&own, &first[0], false) && !read()[0].on && own.join("a.desktop").exists());
        assert!(set_in(&own, &read()[0], true) && read()[0].on && !own.join("a.desktop").exists());
        std::fs::write(own.join("c.desktop"), "[Desktop Entry]\nName=C\nExec=c\nX-GNOME-Autostart-enabled=false\n").unwrap();
        let mine = read().into_iter().find(|entry| entry.name == "C").unwrap();
        assert!(!mine.on && set_in(&own, &mine, true) && own.join("c.desktop").exists() && read().iter().all(|entry| entry.on));
        std::fs::remove_dir_all(&home).unwrap();
    }
}
