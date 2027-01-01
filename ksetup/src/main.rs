#![windows_subsystem = "windows"]

mod alone;
mod ban;
mod behind;
mod bloat;
mod bundle;
mod change;
mod cord;
mod depart;
mod edge;
mod files;
mod icons;
mod install;
mod machine;
mod packages;
mod pointers;
mod notice;
mod protect;
mod renew;
mod running;
mod screens;
mod seal;
mod sound;
mod tune;
mod view;

use bundle::Bundle;
use install::Outcome;
use machine::Part;
use renew::When;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

fn main() {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let done = match arguments[..] {
        ["--replace", on] => switch(Part::Replace, on == "on", replace),
        // Settings shows this.
        ["--tune", "list"] => {
            print!("{}", tune::list());
            true
        }
        ["--tune", on] => switch(Part::Tune, on == "on", |on| optimise(on, "")),
        ["--tune", on, topics] => optimise(on == "on", topics),
        ["--screens", on] => switch(Part::Screens, on == "on", open_ours),
        ["--links", on] => link(on == "on"),
        ["--apps", on] => switch(Part::Apps, on == "on", clear),
        ["--signin", on] => switch(Part::SignIn, on == "on", |on| machine::ask(&[Part::SignIn], on, &|| ())),
        ["--sound", on] => switch(Part::Sound, on == "on", connect),
        ["--protect", on] => switch(Part::Protect, on == "on", |on| machine::ask(&[Part::Protect], on, &|| ())),
        ["--pointers", on] => {
            install::want_pointers(on == "on");
            pointers::turn(on == "on")
        }
        // Runs at a sign-in, for what was in use before.
        ["--clear"] => {
            install::clear(&install::active(), &|_| ());
            true
        }
        ["--machine", parts, how, user] => Part::named(parts).is_some_and(|parts| machine::run(&parts, how, user, None).unwrap_or(false)),
        ["--machine", parts, how, user, topics] => Part::named(parts).is_some_and(|parts| machine::run(&parts, how, user, tune::named(topics).as_deref()).unwrap_or(false)),
        ["--guard", user] => {
            // A new version does by itself what `watch` does.
            if renew::refresh(user).is_none() {
                machine::watch(user);
            }
            true
        }
        ["--give-way", user] => {
            machine::give_way(user);
            true
        }
        // The bar and Settings ask for these.
        ["--renew", when] => {
            if when == "start" && !alone::is_installed() {
                tune::keep_up_own();
            }
            When::named(when).is_some_and(renew::run)
        }
        // An older version of this program has fetched this one and starts it.
        ["--quiet"] => std::process::exit(std::env::current_exe().ok().and_then(|own| Bundle::open(&own)).map_or(Outcome::Failed, |bundle| install::renew(&bundle)) as i32),
        ["--shot", page, zoom, out] => kit::scale::at(zoom.parse().unwrap_or(1.0), || view::shot(page, out)).is_ok(),
        // Shows what installing looks like, and changes nothing.
        ["--play"] => view::open(true),
        _ => view::open(false),
    };
    std::process::exit(!done as i32);
}

/// Settings turns a part on or off, and updates keep to that.
fn switch(part: Part, on: bool, turn: fn(bool) -> bool) -> bool {
    install::choose(part, on);
    turn(on)
}

/// Retires the programs of Windows that the suite has its own version of, or brings them back.
fn replace(on: bool) -> bool {
    let claim = |when| kit::sibling("kshell.exe").is_some_and(|bar| std::process::Command::new(bar).args(["--claim", when]).status().is_ok_and(|status| status.success()));
    if on {
        // Notepad takes its kinds of files along, so they are taken over before it goes and once more after.
        let claimed = claim("on");
        install::clear(&[Part::Replace], &|_| ());
        claimed & machine::ask(&[Part::Replace], true, &|| ()) & claim("again")
    } else {
        let back = packages::bring_back(&kit::settings::folder().join(install::REPLACED)).is_ok_and(|missing| missing.is_empty());
        machine::ask(&[Part::Replace], false, &|| ()) & back & claim("off")
    }
}

/// Lets the Soundboard into the microphone, which it does when it is needed, or takes it out everywhere.
fn connect(on: bool) -> bool {
    machine::ask(&[Part::Sound], on, &|| {
        if let Some(soundboard) = kit::sibling("ksound.exe").filter(|_| !on) {
            let _ = std::process::Command::new(soundboard).arg("--detach").status();
        }
    })
}

/// Takes Windows' own Settings, Control Panel and consoles away, or puts them back.
fn open_ours(on: bool) -> bool {
    let asked = machine::ask(&[Part::Screens], on, &|| ());
    if on {
        install::clear(&[Part::Screens], &|_| ());
        return asked;
    }
    asked & packages::bring_back(&kit::settings::folder().join(install::SCREENS)).is_ok_and(|missing| missing.is_empty())
}

/// Belongs to leaving out Explorer, so it is not a choice of its own. Only asks if there is something to do.
fn link(on: bool) -> bool {
    let is_settled = if on { Part::Screens.record().exists() } else { !Part::Links.record().exists() };
    is_settled || machine::ask(&[Part::Links], on, &|| ())
}

/// Turns off what Windows does for Microsoft, or gives it back: the topics with these names, or everything.
fn optimise(on: bool, names: &str) -> bool {
    let Some(topics) = tune::named(names) else { return false };
    let has_apps = topics.contains(&tune::BACKGROUND);
    tune::choose(&topics, on);
    if on {
        if !names.is_empty() {
            install::choose(Part::Tune, true);
        }
        let own = tune::turn_off_own(Some(&topics));
        // The machine has to let go of its own apps first, and to take them back first below.
        let asked = machine::ask_about(&[Part::Tune], true, Some(&topics), &|| ());
        if has_apps {
            install::clear(&[Part::Tune], &|_| ());
        }
        own & asked
    } else {
        tune::give_back_own(&topics);
        let asked = machine::ask_about(&[Part::Tune], false, Some(&topics), &|| ());
        asked & (!has_apps || packages::bring_back(&kit::settings::folder().join(install::TUNED)).is_ok_and(|missing| missing.is_empty()))
    }
}

/// Takes away Edge, Xbox and the other apps that nobody asked for, or lets them come back.
fn clear(on: bool) -> bool {
    if on {
        bloat::save_favourites();
        let asked = machine::ask(&[Part::Apps], true, &|| ());
        install::clear(&[Part::Apps], &|_| ());
        asked
    } else {
        bloat::bring_back(&kit::settings::folder());
        machine::ask(&[Part::Apps], false, &|| ())
    }
}
