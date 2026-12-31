//! Other PCs, and programs that run on them, instead of the Control Panel's "RemoteApp and Desktop Connections".

use super::{complain, List};
use crate::pages::Page;
use crate::rows::{Group, Row};
use kit::far;
use kit::registry::{string, subkeys, USER};
use std::path::PathBuf;

const FEEDS: &str = r"Software\Microsoft\Workspaces\Feeds";

static LIST: List = List::new();

pub fn read() -> Vec<Group> {
    let mut rows = vec![
        Row::button("\u{E8AF}", "Work on another PC", "Open", || crate::open(&client(), "")).note("Its desktop in a window here. It has to allow that, and you need a name and password that it knows"),
        Row::field("", "Connect at once", "", "Its name or address", |pc| if !pc.is_empty() {
            if far::is_address(pc) { crate::open(&client(), &format!("/v:{pc}")) } else { complain("That can't be the name of a PC") }
        }),
    ];
    rows.extend(far::before().into_iter().flat_map(known));
    vec![
        Group::new("Other PCs", rows),
        Group::new("Programs from other PCs", feeds()),
        Group::new("Somebody who needs help", kit::sibling("khelp.exe").map(|help| Row::program("\u{E716}", "Help somebody on their PC", help, "--give").note("You need an invitation and a code from them")).into_iter().collect()),
        Group::new("This PC", vec![Row::lead("\u{E770}", "Use this PC from another one", Page::System, "Use this PC from another one")]),
    ]
}

fn system(file: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into())).join("System32").join(file)
}

/// The suite's own program for it.
fn client() -> String {
    kit::sibling("kremote.exe").unwrap_or_else(|| system("mstsc.exe").to_string_lossy().into_owned())
}

fn known(pc: String) -> Vec<Row> {
    LIST.entry(&pc, "\u{E977}", pc.clone(), far::user(&pc), || {
        let (to, gone) = (pc.clone(), pc.clone());
        vec![
            Row::button("", "Work on it", "Connect", move || crate::open(&client(), &format!("/v:{to}"))),
            Row::careful("", "Take it off the list", "Forget", move || far::forget(&gone)).note("Its name, and who signed in there. A saved password stays under \"Saved passwords\""),
        ]
    })
}

fn feeds() -> Vec<Row> {
    let mut rows: Vec<Row> = subkeys(USER, FEEDS).into_iter().filter_map(|id| {
        let read = |name| string(USER, &format!(r"{FEEDS}\{id}"), name);
        let (name, address) = (read("WorkspaceName").or_else(|| read("WorkspaceId"))?, read("URL").unwrap_or_default());
        let folder = read("WorkspaceFolder").unwrap_or_default();
        Some(if folder.is_empty() { Row::value("\u{E71D}", name, "") } else { Row::link("\u{E71D}", name, folder) }.note(address))
    }).collect();
    rows.push(Row::field("\u{E710}", "Add those of a company or school", "", "https://", |address| if !address.is_empty() && !add(address) {
        complain("That is no address of this kind. It begins with https://");
    }).note("You get the address from whoever looks after its PCs. Its programs then stand in the Start menu"));
    rows
}

/// Windows' own assistant takes it from a file, asks for the password and gets the programs.
fn add(address: &str) -> bool {
    let is_whole = address.starts_with("https://") && address.len() > 12 && !address.contains(|c: char| c.is_whitespace() || c.is_control() || "\"<>'".contains(c));
    let file = std::env::temp_dir().join("ksuite programs from another pc.wcx");
    if !is_whole || std::fs::write(&file, asked(address)).is_err() {
        return false;
    }
    crate::open(&system("rundll32.exe").to_string_lossy(), &format!("tsworkspace,WorkspaceSilentSetup \"{}\"", file.display()));
    true
}

fn asked(address: &str) -> String {
    let address = address.replace('&', "&amp;");
    format!("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\r\n<workspace name=\"Programs from another PC\" xmlns=\"http://schemas.microsoft.com/ts/2008/09/tswcx\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\">\r\n<defaultFeed url=\"{address}\" />\r\n</workspace>\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_addresses_are_asked() {
        assert!(!add("http://a.example/feed") && !add("https://") && !add("https://a.example/\"x"));
        assert!(asked("https://a.example/f?x=1&y=2").contains("url=\"https://a.example/f?x=1&amp;y=2\""));
    }
}
