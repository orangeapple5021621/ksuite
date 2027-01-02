//! What is known about programs on every system: which ones somebody pinned, how often they were opened, and how well
//! they fit what is typed.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

/// Stored icon size; big enough for a fully magnified icon.
pub const ICON: usize = 96;

/// Stands before the name of an item of the Control Panel.
pub const ITEM: &str = "item:";
/// Stands before the name of a single setting.
pub const ROW: &str = "row:";
/// Stands before a page that only the suite has.
pub const PAGE: &str = "page:";

#[derive(Clone, Debug)]
pub struct App {
    pub name: String,
    pub path: String,
    pub runs: u32,
}

pub fn file(name: &str) -> PathBuf {
    kit::settings::folder().join(name)
}

/// Pinned apps as (path, name). The name finds the app again when an update moves it.
pub fn pins() -> Vec<(String, String)> {
    let text = fs::read_to_string(file("pins.txt")).unwrap_or_default();
    let split = |line: &str| line.split_once('\t').map_or((line.into(), String::new()), |(p, n)| (p.into(), n.into()));
    text.lines().filter(|l| !l.trim().is_empty()).map(split).collect()
}

pub fn save_pins<'a>(pins: impl Iterator<Item = &'a App>) {
    let lines: Vec<String> = pins.map(|app| format!("{}\t{}", app.path, app.name)).collect();
    let _ = fs::write(file("pins.txt"), lines.join("\n"));
}

/// Launches made through this menu, stored as `count path` lines.
pub fn own_runs() -> HashMap<String, u32> {
    let text = fs::read_to_string(file("runs.txt")).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once(' ')).filter_map(|(n, path)| Some((path.to_string(), n.parse().ok()?))).collect()
}

pub fn count_run(path: &str) {
    let mut runs = own_runs();
    *runs.entry(path.to_string()).or_default() += 1;
    let lines: Vec<String> = runs.iter().map(|(path, n)| format!("{n} {path}")).collect();
    let _ = fs::write(file("runs.txt"), lines.join("\n"));
}

pub fn score(query: &str, app: &App) -> Option<i32> {
    if query.is_empty() {
        return None;
    }
    let name = app.name.to_lowercase();
    let words = || name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let initials: String = words().filter_map(|w| w.chars().next()).collect();
    let quality = if name == query {
        1000
    } else if name.starts_with(query) {
        800
    } else if words().any(|w| w.starts_with(query)) || name.contains(&format!(" {query}")) {
        600
    } else if query.len() > 1 && initials.starts_with(query) {
        500
    } else if query.len() > 2 && (name.contains(query) || program(&app.path).starts_with(query)) {
        300
    } else {
        return None;
    };
    // Turning the PC off by accident is worse than typing two more letters.
    if app.path.starts_with("power:") {
        return (query.len() >= 4 || name == query).then_some(quality - 150);
    }
    let habit = (app.runs.min(200) as f32).sqrt() as i32 * 12;
    let page = match () {
        _ if app.path.starts_with(ROW) => 160,
        _ if ["ms-settings:", ITEM, PAGE].iter().any(|kind| app.path.starts_with(kind)) => 120,
        _ => 0,
    };
    Some(quality + habit - page - name.len() as i32)
}

/// The name of a program's file, which some people know better than the name it goes by.
fn program(path: &str) -> String {
    let file = path.rsplit_once(std::path::MAIN_SEPARATOR).map_or("", |(_, file)| file);
    file.to_lowercase().strip_suffix(".exe").unwrap_or_default().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best(apps: &[(&str, &str, u32)], query: &str) -> Option<String> {
        let all = apps.iter().map(|(name, path, runs)| App { name: name.to_string(), path: path.to_string(), runs: *runs });
        all.filter_map(|app| Some((score(&query.trim().to_lowercase(), &app)?, app.name))).max_by_key(|(score, _)| *score).map(|(_, name)| name)
    }

    #[test]
    fn finds_what_people_type() {
        let l = [
            ("Discord Canary", "a", 3),
            ("Discord", "b", 18),
            ("Visual Studio Code", "c", 0),
            ("Visual Studio Installer", "d", 0),
            ("Task Manager", "e", 27),
            ("Task Scheduler", "f", 0),
            ("Restart", "power:restart", 0),
            ("Resource Monitor", "g", 0),
        ];
        assert_eq!(best(&l, "dis").unwrap(), "Discord");
        assert_eq!(best(&l, "vsc").unwrap(), "Visual Studio Code");
        assert_eq!(best(&l, "studio c").unwrap(), "Visual Studio Code");
        assert_eq!(best(&l, "task").unwrap(), "Task Manager");
        assert_eq!(best(&l, "res").unwrap(), "Resource Monitor");
        assert_eq!(best(&l, "restart").unwrap(), "Restart");
        assert_eq!(best(&l, "zzz"), None);
        assert_eq!(best(&l, " "), None);
    }
}
