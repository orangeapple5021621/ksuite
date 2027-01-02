//! The only part that runs with the rights of the whole computer. It does what is listed here and nothing else, and the
//! names it is given cannot be anything but names.

use super::flatpak::{ADDRESS, FLATHUB};
use super::pacman;
use super::tool::Tool;
use rustix::process::{kill_process, Pid, Signal};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

/// The first word for it. The description of the right to do this names it as well.
pub const WORD: &str = "--as-root";
/// For this nobody has to be asked, as it only brings the newest lists.
pub const LOOK: &str = "--look-as-root";
/// What it says before every step.
pub const STEP: &str = "ksuite step: ";
/// Nothing has changed yet, so it can still be stopped.
pub const LOADS: &str = "load";
pub const WORKS: &str = "work";

const APT: &[&str] = &["apt-get", "-y", "-q", "-o", "Dpkg::Options::=--force-confdef", "-o", "Dpkg::Options::=--force-confold", "-o", "DPkg::Lock::Timeout=60", "-o", "APT::Status-Fd=1", "-o", "APT::Keep-Downloaded-Packages=false"];
const PACMAN: &[&str] = &["pacman", "--noconfirm", "--noprogressbar"];

/// Whether the desktop knows that newer lists are for everybody.
pub fn may_look() -> bool {
    std::fs::read_to_string("/usr/share/polkit-1/actions/ksuite.get.policy").is_ok_and(|rules| std::env::current_exe().is_ok_and(|own| rules.contains(&format!(">{}<", own.display()))))
}

/// A command, and whether it may be stopped.
type Step = (Vec<String>, bool);

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric()) && text.len() < 200 && text.bytes().all(|c| c.is_ascii_alphanumeric() || b"+-._@".contains(&c))
}

fn is_package(path: &str) -> bool {
    let is_kind = [".deb", ".pkg.tar.zst", ".pkg.tar.xz", ".pkg.tar.gz"].iter().any(|ending| path.ends_with(ending));
    path.starts_with('/') && is_kind && Path::new(path).is_file()
}

/// `is_between` says that the lists are newer than the system, as after an update that was stopped. On Arch something new
/// would then be made for libraries that are not there yet, so the rest has to come as well.
fn steps(tool: Tool, words: &[&str], is_between: bool) -> Option<Vec<Step>> {
    let with = |start: &[&str], rest: &[&str]| start.iter().chain(rest).map(|word| word.to_string()).collect::<Vec<_>>();
    let apt = |rest: &[&str]| (with(APT, rest), false);
    let pacman = |rest: &[&str]| (with(PACMAN, rest), false);
    let load = |(words, _): Step| (words, true);
    let mend = || (with(&["dpkg", "--force-confdef", "--force-confold", "--configure", "-a"], &[]), false);
    Some(match (tool, words) {
        (Tool::Apt, ["look"]) => vec![load(apt(&["update"]))],
        (Tool::Apt, ["get", name]) if is_name(name) => vec![mend(), load(apt(&["install", "-d", "--", name])), apt(&["install", "--", name])],
        (Tool::Apt, ["file", path]) if is_package(path) => vec![mend(), load(apt(&["install", "-d", "--", path])), apt(&["install", "--", path])],
        (Tool::Apt, ["remove", name]) if is_name(name) => vec![mend(), apt(&["remove", "--", name])],
        (Tool::Apt, ["renew"]) => vec![mend(), load(apt(&["dist-upgrade", "-d"])), apt(&["dist-upgrade"])],
        (Tool::Pacman, ["get", name]) if is_name(name) && is_between => vec![load(pacman(&["-Suw", "--", name])), pacman(&["-Su", "--", name])],
        (Tool::Pacman, ["get", name]) if is_name(name) => vec![load(pacman(&["-Sw", "--", name])), pacman(&["-S", "--", name])],
        (Tool::Pacman, ["file", path]) if is_package(path) => vec![pacman(&["-U", "--", path])],
        (Tool::Pacman, ["remove", name]) if is_name(name) => vec![pacman(&["-Rs", "--", name])],
        (Tool::Pacman, ["renew"]) => vec![load(pacman(&["-Syuw"])), pacman(&["-Su"])],
        (tool, ["flathub"]) => {
            let mut all = steps(tool, &["get", "flatpak"], is_between)?;
            all.push((with(&["flatpak", "remote-add", "--system", "--if-not-exists", FLATHUB, ADDRESS], &[]), false));
            all.push((with(&["flatpak", "update", "--system", "--appstream", "--noninteractive"], &[]), true));
            all
        }
        _ => return None,
    })
}

/// What is running, if it may be stopped.
type Running = Arc<Mutex<Option<Pid>>>;

pub fn run(words: &[&str]) -> i32 {
    let Some(steps) = Tool::here().and_then(|tool| steps(tool, words, tool == Tool::Pacman && pacman::is_between())) else {
        eprintln!("error: this is not something that Get does");
        return 2;
    };
    let running = Running::default();
    let (stopped, watched) = (Arc::new(Mutex::new(false)), running.clone());
    let heard = stopped.clone();
    // The window wants it to stop when it closes the other end, also when it is gone.
    std::thread::spawn(move || {
        let _ = std::io::stdin().read(&mut [0]);
        *heard.lock().unwrap_or_else(PoisonError::into_inner) = true;
        if let Some(pid) = *watched.lock().unwrap_or_else(PoisonError::into_inner) {
            let _ = kill_process(pid, Signal::TERM);
        }
    });
    for (words, may_stop) in steps {
        if *stopped.lock().unwrap_or_else(PoisonError::into_inner) {
            return 1;
        }
        say(&format!("{STEP}{}", if may_stop { LOADS } else { WORKS }));
        match go(&words, may_stop.then_some(&running)) {
            Ok(0) => {}
            Ok(answer) => return answer,
            Err(error) => {
                say(&format!("error: {}: {error}", words[0]));
                return 1;
            }
        }
    }
    0
}

/// Whether anybody still listens does not matter: what has begun is brought to its end.
fn say(line: &str) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

fn go(words: &[String], running: Option<&Running>) -> std::io::Result<i32> {
    let (said, says) = std::io::pipe()?;
    let mut command = Command::new(&words[0]);
    command.args(&words[1..]).env_clear().current_dir("/").stdin(Stdio::null()).stdout(says.try_clone()?).stderr(says);
    command.envs([("PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"), ("HOME", "/root"), ("LC_ALL", "C.UTF-8"), ("DEBIAN_FRONTEND", "noninteractive"), ("NEEDRESTART_MODE", "l")]);
    let mut child: Child = command.spawn()?;
    // Its ends of the pipe have to be gone here, or it would never be over.
    drop(command);
    if let Some(running) = running {
        *running.lock().unwrap_or_else(PoisonError::into_inner) = Some(Pid::from_child(&child));
    }
    BufReader::new(said).split(b'\n').map_while(Result::ok).for_each(|line| say(&String::from_utf8_lossy(&line)));
    if let Some(running) = running {
        running.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
    Ok(child.wait()?.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_listed_is_done() {
        let count = |tool, words: &[&str]| steps(tool, words, false).map(|all| all.len());
        assert_eq!((count(Tool::Apt, &["get", "libstdc++6"]), count(Tool::Pacman, &["get", "gtk-2.0"]), count(Tool::Apt, &["renew"])), (Some(3), Some(2), Some(3)));
        for words in [&["get", "-o"][..], &["get", "a b"], &["get", "../x"], &["get", ""], &["get"], &["get", "a", "b"], &["file", "x.deb"], &["file", "/etc/passwd"], &["file", "/nothing.deb"], &["remove", "--all"], &["sh"], &[]] {
            assert_eq!((count(Tool::Apt, words), count(Tool::Pacman, words)), (None, None), "{words:?}");
        }
    }

    #[test]
    fn only_loading_can_be_stopped() {
        for tool in [Tool::Apt, Tool::Pacman] {
            for words in [&["get", "a"][..], &["renew"], &["remove", "a"], &["flathub"]] {
                for (words, may_stop) in steps(tool, words, true).unwrap() {
                    let is_harmless = words.iter().any(|word| ["-d", "-Sw", "-Suw", "-Syuw", "--appstream"].contains(&word.as_str()));
                    assert_eq!(may_stop, is_harmless, "{words:?}");
                }
            }
        }
    }
}
