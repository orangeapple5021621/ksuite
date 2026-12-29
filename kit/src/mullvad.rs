//! Mullvad VPN through its own small command line program.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
#[repr(u8)]
pub enum Tunnel {
    /// Mullvad is not installed, or does not answer yet.
    #[default]
    Unknown,
    Off,
    /// Connecting or disconnecting.
    Moving,
    On,
    /// Mullvad holds back all traffic, because it could not connect or is told to.
    Blocked,
}

fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_default()).join("Mullvad VPN")
}

pub fn is_installed() -> bool {
    folder().exists()
}

/// Mullvad's own window.
pub fn app() -> PathBuf {
    folder().join("Mullvad VPN.exe")
}

pub fn state() -> Tunnel {
    ask(&["status", "-j"]).map_or(Tunnel::Unknown, |answer| read(&answer))
}

/// Connects or disconnects. Returns before the tunnel has settled.
pub fn connect(on: bool) {
    let _ = ask(&[if on { "connect" } else { "disconnect" }]);
}

fn ask(arguments: &[&str]) -> Option<String> {
    let program = folder().join("resources\\mullvad.exe");
    let answer = Command::new(program).args(arguments).creation_flags(CREATE_NO_WINDOW.0).output().ok()?;
    answer.status.success().then(|| String::from_utf8_lossy(&answer.stdout).into_owned())
}

fn read(answer: &str) -> Tunnel {
    let state = answer.split_once("\"state\":\"").and_then(|(_, rest)| rest.split('"').next());
    match state {
        Some("connected") => Tunnel::On,
        Some("connecting" | "disconnecting") => Tunnel::Moving,
        Some("disconnected") if answer.contains("\"locked_down\":true") => Tunnel::Blocked,
        Some("disconnected") => Tunnel::Off,
        Some("error") => Tunnel::Blocked,
        _ => Tunnel::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_only_closes_when_connected() {
        let at = |state: &str, locked: bool| read(&format!("{{\"state\":\"{state}\",\"details\":{{\"location\":null,\"locked_down\":{locked}}}}}"));
        assert_eq!(at("connected", false), Tunnel::On);
        assert_eq!((at("connecting", false), at("disconnecting", false)), (Tunnel::Moving, Tunnel::Moving));
        assert_eq!((at("disconnected", false), at("disconnected", true)), (Tunnel::Off, Tunnel::Blocked));
        assert_eq!((at("error", false), at("something new", false), read("")), (Tunnel::Blocked, Tunnel::Unknown, Tunnel::Unknown));
    }

    /// `cargo test -p kit real_mullvad -- --ignored --nocapture`: only asks, never connects.
    #[test]
    #[ignore]
    fn real_mullvad() {
        println!("{:?}", state());
    }
}
