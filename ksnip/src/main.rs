#![windows_subsystem = "windows"]
//! The snipping tool: it runs only while something is being taken from the screen.

mod bar;
mod card;
mod choose;
mod edit;
mod grab;
mod keep;
mod marks;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
mod note;
mod read;
mod sample;
mod save;
mod shape;
mod unread;
mod wishes;

use card::{Card, Next, What};
use choose::{Choose, Mode, Taken};
use grab::Shot;
use keep::Kept;
use native::with_com;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::channel;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use wishes::Wishes;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    kit::window::init();
    kit::settings::Settings::load();
    if words.first().is_some_and(|word| ["--shot", "--film-for"].contains(word)) {
        return try_out(&words);
    }
    native::prepare();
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
        if native::is_film(&file) {
            return native::shorten(file, wishes.copies);
        }
        return save::open(&file).and_then(|shot| edit::Edit::open(shot, Some(file)).map_err(std::io::Error::other)).is_ok();
    }
    let link = words.first().filter(|word| word.starts_with("ms-screen"));
    let mode = match words {
        _ if link.is_some_and(|link| link.contains("type=recording")) => Mode::Film,
        ["--film"] if native::FILMS => Mode::Film,
        ["--text"] => Mode::Text,
        ["--colour"] => Mode::Colour,
        _ => Mode::Area,
    };
    let window_of = |what: &str| if let [word, window] = words { (*word == what).then(|| HWND(window.parse::<isize>().unwrap_or(0) as *mut _)) } else { None };
    let (film_of, picture_of) = (window_of("--film-of"), window_of("--picture-of").or_else(|| (words == ["--front"]).then(native::front)));
    // The same keys end a film.
    if (mode == Mode::Film || film_of.is_some()) && native::stop_film() || native::stop_choosing() {
        return false;
    }
    keep::tidy();
    let saves = Wishes { saves: true, ..wishes.clone() };
    if let ["--whole"] = words {
        native::clear_screen();
        return match native::grab::whole() {
            Some(desk) => show_picture(desk.shot, &saves, wishes).is_ok(),
            None => ask_desktop(mode, wishes),
        };
    }
    #[cfg(windows)]
    if let Some(window) = film_of {
        native::clear_screen();
        film(native::grab::place_of(window), wishes);
        return true;
    }
    if let Some(window) = picture_of {
        native::clear_screen();
        let shot = native::grab::picture_of(window);
        return if shot.w > 0 { show_picture(shot, &saves, wishes).is_ok() } else { ask_desktop(mode, wishes) };
    }
    choose(mode, wishes)
}

/// Returns true if there is something to wait for.
fn choose(mode: Mode, wishes: Wishes) -> bool {
    native::clear_screen();
    if let Some(shot) = if mode == Mode::Film { None } else { native::grab::untouchable() } {
        Kept::new(shot, &wishes).wait();
        return false;
    }
    let Ok(desks) = native::grab::desks() else { return ask_desktop(mode, wishes) };
    let windows = native::grab::windows();
    let (open, agreed) = (Rc::new(RefCell::new(Vec::<kit::Win>::new())), Rc::new(RefCell::new((mode, wishes.clone()))));
    let is_shared = desks.len() > 1;
    for desk in desks {
        let (all, old) = (open.clone(), wishes.clone());
        let done = move |taken| {
            all.take().into_iter().for_each(kit::Win::close);
            took(taken, old);
        };
        let window = Choose::new(desk, windows.clone(), agreed.clone(), is_shared, done).open();
        open.borrow_mut().extend(window);
    }
    let is_open = !open.borrow().is_empty();
    is_open
}

/// For desktops that let nobody look at their screens, but have a tool of their own.
fn ask_desktop(mode: Mode, wishes: Wishes) -> bool {
    let shown = match native::asked(mode == Mode::Colour) {
        Ok(Taken::Nothing) => return false,
        Ok(Taken::Picture(shot)) if mode == Mode::Text => read_out(shot),
        Ok(taken) => return took(taken, wishes),
        Err(_) => note::Note::show("\u{E783}", "This desktop does not show its screen to programs", None, kit::window::quit),
    };
    shown.is_ok()
}

/// Returns true if there is something to wait for.
fn took(taken: Taken, old: Wishes) -> bool {
    // The bar may have changed them.
    let wishes = Wishes { saves: old.saves, copies: old.copies, ..Wishes::load() };
    let goes = match taken {
        Taken::Nothing => false,
        Taken::Folder => {
            let folder = wishes.pictures();
            let _ = std::fs::create_dir_all(&folder);
            save::start(&folder, None);
            false
        }
        Taken::Later(mode, seconds) => later(seconds, move || choose(mode, Wishes { delay: 0, ..wishes })),
        Taken::Picture(shot) => show_picture(shot, &wishes.clone(), wishes).is_ok(),
        Taken::Colour(colour) => {
            let words = choose::hex(colour);
            kit::input::copy(&words);
            note::Note::show("", format!("{words} copied"), Some(colour), kit::window::quit).is_ok()
        }
        Taken::Text(shot) => read_out(shot).is_ok(),
        Taken::Film(area) if wishes.delay > 0 => later(wishes.delay, move || film(area, wishes)),
        Taken::Film(area) => film(area, wishes),
    };
    if !goes {
        kit::window::quit();
    }
    goes
}

/// Does it once the clock has counted down.
fn later(seconds: u32, job: impl FnOnce() -> bool + 'static) -> bool {
    let end = move |comes: bool| {
        if !comes || !job() {
            kit::window::quit();
        }
    };
    note::Clock::start(seconds, end).is_ok()
}

fn film(area: RECT, wishes: Wishes) -> bool {
    let kept = wishes.clone();
    native::film(area, kept, move |film| match film {
        Some((path, shot)) => {
            if wishes.copies {
                save::copy_file(&path);
            }
            let _ = show(What::Film(path, Rc::new(shot)), wishes);
        }
        None => kit::window::quit(),
    }).is_ok()
}

/// Keeps it as `how` says, and shows it.
fn show_picture(shot: Shot, how: &Wishes, wishes: Wishes) -> windows::core::Result<()> {
    show(What::Picture(Rc::new(Kept::new(shot, how))), wishes)
}

fn show(what: What, wishes: Wishes) -> windows::core::Result<()> {
    let kept = if let What::Picture(kept) = &what { Some(kept.clone()) } else { None };
    let copies = wishes.copies;
    Card::show(what, wishes, move |next| {
        kept.iter().for_each(|kept| kept.wait());
        let opened = match next {
            Next::Edit(kept) => edit::Edit::open((*kept.shot).clone(), kept.file().filter(|_| kept.is_saved.get())).is_ok(),
            Next::Shorten(film) => native::shorten(film, copies),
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
        return note::Note::show("\u{E783}", native::text::nothing(), None, kit::window::quit);
    }
    kit::input::copy(&text);
    note::Note::show("\u{E73E}", format!("Copied{}: {text}", read::missing(missed)), None, kit::window::quit)
}

fn try_out(words: &[&str]) {
    if native::try_film(words) {
        return;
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
        "edit" | "crop" | "ask" => small(&|| edit::picture(what, w, h)),
        _ => match kit::scale::at(scale, || native::film_picture(what, w, h)) {
            Some(canvas) => canvas,
            None => return,
        },
    };
    let _ = canvas.save(out);
}
