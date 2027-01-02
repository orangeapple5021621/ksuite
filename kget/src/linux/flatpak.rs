//! Programs from Flathub and other places that are the same on every Linux.

use super::stream;
use super::tool::{answer, asked};
use kit::apps;
use std::process::Command;

pub const FLATHUB: &str = "flathub";
pub const ADDRESS: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

/// Where it comes from, and whether everybody who uses the computer has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Home {
    pub place: String,
    pub is_for_all: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub version: String,
    pub home: Home,
}

pub fn is_there() -> bool {
    apps::find("flatpak").is_some()
}

/// Whether Flathub is one of the places that are asked.
pub fn has_flathub() -> bool {
    is_there() && answer("flatpak", &["remotes", "--columns=name"]).is_ok_and(|said| said.lines().any(|name| name.trim() == FLATHUB))
}

pub fn installed() -> Vec<Installed> {
    if !is_there() {
        return Vec::new();
    }
    listed(&answer("flatpak", &["list", "--app", "--columns=application,name,version,origin,installation"]).unwrap_or_default())
}

fn listed(said: &str) -> Vec<Installed> {
    said.lines().filter_map(|line| {
        let [id, name, version, place, home] = line.split('\t').map(str::trim).collect::<Vec<_>>()[..] else { return None };
        Some(Installed { id: id.into(), name: if name.is_empty() { id } else { name }.into(), version: version.into(), home: Home { place: place.into(), is_for_all: home != "user" } })
    }).collect()
}

/// What there is a newer version of, with that.
pub fn newer() -> Vec<(String, String)> {
    if !is_there() {
        return Vec::new();
    }
    let said = answer("flatpak", &["remote-ls", "--updates", "--app", "--columns=application,version"]).unwrap_or_default();
    said.lines().filter(|line| !line.trim().is_empty()).map(|line| line.split_once('\t').unwrap_or((line, ""))).map(|(id, version)| (id.trim().into(), version.trim().into())).collect()
}

/// Brings the newest words about everything that there is.
pub fn bring() -> Result<(), String> {
    if !is_there() || stream::flatpaks().is_empty() && !has_flathub() {
        return Ok(());
    }
    answer("flatpak", &["update", "--appstream", "--noninteractive"]).map(|_| ())
}

fn command(words: &[&str], home: &Home) -> Command {
    let mut command = asked("flatpak");
    command.args(words).args(["--assumeyes", "--noninteractive", if home.is_for_all { "--system" } else { "--user" }]);
    command
}

pub fn get(id: &str, home: &Home) -> Command {
    let mut command = command(&["install"], home);
    command.args(["--", &home.place, id]);
    command
}

pub fn renew(id: &str, home: &Home) -> Command {
    let mut command = command(&["update"], home);
    command.args(["--", id]);
    command
}

pub fn remove(id: &str, home: &Home) -> Command {
    let mut command = command(&["uninstall"], home);
    command.args(["--", id]);
    command
}

/// A file that says where a program is, or that holds one.
pub fn of_file(file: &str) -> Command {
    let mut command = command(&["install"], &Home { place: String::new(), is_for_all: true });
    command.args([if file.ends_with(".flatpakref") { "--from" } else { "--bundle" }, "--", file]);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_read() {
        let all = listed("org.x.Y\tWhy\t2.0\tflathub\tsystem\norg.x.Z\t\t\tflathub\tuser\n");
        let home = |is_for_all| Home { place: "flathub".into(), is_for_all };
        assert_eq!(all, [
            Installed { id: "org.x.Y".into(), name: "Why".into(), version: "2.0".into(), home: home(true) },
            Installed { id: "org.x.Z".into(), name: "org.x.Z".into(), version: String::new(), home: home(false) },
        ]);
    }
}
