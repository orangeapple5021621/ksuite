//! What Tangerine begins with, as chosen under "On startup" in the settings: the tabs of last time unless somebody
//! wants something else.

use crate::text::*;
use crate::{bring, home_folder};
use cef::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

const SETTING: &str = "session.restore_on_startup";
const PAGES: &str = "session.startup_urls";
/// The numbers that the settings know.
const GO_ON: i32 = 1;
const CERTAIN_PAGES: i32 = 4;
const NEW_TAB: i32 = 5;

static WINDOWS: AtomicUsize = AtomicUsize::new(0);
/// The tabs of last time, kept for when the engine's own list of them gets lost.
static OLD: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[derive(Debug, PartialEq)]
pub enum Begin {
    NewTab,
    Again,
    With(Vec<String>),
}

fn profile_folder() -> PathBuf {
    home_folder().join("User Data").join("Default")
}

/// Sees what was open last. The engine begins a new list when it starts, so this comes before it.
pub fn look() {
    WINDOWS.store(bring::windows(&profile_folder()), Relaxed);
}

/// The engine forgets what was chosen with every start, so it is written down here.
fn note() -> PathBuf {
    home_folder().join("User Data").join("Tangerine startup")
}

fn known(text: &str) -> i32 {
    text.trim().parse().ok().filter(|choice| [GO_ON, CERTAIN_PAGES, NEW_TAB].contains(choice)).unwrap_or(GO_ON)
}

fn chosen() -> i32 {
    known(&std::fs::read_to_string(note()).unwrap_or_default())
}

/// The last window has closed while Tangerine goes on for Kcord. What was in it counts as last time from now on.
pub fn had_windows(any_used: bool) {
    if any_used {
        WINDOWS.fetch_max(1, Relaxed);
    }
}

/// A private window is about to open from a helper, which begins a new list in a running engine. Then the tabs of
/// last time can only come back by hand.
pub fn keep_old() {
    if let (true, Ok(mut old)) = (WINDOWS.load(Relaxed) > 0, OLD.lock()) {
        *old = bring::addresses(&profile_folder());
    }
}

pub fn begin(profile: &RequestContext) -> Begin {
    let old = OLD.lock().map(|mut old| std::mem::take(&mut *old)).unwrap_or_default();
    match (chosen(), WINDOWS.load(Relaxed)) {
        (GO_ON, _) if !old.is_empty() => Begin::With(old),
        (GO_ON, windows) if windows > 0 => Begin::Again,
        (CERTAIN_PAGES, _) => Begin::With(pages(profile)),
        _ => Begin::NewTab,
    }
}

/// Tells the engine and the settings what was chosen. With `GO_ON`, the engine brings the tabs back in the next window
/// that opens, even for somebody who wants a private one. Where that is not meant, this has to wait for the first page.
pub fn settle() {
    static DONE: AtomicBool = AtomicBool::new(false);
    let Some(profile) = request_context_get_global_context().filter(|_| !DONE.swap(true, Relaxed)) else { return };
    if let Some(mut value) = value_create() {
        value.set_int(chosen());
        profile.set_preference(Some(&string(SETTING)), Some(&mut value), Some(&mut string(" ")));
    }
    // Lives as long as the program.
    std::mem::forget(profile.add_preference_observer(Some(&string(SETTING)), Some(&mut Watch::new())));
}

/// Who only had private windows still finds the tabs from before them next time. The engine has ended.
pub fn keep() {
    if crate::tabs::only_helped() && WINDOWS.load(Relaxed) > 0 {
        bring::forget_unused(&profile_folder());
    }
}

fn pages(profile: &RequestContext) -> Vec<String> {
    let Some(list) = profile.preference(Some(&string(PAGES))).and_then(|pages| pages.list()) else { return Vec::new() };
    (0..list.size()).map(|at| plain(&list.string(at))).filter(|address| !address.is_empty()).collect()
}

wrap_preference_observer! {
    struct Watch;

    impl PreferenceObserver {
        fn on_preference_changed(&self, _name: Option<&CefString>) {
            let chosen = request_context_get_global_context().and_then(|profile| profile.preference(Some(&string(SETTING))));
            if let Some(chosen) = chosen {
                let _ = std::fs::write(note(), chosen.int().to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_come_back_unless_somebody_wants_something_else() {
        assert_eq!(["", "1", "4\n", "5", "0", "x"].map(known), [GO_ON, GO_ON, CERTAIN_PAGES, NEW_TAB, GO_ON, GO_ON]);
    }
}
