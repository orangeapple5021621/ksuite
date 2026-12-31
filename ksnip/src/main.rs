#![windows_subsystem = "windows"]
//! The snipping tool: it runs only while something is being taken from the screen.

mod bar;
mod card;
mod choose;
mod clip;
mod edit;
mod eye;
mod few;
mod film;
mod grab;
mod keep;
mod marks;
mod note;
mod player;
mod press;
mod read;
mod sample;
mod save;
mod shape;
mod shorten;
mod unread;
mod wishes;

use card::{Card, Next, What};
use choose::{Choose, Mode, Taken};
use grab::{Desk, Shot};
use keep::Kept;
use std::rc::Rc;
use std::sync::mpsc::channel;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::WindowsAndMessaging::*;
use wishes::Wishes;

/// Runs `job` on a thread that may use what Windows offers as objects.
pub fn with_com<T>(job: impl FnOnce() -> T) -> T {
    let is_ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = job();
    if is_ready {
        unsafe { CoUninitialize() };
    }
    result
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    kit::window::init();
    kit::settings::Settings::load();
    if words.first().is_some_and(|word| ["--shot", "--film-for"].contains(word)) {
        return try_out(&words);
    }
    let _ = unsafe { OleInitialize(None) };
    kit::crash::recover(&[]);
    if begin(&words) {
        kit::window::run();
    }
}

/// Returns true if there is something to wait for.
fn begin(words: &[&str]) -> bool {
    let wishes = Wishes::load();
    if let ["--edit", file] = words {
        let file = std::path::absolute(file).unwrap_or_default();
        let is_film = file.extension().is_some_and(|kind| ["mp4", "m4v", "mov", "mkv", "wmv", "avi"].iter().any(|film| kind.eq_ignore_ascii_case(film)));
        if is_film {
            return shorten::Shorten::open(file, wishes.copies).is_ok();
        }
        return save::open(&file).and_then(|shot| edit::Edit::open(shot, Some(file)).map_err(std::io::Error::other)).is_ok();
    }
    let link = words.first().filter(|word| word.starts_with("ms-screen"));
    let mode = match words {
        _ if link.is_some_and(|link| link.contains("type=recording")) => Mode::Film,
        ["--film"] => Mode::Film,
        ["--text"] => Mode::Text,
        ["--colour"] => Mode::Colour,
        _ => Mode::Area,
    };
    let window_of = |what: &str| if let [word, window] = words { (*word == what).then(|| HWND(window.parse::<isize>().unwrap_or(0) as *mut _)) } else { None };
    let (film_of, picture_of) = (window_of("--film-of"), window_of("--picture-of"));
    if mode == Mode::Film || film_of.is_some() {
        // The same keys end a film.
        if let Some(film) = window(w!("ksnip film")) {
            let _ = unsafe { PostMessageW(Some(film), film::STOP, WPARAM(0), LPARAM(0)) };
            return false;
        }
    }
    if let Some(open) = window(w!("ksnip choose")) {
        let _ = unsafe { PostMessageW(Some(open), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        return false;
    }
    keep::tidy();
    if let ["--whole"] = words {
        clear_screen();
        let kept = Kept::new(Desk::take().shot, &Wishes { saves: true, ..wishes.clone() });
        return show(What::Picture(Rc::new(kept)), wishes).is_ok();
    }
    if let Some(window) = film_of {
        clear_screen();
        film(grab::place_of(window), wishes);
        return true;
    }
    if let Some(window) = picture_of {
        clear_screen();
        let (saves, shot) = (Wishes { saves: true, ..wishes.clone() }, picture_of_window(window));
        return show(What::Picture(Rc::new(Kept::new(shot, &saves))), wishes).is_ok();
    }
    choose(mode, wishes);
    true
}

fn picture_of_window(window: HWND) -> Shot {
    let area = grab::place_of(window);
    if kit::sight::stage() == kit::sight::Stage::Exclusive {
        if let Ok(shot) = with_com(|| eye::still(kit::window::monitor_at(POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 }))) {
            return shot;
        }
    }
    let desk = Desk::take();
    desk.shot.cut(desk.inside(area))
}

fn window(title: PCWSTR) -> Option<HWND> {
    unsafe { FindWindowW(w!("ksuite"), title).ok() }
}

/// Takes what is still shown of the last picture off the screen, so that it is not on the next one.
fn clear_screen() {
    const PATIENCE: u32 = 300;
    let mut was_there = false;
    while let Some(card) = window(w!("ksnip card")).filter(|_| !was_there) {
        was_there = true;
        unsafe { SendMessageTimeoutW(card, WM_CLOSE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, PATIENCE, None) };
    }
    if was_there {
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

fn choose(mode: Mode, wishes: Wishes) {
    clear_screen();
    // A window over such a game would throw it off the screen, so all of it is taken at once.
    if mode != Mode::Film && kit::sight::stage() == kit::sight::Stage::Exclusive {
        if let Ok(shot) = with_com(|| eye::still(kit::window::monitor_at(kit::window::pointer()))) {
            Kept::new(shot, &wishes).wait();
        }
        return kit::window::quit();
    }
    let (desk, windows) = (Desk::take(), grab::windows());
    let open = Choose::new(desk, windows, mode, wishes.clone(), move |taken| took(taken, wishes)).open();
    if open.is_err() {
        kit::window::quit();
    }
}

fn took(taken: Taken, old: Wishes) {
    // The bar may have changed them.
    let wishes = Wishes { saves: old.saves, copies: old.copies, ..Wishes::load() };
    let shown = match taken {
        Taken::Nothing => return kit::window::quit(),
        Taken::Folder => {
            let folder = wishes.pictures();
            let _ = std::fs::create_dir_all(&folder);
            save::start(&folder, None);
            return kit::window::quit();
        }
        Taken::Later(mode, seconds) => note::Clock::start(seconds, move |comes| if comes { choose(mode, Wishes { delay: 0, ..wishes }) } else { kit::window::quit() }),
        Taken::Picture(shot) => show(What::Picture(Rc::new(Kept::new(shot, &wishes))), wishes),
        Taken::Colour(colour) => {
            let words = choose::hex(colour);
            kit::input::copy(&words);
            note::Note::show("", format!("{words} copied"), Some(colour), kit::window::quit)
        }
        Taken::Text(shot) => read_out(shot),
        Taken::Film(area) if wishes.delay > 0 => note::Clock::start(wishes.delay, move |comes| if comes { film(area, wishes) } else { kit::window::quit() }),
        Taken::Film(area) => return film(area, wishes),
    };
    if shown.is_err() {
        kit::window::quit();
    }
}

fn film(area: RECT, wishes: Wishes) {
    let begun = film::Film::start(area, wishes.clone(), move |film| match film {
        Some((path, shot)) => {
            if wishes.copies {
                save::copy_file(&path);
            }
            let _ = show(What::Film(path, Rc::new(shot)), wishes);
        }
        None => kit::window::quit(),
    });
    if begun.is_err() {
        kit::window::quit();
    }
}

fn show(what: What, wishes: Wishes) -> windows::core::Result<()> {
    let kept = if let What::Picture(kept) = &what { Some(kept.clone()) } else { None };
    let copies = wishes.copies;
    Card::show(what, wishes, move |next| {
        kept.iter().for_each(|kept| kept.wait());
        let opened = match next {
            Next::Edit(kept) => edit::Edit::open((*kept.shot).clone(), kept.file().filter(|_| kept.is_saved.get())).is_ok(),
            Next::Shorten(film) => shorten::Shorten::open(film, copies).is_ok(),
            Next::Nothing => false,
        };
        if !opened {
            kit::window::quit();
        }
    })
}

/// Copies what is written in the picture.
fn read_out(shot: Shot) -> windows::core::Result<()> {
    let (send, found) = channel();
    std::thread::spawn(move || {
        let _ = send.send(with_com(|| read::all(&shot)));
    });
    let (text, missed) = found.recv().unwrap_or_default();
    if text.is_empty() {
        return note::Note::show("\u{E783}", "No text found there", None, kit::window::quit);
    }
    kit::input::copy(&text);
    note::Note::show("\u{E73E}", format!("Copied{}: {text}", read::missing(missed)), None, kit::window::quit)
}

fn try_out(words: &[&str]) {
    if let ["--film-for", seconds, x, y, w, h, out] = *words {
        let [x, y, w, h] = [x, y, w, h].map(|n| n.parse::<i32>().unwrap_or(0));
        let area = RECT { left: x, top: y, right: x + w, bottom: y + h };
        let filmed = with_com(|| film::film_for(seconds.parse().unwrap_or(3.0), area, std::path::Path::new(out), &Wishes { microphone: false, ..Default::default() }));
        std::process::exit(filmed.map_or_else(|problem| problem.code().0, |_| 0));
    }
    let ["--shot", what, w, h, scale, out] = *words else { return };
    let ([w, h], scale) = ([w, h].map(|n| n.parse::<i32>().unwrap_or(900)), scale.parse().unwrap_or(1.0f32));
    let at = |x: f32, y: f32| POINT { x: (x * scale) as i32, y: (y * scale) as i32 };
    let drag = Some((at(200.0, 160.0), at(620.0, 430.0)));
    let small = |draw: &dyn Fn() -> kit::Canvas| kit::scale::at(scale, draw);
    let canvas = match what {
        "window" => choose::picture(Mode::Area, w, h, scale, None, at(700.0, 300.0)),
        "area" => choose::picture(Mode::Area, w, h, scale, drag, at(200.0, 160.0)),
        "free" => choose::picture(Mode::Free, w, h, scale, drag, at(200.0, 160.0)),
        "colour" => choose::picture(Mode::Colour, w, h, scale, None, at(1012.0, 225.0)),
        "film" => choose::picture(Mode::Film, w, h, scale, None, at(w as f32 / scale / 2.0 + 60.0, 40.0)),
        "card" => small(&|| card::picture(false, false)),
        "card-lit" => small(&|| card::picture(false, true)),
        "card-film" => small(&|| card::picture(true, true)),
        "note" => small(&|| note::picture(false)),
        "clock" => small(&|| note::picture(true)),
        "shorten" => small(&|| shorten::picture(w, h)),
        "edit" | "crop" | "ask" => small(&|| edit::picture(what, w, h)),
        "film-sign" => small(&film::picture),
        _ => return,
    };
    let _ = canvas.save(out);
}
