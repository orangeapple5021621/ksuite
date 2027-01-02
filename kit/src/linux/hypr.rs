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

/// Calls `with` whenever the settings have been read again, and returns once Hyprland is gone.
pub fn follow(mut with: impl FnMut()) {
    let Some(stream) = line(".socket2.sock").and_then(|path| UnixStream::connect(path).ok()) else { return };
    BufReader::new(stream).split(b'\n').map_while(Result::ok).filter(|event| event.starts_with(b"configreloaded>>")).for_each(|_| with());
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
