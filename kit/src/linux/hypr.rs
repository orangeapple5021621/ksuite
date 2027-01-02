//! What Hyprland tells and does when it is asked.
//! https://wiki.hypr.land/0.56.0/IPC/

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// It waits for whoever has a line open, so nobody may keep one for long.
const PATIENCE: Duration = Duration::from_secs(1);

fn line(name: &str) -> Option<PathBuf> {
    let (run, own) = (std::env::var_os("XDG_RUNTIME_DIR")?, std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?);
    Some(PathBuf::from(run).join("hypr").join(own).join(name))
}

pub fn is_here() -> bool {
    line(".socket.sock").is_some_and(|path| path.exists())
}

/// The file with its settings. It takes the new kind before the old one, where it still knows that.
pub fn settings() -> Option<PathBuf> {
    let folder = super::places::config().join("hypr");
    ["hyprland.lua", "hyprland.conf"].map(|name| folder.join(name)).into_iter().find(|file| file.is_file())
}

/// Asks what `hyprctl` can be asked, such as `monitors`.
pub fn ask(what: &str) -> Option<String> {
    say(&format!("/{what}"))
}

/// The same, with the answer as JSON.
pub fn ask_for_json(what: &str) -> Option<String> {
    say(&format!("j/{what}"))
}

fn say(what: &str) -> Option<String> {
    let mut stream = UnixStream::connect(line(".socket.sock")?).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    stream.write_all(what.as_bytes()).ok()?;
    let mut answer = Vec::new();
    let heard = stream.read_to_end(&mut answer);
    (heard.is_ok() || !answer.is_empty()).then(|| String::from_utf8_lossy(&answer).into_owned())
}

/// Sets something up until its settings are read again: in the language of its settings since 0.55, and else in the first
/// that it takes of the earlier ones, each of which is a name and a value.
pub fn set_up(new: &str, earlier: &[(&str, &str)]) -> bool {
    let is_done = |answer: Option<String>| answer.is_some_and(|answer| answer.trim() == "ok");
    is_done(ask(&format!("eval {new}"))) || earlier.iter().any(|(name, value)| is_done(ask(&format!("keyword {name} {value}"))))
}

/// Calls `with` whenever one of these `events` has happened, and returns once Hyprland is gone.
pub fn follow(events: &[&str], mut with: impl FnMut()) {
    let Some(stream) = line(".socket2.sock").and_then(|path| UnixStream::connect(path).ok()) else { return };
    let is_one = |line: &Vec<u8>| events.iter().any(|event| line.strip_prefix(event.as_bytes()).is_some_and(|rest| rest.starts_with(b">>")));
    BufReader::new(stream).split(b'\n').map_while(Result::ok).filter(is_one).for_each(|_| with());
}

/// A workspace.
#[derive(Clone, Debug, PartialEq)]
pub struct Space {
    name: String,
    screen: String,
    is_shown: bool,
    /// What Hyprland finds it by.
    address: String,
}

impl Space {
    /// What may change about them.
    pub const EVENTS: [&str; 7] = ["workspace", "focusedmon", "createworkspace", "destroyworkspace", "moveworkspace", "renameworkspace", "monitorremoved"];

    /// All but the hidden ones, those with a number first.
    pub fn all() -> Vec<Self> {
        Self::in_answers(&ask("workspaces").unwrap_or_default(), &ask("monitors").unwrap_or_default())
    }

    /// Each has a line such as `workspace ID 2 (2) on monitor DP-1:`, since 0.57 without the `ID`. Those with a name have
    /// a number below zero in earlier versions.
    fn in_answers(spaces: &str, monitors: &str) -> Vec<Self> {
        let shown: Vec<&str> = monitors.lines().filter_map(|line| line.trim().strip_prefix("active workspace: ")).collect();
        let mut all: Vec<Self> = spaces.lines().filter_map(|line| {
            let line = line.strip_prefix("workspace ")?;
            let (space, screen) = line.strip_prefix("ID ").unwrap_or(line).strip_suffix(':')?.rsplit_once(" on monitor ")?;
            let (address, name) = space.strip_suffix(')')?.split_once(" (")?;
            let address = if address.starts_with('-') { format!("name:{name}") } else { address.to_string() };
            (!name.starts_with("special")).then(|| Self { name: name.into(), screen: screen.into(), is_shown: shown.contains(&space), address })
        }).collect();
        all.sort_by_key(|space| (space.address.parse().unwrap_or(u32::MAX), space.name.clone()));
        all
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether its screen shows it now.
    pub fn is_shown(&self) -> bool {
        self.is_shown
    }

    pub fn is_on(&self, screen: &str) -> bool {
        self.screen == screen
    }

    /// Goes there.
    pub fn show(&self) {
        let new = format!(r#"hl.dsp.focus({{ workspace = "{}" }})"#, self.address.replace('\\', r"\\").replace('"', r#"\""#));
        let _ = [new, format!("workspace {}", self.address)].iter().any(|words| ask(&format!("dispatch {words}")).is_some_and(|answer| answer.starts_with("ok")));
    }
}

/// The name of the screen that is in use.
pub fn screen() -> Option<String> {
    screen_in(&ask("monitors")?)
}

fn screen_in(all: &str) -> Option<String> {
    let mut name = None;
    for line in all.lines() {
        if let Some(rest) = line.strip_prefix("Monitor ") {
            name = rest.split(" (ID").next();
        } else if line.trim() == "focused: yes" {
            return name.map(str::to_string);
        }
    }
    None
}

/// Ends the session.
pub fn leave() -> bool {
    ["hl.dsp.exit()", "exit"].iter().any(|words| ask(&format!("dispatch {words}")).is_some_and(|answer| answer.starts_with("ok")))
}

/// Whether one of these keys already does something, apart from what is described as `but`. `with` is the sum of the
/// other keys that are held, if that matters.
pub fn has_bind(keys: &[&str], with: Option<&str>, but: &str) -> bool {
    ask("binds").is_some_and(|all| has_bind_in(&all, keys, with, but))
}

fn has_bind_in(all: &str, keys: &[&str], with: Option<&str>, but: &str) -> bool {
    all.split("\n\n").any(|bind| {
        let says = |name: &str| bind.lines().find_map(|line| line.trim().strip_prefix(name)).map(str::trim).unwrap_or_default();
        keys.contains(&&*says("key:").to_lowercase()) && with.is_none_or(|with| says("modmask:") == with) && says("description:") != but
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspaces_of_old_and_new_versions_are_understood() {
        let monitors = "Monitor DP-1 (ID 0):\n\tactive workspace: 2 (2)\n\tspecial workspace: 0 ()\n\nMonitor eDP-1 (ID 1):\n\tactive workspace: -1337 (web work)\n";
        let spaces = "workspace ID 10 (10) on monitor DP-1:\n\tmonitorID: 0\n\twindows: 2\n\nworkspace ID -1337 (web work) on monitor eDP-1:\n\twindows: 0\n\nworkspace ID 2 (2) on monitor DP-1:\n\nworkspace ID -98 (special:magic) on monitor DP-1:\n";
        let found = |spaces: &str, monitors: &str| Space::in_answers(spaces, monitors).into_iter().map(|one| (one.address, one.name, one.screen, one.is_shown)).collect::<Vec<_>>();
        let space = |address: &str, name: &str, screen: &str, is_shown| (address.to_string(), name.to_string(), screen.to_string(), is_shown);
        let all = [space("2", "2", "DP-1", true), space("10", "10", "DP-1", false), space("name:web work", "web work", "eDP-1", true)];
        assert_eq!(found(spaces, monitors), all);
        let (spaces, monitors) = (spaces.replace("workspace ID -98 (special", "workspace special:magic (special").replace("ID -1337", "name:web work").replace("ID ", ""), monitors.replace("-1337", "name:web work"));
        assert_eq!(found(&spaces, &monitors), all);
        assert!(found("unknown request", "").is_empty());
    }

    #[test]
    fn answers_are_understood() {
        let all = "Monitor DP-1 (ID 0):\n\t2560x1440@144.00 at 0x0\n\tscale: 1.00\n\tfocused: no\n\nMonitor HDMI-A-1 (ID 1):\n\t1920x1080@60.00 at 2560x0\n\tfocused: yes\n";
        assert_eq!(screen_in(all).as_deref(), Some("HDMI-A-1"));
        assert_eq!(screen_in("unknown request"), None);
        let binds = "bind\n\tmodmask: 64\n\tkey: Q\n\tdescription: \n\tdispatcher: exec\n\targ: kitty\n\nbindr\n\tmodmask: 64\n\tkey: SUPER_L\n\tdescription: Menu\n\tdispatcher: __lua\n\targ: 12\n\n";
        let has = |with, but| has_bind_in(binds, &["super_l", "super_r"], with, but);
        assert!(has(None, "Start") && has(Some("64"), "Start") && !has(Some("0"), "Start") && !has(None, "Menu"));
        assert!(!has_bind_in(binds, &["print"], None, "Start"));
    }
}
