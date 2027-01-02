//! Mullvad VPN through its own small command line program.

#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
#[cfg(windows)]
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

#[cfg(windows)]
fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_default()).join("Mullvad VPN")
}

#[cfg(windows)]
fn program() -> Option<PathBuf> {
    Some(folder().join("resources\\mullvad.exe")).filter(|program| program.exists())
}

#[cfg(not(windows))]
fn program() -> Option<PathBuf> {
    let folders = std::env::var_os("PATH")?;
    std::env::split_paths(&folders).map(|folder| folder.join("mullvad")).find(|program| program.is_file())
}

pub fn is_installed() -> bool {
    program().is_some()
}

/// Mullvad's own window.
pub fn app() -> PathBuf {
    #[cfg(windows)]
    return folder().join("Mullvad VPN.exe");
    #[cfg(not(windows))]
    return "/opt/Mullvad VPN/mullvad-vpn".into();
}

pub fn state() -> Tunnel {
    ask(&["status", "-j"]).map_or(Tunnel::Unknown, |answer| read(&answer))
}

/// Connects or disconnects. Returns before the tunnel has settled.
pub fn connect(on: bool) {
    let _ = ask(&[if on { "connect" } else { "disconnect" }]);
}

/// A call of Mullvad's program.
pub fn command(arguments: &[&str]) -> Option<Command> {
    let mut command = Command::new(program()?);
    command.args(arguments);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW.0);
    Some(command)
}

fn ask(arguments: &[&str]) -> Option<String> {
    let answer = command(arguments)?.output().ok()?;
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
