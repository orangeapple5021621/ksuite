#![windows_subsystem = "windows"]

mod adopt;
mod alarms;
mod apps;
mod arrivals;
mod autostart;
mod bar;
mod brush;
mod claims;
mod clocks;
mod command;
mod desk;
mod dialogs;
mod dictate;
mod explorer;
mod finder;
mod flyout;
mod game;
mod guarded;
mod host;
mod hunt;
mod hush;
mod index;
mod insert;
mod keys;
mod level;
mod lock;
mod losses;
mod newcomers;
mod notices;
mod overview;
mod quick;
mod running;
mod screens;
mod shortcuts;
mod snap;
mod snips;
mod spaces;
mod start;
mod status;
mod switch;
mod system;
mod talk;
mod taskbar;
mod thrift;
mod tile;
mod tray;
mod usurp;
mod volume;
mod vpn;
mod wallpaper;
mod warm;

use kit::Win;
use std::os::windows::process::CommandExt;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Shows the menu once its window has been moved into place.
pub const REVEAL: u32 = WM_APP + 3;
pub const QUIT: u32 = WM_APP + 4;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["--index"] => {
            forget_old_versions();
            std::process::exit(index::build().is_err() as i32)
        }
        ["--open", path, verb] => with_shell(|| apps::open(path, verb)),
        ["--adopt", window] => with_shell(|| adopt::adopt(HWND(window.parse::<isize>().unwrap_or(0) as *mut _))),
        ["--fill", window] => with_shell(|| dialogs::fill(HWND(window.parse::<isize>().unwrap_or(0) as *mut _))),
        ["--usurp", window] => usurp::usurp(HWND(window.parse::<isize>().unwrap_or(0) as *mut _)),
        ["--command"] => with_shell(command::show),
        ["--links"] => with_shell(quick::show),
        ["--insert", page] => insert::show(insert::Page::named(page)),
        ["--game"] => game::show(),
        ["--shot-game", scene, path] => game::shot(scene, path).unwrap(),
        ["--dictate"] => dictate::show(None),
        ["--dictate", film] => dictate::show(Some(film)),
        ["--shot-dictate", scene, path] => dictate::shot(scene, path).unwrap(),
        ["--shot-insert", page, path] => insert::shot(page, path).unwrap(),
        ["--shot-command", path] => command::shot(path).unwrap(),
        ["--run", target] => with_shell(|| apps::follow(target)),
        ["--answer", app, words] => with_shell(|| notices::answer(app, words)),
        ["--forget", ref apps @ ..] => with_shell(|| notices::forget(apps)),
        ["--screens", way] => screens::show(way),
        ["--sound", name] => notices::play(name),
        ["--browser", program, option] => _ = std::process::Command::new(program).arg(option).spawn(),
        ["--warm"] => warm::browser(),
        ["--thumbnails"] => with_shell(|| _ = wallpaper::build()),
        ["--arrived", letter] => with_shell(|| letter.chars().next().map_or((), arrivals::arrived)),
        ["--plugged-in", phone] => with_shell(|| arrivals::plugged_in(phone)),
        ["--autostart"] => with_shell(autostart::run),
        ["--shell"] => host::run(),
        ["--desktop", "on"] => with_shell(claims::take_shell),
        ["--desktop", _] => {
            spaces::free();
            claims::leave_shell();
            host::give_back();
            claims::link(false);
            with_shell(|| claims::make(false));
        }
        ["--claim", "off"] => with_shell(claims::withdraw),
        ["--claim", when] => with_shell(|| claims::make(when == "on")),
        ["--lock-picture"] => std::process::exit(lock::dress().is_err() as i32),
        ["--wallpaper", choice] => wallpaper::apply(choice),
        ["--talk", what] => with_shell(|| talk::set(what == "on")),
        ["--shot-bar", cursor, path] => bar::shot(cursor, path).unwrap(),
        ["--shot-flyout", kind, path] => with_shell(|| flyout::shot(kind.parse().unwrap_or(0), bar::sample(), path).unwrap()),
        ["--shot", scene, over, path] => start::shot(scene, over == "window", path).unwrap(),
        ["--shot-switch", scene, path] => switch::shot(scene, path).unwrap(),
        ["--shot-index", folder] => std::process::exit(index::shot(folder).is_err() as i32),
        ["--shot-level", path] => level::shot(path).unwrap(),
        ["--shot-notices", scene, path] => with_shell(|| notices::shot(scene, path).unwrap()),
        ["--leave"] => tell_running(keys::WITH, keys::LEAVE),
        ["--toggle"] => tell_running(keys::TAPPED, 0),
        ["--overview"] => tell_running(keys::OVERVIEW, 0),
        ["--quit"] => {
            host::end();
            tell_running(QUIT, 0);
        }
        ["--again"] => run(true),
        _ => run(false),
    }
}

/// Runs the bar and the Start menu, once there is no other copy. `again` means this copy
/// replaces one that is just closing.
fn run(again: bool) {
    if claims::has_shell() && !host::is_on() {
        // It starts the bar as well.
        return host::revive();
    }
    let patience = if again { 15_000 } else { 0 };
    let first = unsafe {
        CreateMutexW(None, false, w!("Local\\kshell")).is_ok_and(|turn| WaitForSingleObject(turn, patience) != WAIT_TIMEOUT)
    };
    if !first {
        return;
    }
    kit::crash::recover(&["--again"]);
    kit::window::init();
    let Ok(menu) = Win::overlay("kshell start", WS_EX_TOPMOST, Box::new(start::Start::new())) else { return };
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let bars = bar::create(menu);
    let settings = kit::settings::Settings::load();
    let switcher = if settings.text("alt tab") == "no" { None } else { switch::create().ok() };
    keys::listen(menu.hwnd, switcher.map(|win| win.hwnd), settings.text("win tab") != "no" && overview::is_possible());
    let is_alone = host::is_on();
    if is_alone {
        spaces::start();
        snap::watch();
    }
    if !is_alone && settings.text("hide taskbar") == "no" {
        taskbar::show();
    } else if !is_alone {
        taskbar::banish();
    }
    let replaces = |what| settings.text(what) != "no";
    if is_alone || replaces("replace explorer") {
        let _ = unsafe { RegisterShellHookWindow(menu.hwnd) };
    }
    if replaces("replace explorer") || replaces("replace settings") {
        adopt::watch(replaces("replace explorer"), replaces("replace settings"));
    }
    if !is_alone {
        desk::answer(replaces("desktop menu"));
    }
    if !again || index::is_outdated() {
        spawn(&["--index"]);
    }
    if !again {
        spawn(&["--claim", "again"]);
        spawn(&["--thumbnails"]);
        spawn(&["--warm"]);
        dress_lock_screen();
        renew(&settings, "start");
    }
    newcomers::watch(menu);
    losses::watch();
    guarded::watch();
    bring_back_notes();
    kit::window::announce();
    if !is_alone {
        explorer::look_after();
    }
    wallpaper::start_moving();
    kit::window::trim_memory();
    kit::window::run();
    if let Ok(bars) = bars {
        bar::close_all(&bars);
    }
}

/// Puts the sticky notes back that were on the desktop. They are there already if only the bar has started again.
fn bring_back_notes() {
    if kit::settings::folder().join(r"sticky\open").exists() {
        let _ = kit::sibling(apps::STICKY).map(|program| std::process::Command::new(program).arg("back").spawn());
    }
}

/// Lets the installer see to a new version of the suite. It ends right away if there is nothing to do. At a sign-in it
/// also takes back what an update of Windows has turned on again, for those who want no updates of the suite too.
pub fn renew(settings: &kit::settings::Settings, when: &str) {
    if let Some(program) = kit::sibling("ksetup.exe").filter(|_| when == "start" || settings.text("updates") != "no") {
        let _ = std::process::Command::new(program).args(["--renew", when]).creation_flags(CREATE_NO_WINDOW.0).spawn();
    }
}

/// The message Windows sends when other programs open windows.
pub fn window_news() -> u32 {
    static NEWS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *NEWS.get_or_init(|| unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) })
}

/// The message Windows sends once its desktop program has started again. It has then
/// forgotten the strip that the bar claimed.
pub fn desktop_is_back() -> u32 {
    static BACK: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *BACK.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

/// A key for sound, music or a program that no program in front wanted. Explorer turns these into deeds otherwise.
pub fn media_key(command: usize) {
    const STEP: f32 = 0.02;
    match APPCOMMAND_ID(command as u32) {
        APPCOMMAND_VOLUME_MUTE => volume::toggle_mute(),
        APPCOMMAND_VOLUME_DOWN => volume::set(volume::read().0 - STEP),
        APPCOMMAND_VOLUME_UP => volume::set(volume::read().0 + STEP),
        APPCOMMAND_MEDIA_NEXTTRACK => status::media(status::Order::Next),
        APPCOMMAND_MEDIA_PREVIOUSTRACK => status::media(status::Order::Previous),
        APPCOMMAND_MEDIA_PLAY_PAUSE => status::media(status::Order::Toggle),
        // The key with the calculator on it.
        APPCOMMAND_LAUNCH_APP2 => _ = kit::sibling("kcalc.exe").map(|program| std::process::Command::new(program).spawn()),
        APPCOMMAND_LAUNCH_APP1 => spawn(&["--open", "Microsoft.Windows.Explorer", "open"]),
        APPCOMMAND_LAUNCH_MEDIA_SELECT => _ = kit::sibling("kmusic.exe").map(|program| std::process::Command::new(program).spawn()),
        APPCOMMAND_LAUNCH_MAIL => spawn(&["--run", "mailto:"]),
        APPCOMMAND_BROWSER_HOME => _ = status::default_browser().map(|browser| spawn(&["--browser", &browser, "--new-window"])),
        APPCOMMAND_BROWSER_SEARCH => tell_running(keys::TAPPED, 0),
        _ => {}
    }
}

/// Starts over after the screens, the settings or the desktop program change.
pub fn restart() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        spawn(&["--again"]);
        kit::window::quit();
    });
}

/// An update sets programs aside that are running just then.
fn forget_old_versions() {
    let old = kit::settings::folder().join("old");
    std::fs::read_dir(&old).into_iter().flatten().flatten().for_each(|entry| _ = std::fs::remove_file(entry.path()));
    let _ = std::fs::remove_dir(old);
}

fn with_shell(action: impl FnOnce()) {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    action();
}

/// Keeps the lock screen in line with the wallpaper.
pub fn dress_lock_screen() {
    if kit::settings::Settings::load().text("lock screen") != "no" {
        spawn(&["--lock-picture"]);
    }
}

/// Runs this program again for one short job, letting it bring windows to the front.
pub fn spawn(arguments: &[&str]) {
    let _ = start(arguments);
}

pub fn start(arguments: &[&str]) -> Option<std::process::Child> {
    let program = std::env::current_exe().ok()?;
    let child = std::process::Command::new(program).args(arguments).creation_flags(CREATE_NO_WINDOW.0).spawn().ok()?;
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    Some(child)
}

fn running() -> Option<HWND> {
    unsafe { FindWindowW(w!("ksuite"), w!("kshell start")).ok() }
}

/// Sends a message to the copy that is already running.
fn tell_running(message: u32, what: usize) {
    if let Some(window) = running() {
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(what), LPARAM(0)) };
    }
}
