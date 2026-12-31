//! Other PCs, and programs that run on them, instead of the Control Panel's "RemoteApp and Desktop Connections".

use super::{complain, List};
use crate::pages::Page;
use crate::rows::{Group, Row};
use kit::registry::{string, subkeys, values, USER};
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegDeleteTreeW};

const CLIENT: &str = r"Software\Microsoft\Terminal Server Client";
const FEEDS: &str = r"Software\Microsoft\Workspaces\Feeds";

static LIST: List = List::new();

pub fn read() -> Vec<Group> {
    let mut rows: Vec<Row> = Vec::new();
    match client() {
        Some(client) => {
            let to = client.clone();
            rows.push(Row::field("\u{E8AF}", "Work on another PC", "", "Its name or address", move |pc| if !pc.is_empty() {
                if is_address(pc) { crate::open(&to, &format!("/v:{pc}")) } else { complain("That can't be the name of a PC") }
            }).note("It has to allow that, and you need a name and password that it knows"));
            rows.extend(before().into_iter().flat_map(|pc| known(pc, client.clone())));
        }
        None => rows.push(Row::value("\u{E8AF}", "Windows' program for it was removed", "").note("Remote Desktop Connection (mstsc.exe) is not on this PC")),
    }
    vec![
        Group::new("Other PCs", rows),
        Group::new("Programs from other PCs", feeds()),
        Group::new("This PC", vec![Row::lead("\u{E770}", "Use this PC from another one", Page::System, "Use this PC from another one")]),
    ]
}

fn system(file: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into())).join("System32").join(file)
}

fn client() -> Option<String> {
    Some(system("mstsc.exe")).filter(|file| file.exists()).map(|file| file.to_string_lossy().into_owned())
}

/// A name, or an address with or without a port. Nothing that the program could take for something else.
fn is_address(pc: &str) -> bool {
    pc.len() <= 255 && pc.starts_with(|c: char| c.is_alphanumeric() || c == '[') && pc.chars().all(|c| c.is_alphanumeric() || ".-_:[]%".contains(c))
}

/// The PCs that were used last, the newest first.
fn before() -> Vec<String> {
    (0..10).filter_map(|i| string(USER, &format!(r"{CLIENT}\Default"), &format!("MRU{i}"))).filter(|pc| is_address(pc)).collect()
}

fn known(pc: String, client: String) -> Vec<Row> {
    let who = string(USER, &format!(r"{CLIENT}\Servers\{pc}"), "UsernameHint").unwrap_or_default();
    LIST.entry(&pc, "\u{E977}", pc.clone(), who, || {
        let (to, gone) = (pc.clone(), pc.clone());
        vec![
            Row::button("", "Work on it", "Connect", move || crate::open(&client, &format!("/v:{to}"))),
            Row::careful("", "Take it off the list", "Forget", move || forget(&gone)).note("Its name, and who signed in there. A saved password stays under \"Saved passwords\""),
        ]
    })
}

fn forget(pc: &str) {
    let place = format!(r"{CLIENT}\Default");
    let left: Vec<String> = before().into_iter().filter(|known| known != pc).collect();
    for name in values(USER, &place).iter().filter(|name| name.starts_with("MRU")) {
        let _ = unsafe { RegDeleteKeyValueW(USER, &HSTRING::from(&place), &HSTRING::from(name)) };
    }
    left.iter().enumerate().for_each(|(i, pc)| kit::registry::set_text(&place, &format!("MRU{i}"), pc));
    let _ = unsafe { RegDeleteTreeW(USER, &HSTRING::from(format!(r"{CLIENT}\Servers\{pc}"))) };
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
    fn only_names_and_addresses_reach_the_program() {
        assert!(["office-pc", "192.168.0.10", "office.example:3390", "[fe80::1%4]:3389"].into_iter().all(is_address));
        assert!(["", "/shadow:1", "-x", "a b", "a\"b", "pc /admin"].iter().all(|pc| !is_address(pc)));
    }

    #[test]
    fn only_safe_addresses_are_asked() {
        assert!(!add("http://a.example/feed") && !add("https://") && !add("https://a.example/\"x"));
        assert!(asked("https://a.example/f?x=1&y=2").contains("url=\"https://a.example/f?x=1&amp;y=2\""));
    }
}
