//! What Settings is started for on Linux.

use crate::pages::{self, Page};
use crate::view::{self, View, HEIGHT, WIDTH};
use crate::{worker, Program};
use kit::Win;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Tells the one that is open from everybody else.
const OWN: PCWSTR = w!("ksuite settings");

static HAS_STRIPS: AtomicBool = AtomicBool::new(false);

pub fn main(_: Program) {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["--shot", what, path] => view::shot(what, path),
        ["row", title] => run(&format!("row {title}")),
        [page, ..] => run(page),
        [] => run(""),
    }
}

/// Goes on in the window that is there already. `wanted` is the name of a page, or "row" and the title of one.
fn run(wanted: &str) {
    if kit::window::hand_over(OWN, wanted) {
        return;
    }
    kit::window::init();
    kit::settings::Settings::load();
    HAS_STRIPS.store(kit::window::can_claim(), Relaxed);
    let page = find(wanted).unwrap_or(Page::Display);
    let Ok(win) = Win::framed("Settings", WIDTH, HEIGHT, Box::new(View::new(page))) else { return };
    win.sign(OWN);
    worker::start(win.hwnd);
    worker::load(page);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}

/// Another start of this program wants something of the window.
pub fn hear(win: Win) {
    while let Some(wanted) = win.handed() {
        find(&wanted).into_iter().for_each(worker::go);
        win.focus();
    }
}

fn find(wanted: &str) -> Option<Page> {
    if wanted == "newest" {
        pages::about::look();
        return Some(Page::About);
    }
    let Some(title) = wanted.strip_prefix("row ") else { return Page::named(wanted) };
    let (row, _, page) = pages::INDEX.iter().find(|(row, ..)| *row == title)?;
    worker::seek(row);
    Some(*page)
}

/// Whether the bar can be on this desktop.
pub fn has_strips() -> bool {
    HAS_STRIPS.load(Relaxed)
}

/// Opens a program, a file or an address.
pub fn open(target: &str, told: &str) {
    if told.is_empty() && (target.contains("://") || std::path::Path::new(target).is_file() && !target.contains("/bin/") || std::path::Path::new(target).is_dir()) {
        return kit::open(target);
    }
    let words: Vec<String> = [target].into_iter().chain(told.split_whitespace()).map(String::from).collect();
    let _ = kit::apps::launch(&words, None, None);
}
