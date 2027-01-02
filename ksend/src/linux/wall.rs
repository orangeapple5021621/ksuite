//! Whether a firewall is in the way: ufw, as Mint and Ubuntu have it, or firewalld.

use super::DOOR;
use kit::apps;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Only root can read what ufw lets in, so it is noted here once it was told to.
fn note() -> PathBuf {
    kit::settings::folder().join("send door.txt")
}

fn has_ufw() -> bool {
    std::fs::read_to_string("/etc/ufw/ufw.conf").is_ok_and(|text| text.lines().any(|line| line.trim().eq_ignore_ascii_case("ENABLED=yes"))) && ufw().is_some()
}

fn ufw() -> Option<PathBuf> {
    apps::find("ufw").or_else(|| Some(PathBuf::from("/usr/sbin/ufw")).filter(|path| path.exists()))
}

fn door() -> String {
    format!("{DOOR}/tcp")
}

pub fn is_open() -> bool {
    if has_ufw() {
        return std::fs::read_to_string(note()).is_ok_and(|text| text.trim() == door());
    }
    let asked = apps::find("firewall-cmd").and_then(|wall| Command::new(wall).arg(format!("--query-port={}", door())).stdin(Stdio::null()).output().ok());
    asked.is_none_or(|said| said.stdout.trim_ascii() != b"no")
}

/// Has it let the phone in at this one door. The desktop asks for the password.
pub fn open() -> bool {
    let run = |command: &mut Command| command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|how| how.success());
    match ufw().filter(|_| has_ufw()) {
        Some(ufw) => run(Command::new("pkexec").arg(ufw).args(["allow", &door(), "comment", "Quick Send"])) && std::fs::write(note(), door()).is_ok(),
        // Until the PC starts anew, as that is how long it takes at most to send something.
        None => run(Command::new("firewall-cmd").arg(format!("--add-port={}", door()))),
    }
}
