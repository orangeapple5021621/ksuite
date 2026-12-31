//! What people with a laptop reach for all day, and a quiet PC for a talk, instead of "Windows Mobility Center" and
//! "Presentation Settings".

use crate::pages::{display, network, power, sound, Page};
use crate::rows::{Group, Row};
use kit::talk::{is_on, wish, wishes, Wishes};

const VOLUMES: [(&str, Option<u32>); 6] = [("Stays as it is", None), ("Silent", Some(0)), ("20%", Some(20)), ("40%", Some(40)), ("60%", Some(60)), ("80%", Some(80))];

pub fn read() -> Vec<Group> {
    vec![
        Group::new("At hand", [display::at_hand(), sound::at_hand(), power::at_hand(), network::at_hand()].concat()),
        Group::new("For a talk", talk()),
        Group::new("More", vec![
            Row::inside("\u{E7F4}", "Screens", Page::Display).note("Resolution, size and night light"),
            Row::inside("\u{E895}", "Files from the network", Page::Sync).note("Folders of other PCs that you also have without them"),
            Row::inside("\u{E702}", "Bluetooth and printers", Page::Devices),
        ]),
    ]
}

fn talk() -> Vec<Row> {
    let now = wishes();
    let volume = VOLUMES.iter().position(|(_, volume)| *volume == now.volume).unwrap_or(0);
    let change = |how: fn(&mut Wishes, usize)| move |to: usize| {
        let mut new = wishes();
        how(&mut new, to);
        wish(new);
    };
    let (quiet, plain) = (change(|new, on| new.is_quiet = on == 1), change(|new, on| new.is_plain = on == 1));
    let mut rows = vec![Row::switch("\u{E786}", "Keep the PC awake for a talk", is_on(), start).note("Neither the screen nor the PC goes to sleep until you switch it off")];
    // What was set before a talk comes back after it, so nothing of this changes in between.
    if !is_on() {
        rows.extend([
            Row::switch("\u{E708}", "No notifications meanwhile", now.is_quiet, move |on| quiet(on as usize)),
            Row::pick("\u{E995}", "How loud it is meanwhile", VOLUMES.map(|(name, _)| name.to_string()).to_vec(), volume, change(|new, to| new.volume = VOLUMES[to].1)),
            Row::switch("\u{E91B}", "A black desktop meanwhile", now.is_plain, move |on| plain(on as usize)),
        ]);
    }
    rows
}

/// The bar remembers how everything was.
fn start(on: bool) {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    if let Some(bar) = kit::sibling("kshell.exe") {
        let _ = std::process::Command::new(bar).args(["--talk", if on { "on" } else { "off" }]).creation_flags(NO_WINDOW).status();
    }
}
